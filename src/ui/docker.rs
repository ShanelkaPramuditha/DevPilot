//! The Docker page: containers with their live figures and logs, what images and volumes take, and
//! removing what nothing uses.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Checkbox, Label, Margin, RichText, Role, ScrollArea, Sense, Stroke, Ui, UiBuilder, WidgetInfo, vec2,
};

use super::actions::Action;
use super::cleanup::warning;
use super::usage::INTERVALS;
use super::{App, Dialog, Installed, Message, Page, icons, theme, widgets};
use crate::core::format;
use crate::core::progress::Progress;
use crate::docker::{Container, Details, Docker, Image, Kind, Network, Sizes, State, Thing, Volume};
use crate::wsl::Wsl;

/// How often open logs are read again.
const LOG_INTERVAL: Duration = Duration::from_secs(3);

type Column = (&'static str, f32);

#[derive(Default)]
pub struct DockerPage {
    distro: Option<String>,
    state: Option<Result<State, String>>,
    reading: bool,
    /// When to read next; `None` means now.
    due: Option<Instant>,
    sizes: Option<Result<Sizes, String>>,
    measuring: bool,
    /// The sizes are only read when the user asks, as Docker goes through every volume.
    sizes_due: bool,
    tab: Thing,
    filter: Filter,
    /// What is chosen in the tables, by ID or name.
    chosen: HashSet<(Thing, String)>,
}

#[derive(Default)]
struct Filter {
    text: String,
    show: Show,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Show {
    #[default]
    All,
    Used,
    Unused,
}

impl Filter {
    fn matches(&self, row: &Row) -> bool {
        let words = row.words.to_lowercase();
        let shown = match self.show {
            Show::All => true,
            Show::Used => row.in_use,
            Show::Unused => !row.in_use,
        };
        shown && self.text.to_lowercase().split_whitespace().all(|word| words.contains(word))
    }
}

impl DockerPage {
    pub fn read_soon(&mut self) {
        self.due = None;
        self.sizes_due = true;
    }

    fn choose(&mut self, distro: Option<String>) {
        self.distro = distro;
        (self.state, self.sizes) = (None, None);
        self.chosen.clear();
        self.read_soon();
    }
}

impl App {
    /// Reads every few seconds, but only while the page can be seen.
    pub(super) fn read_docker_when_due(&mut self, ctx: &egui::Context) {
        if self.page != Page::Docker || ctx.input(|input| input.viewport().minimized == Some(true)) {
            return;
        }
        // Without a list, for example while WSL does not answer, the chosen one stays.
        let listed = matches!(self.installed, Installed::Ready(_));
        if listed && !self.own_distros().any(|d| Some(&d.name) == self.docker.distro.as_ref()) {
            // One that runs can be shown right away.
            let first = self.own_distros().max_by_key(|d| (d.running, d.is_default)).map(|d| d.name.clone());
            if first != self.docker.distro {
                self.docker.choose(first);
            }
        }
        let Some(distro) = self.docker.distro.clone() else {
            return;
        };

        // A script would start a distribution again that is just being stopped. When a task ends, this
        // is due again.
        if self.busy.is_some() {
            return;
        }

        if matches!(self.docker.state, Some(Ok(State::Ready(_)))) && self.docker.sizes_due && !self.docker.measuring {
            (self.docker.sizes_due, self.docker.measuring) = (false, true);
            let distro = distro.clone();
            self.work(ctx, move |wsl| {
                let sizes = wsl.docker_sizes(&distro);
                Message::Then(Box::new(move |app, _| {
                    app.docker.measuring = false;
                    if app.docker.distro.as_ref() == Some(&distro) {
                        app.docker.sizes = Some(sizes);
                    }
                }))
            });
        }

        if self.docker.reading {
            return;
        }
        let now = Instant::now();
        if let Some(due) = self.docker.due.filter(|&due| due > now) {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.docker.reading = true;
        let next = Duration::from_secs(self.settings.usage_interval);
        let next = if next.is_zero() { Duration::from_secs(365 * 24 * 3600) } else { next };
        self.docker.due = Some(now + next);
        self.work(ctx, move |wsl| {
            let state = wsl.docker(&distro);
            Message::Then(Box::new(move |app, _| {
                app.docker.reading = false;
                if app.docker.distro.as_ref() == Some(&distro) {
                    app.docker.state = Some(state);
                } else {
                    // Another one was chosen meanwhile.
                    app.docker.due = None;
                }
            }))
        });
    }

    pub(super) fn choose_docker_distro(&mut self, ui: &mut Ui) {
        let Some(mut chosen) = self.docker.distro.clone() else {
            return;
        };
        let names: Vec<String> = self.own_distros().map(|d| d.name.clone()).collect();
        let choices: Vec<_> = names.iter().map(|name| (name.clone(), name.as_str())).collect();
        ui.add_space(4.0);
        if widgets::choose_named(ui, "Distribution", 130.0, &mut chosen, &choices) {
            self.docker.choose(Some(chosen));
        }
    }

    pub(super) fn choose_docker_interval(&mut self, ui: &mut Ui) {
        if widgets::choose_named(ui, "Measure", 150.0, &mut self.settings.usage_interval, &INTERVALS) {
            self.save_settings();
            self.docker.due = None;
            self.usage.interval_changed();
        }
    }

    pub(super) fn docker_page(&mut self, ui: &mut Ui) {
        let Some(distro) = self.docker.distro.clone() else {
            return match &self.installed {
                Installed::Loading => widgets::placeholder(ui, "", "Looking for distributions...", ""),
                Installed::Failed(error) => {
                    widgets::placeholder(ui, icons::WARNING, "The distributions could not be read", error);
                }
                Installed::NoWsl | Installed::Ready(_) => {
                    let text = "Choose one on the Available page.";
                    widgets::placeholder(ui, icons::CUBE, "Install a distribution first", text);
                }
            };
        };

        let mut request = None;
        let mut wanted = None;
        let idle = self.busy.is_none();
        match &self.docker.state {
            None => widgets::placeholder(ui, "", "Asking Docker...", self.busy.as_deref().unwrap_or("")),
            Some(Err(error)) => widgets::placeholder(ui, icons::WARNING, "Docker could not be read", error),
            Some(Ok(State::Stopped)) => {
                let text = "Start it to see its containers. DevPilot does not do that just to look.";
                widgets::placeholder(ui, icons::CONTAINER, &format!("{distro} is stopped"), text);
                ui.vertical_centered(|ui| {
                    let text = format!("Start {distro}");
                    if widgets::primary_button(ui, icons::PLAY, &text, "", idle).clicked() {
                        request = Some(Action::Start(distro.clone()));
                    }
                });
            }
            Some(Ok(State::Missing)) => {
                let text = "Docker Engine can be installed on the Dev Tools page. For Docker Desktop, turn on the \
                            integration of this distribution in its settings.";
                widgets::placeholder(ui, icons::CONTAINER, &format!("There is no Docker in {distro}"), text);
            }
            Some(Ok(State::Down(why))) => {
                let text = format!("Usually this starts it: sudo service docker start\n\n{why}");
                widgets::placeholder(ui, icons::WARNING, &format!("Docker does not run in {distro}"), &text);
            }
            Some(Ok(State::Ready(docker))) => {
                let sizes = self.docker.sizes.as_ref();
                let (filter, picked) = (&mut self.docker.filter, &mut self.docker.chosen);
                let thing = self.docker.tab;
                let table = Table::new(thing, docker, sizes);
                if table.instead.is_none() {
                    // A new volume can have the name of one that is gone.
                    let can_go = |id: &str| table.rows.iter().any(|row| row.removable && row.item.id == id);
                    picked.retain(|(other, id)| *other != thing || can_go(id));
                }
                // What the filter hides is not removed, also when it was chosen before.
                let removable: Vec<&Row> =
                    table.rows.iter().filter(|row| row.removable && filter.matches(row)).collect();
                let is_chosen = |row: &&Row| picked.contains(&(thing, row.item.id.clone()));
                let chosen: Vec<&Row> = removable.iter().copied().filter(is_chosen).collect();

                let bar = if chosen.is_empty() { 0.0 } else { 74.0 };
                let height = ui.available_height() - bar;
                ScrollArea::vertical().auto_shrink(false).max_height(height).show(ui, |ui| {
                    overview(ui, docker, sizes, idle, &mut wanted);
                    ui.add_space(4.0);
                    tabs(ui, &mut self.docker.tab, docker, sizes, &removable, idle, &mut wanted);
                    widgets::card(ui, |ui| table.show(ui, thing, filter, picked, idle, &mut wanted));
                    ui.weak(format!("Docker {} · {}", docker.version, docker.system));
                });
                if !chosen.is_empty() && chosen_bar(ui, thing, &chosen, idle, &mut wanted) {
                    picked.retain(|(other, _)| *other != thing);
                }
            }
        }

        let ctx = ui.ctx().clone();
        if let Some(action) = request {
            self.request(&ctx, action);
        }
        match wanted {
            Some(Wanted::Remove(Remove { items, bulk: true, thing })) => {
                self.dialog = Some(Dialog::Remove(RemoveDialog { distro, thing, items }));
            }
            Some(Wanted::Remove(remove)) => self.ask_to_remove(distro, remove),
            Some(Wanted::Logs(id, name)) => self.dialog = Some(Dialog::Logs(LogsDialog::new(distro, id, name))),
            Some(Wanted::Details(thing, item, removable)) => {
                self.dialog = Some(Dialog::Details(DetailsDialog::new(distro, thing, item, removable)));
            }
            None => {}
        }
    }
}

/// What Docker takes, and what its containers do now.
fn overview(
    ui: &mut Ui,
    docker: &Docker,
    sizes: Option<&Result<Sizes, String>>,
    idle: bool,
    wanted: &mut Option<Wanted>,
) {
    const LIVE: f32 = 250.0;
    let running = docker.containers.iter().filter(|container| container.running).count();
    let live = [
        ("Running", running.to_string(), format!("of {}", docker.containers.len())),
        ("CPU", format!("{:.0}%", docker.cpu_percent()), format!("of {} cores", docker.cpus)),
        ("Memory", measured(Some(docker.memory_used())), format!("of {}", format::size(Some(docker.memory)))),
    ];
    let value = |ui: &mut Ui, text: &str| ui.label(RichText::new(text).font(theme::semibold(16.0)));
    let line = Stroke::new(1.0, theme::palette(ui).stroke);
    widgets::card(ui, |ui| {
        let all = ui.available_width();
        if all < 680.0 {
            disk(ui, sizes, idle, wanted);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (title, now, of) in &live {
                    ui.weak(*title);
                    value(ui, now);
                    ui.weak(RichText::new(of).size(12.0));
                    ui.add_space(14.0);
                }
            });
            return;
        }
        ui.horizontal_top(|ui| {
            let left = ui.vertical(|ui| {
                ui.set_width(all - LIVE - 32.0);
                disk(ui, sizes, idle, wanted);
            });
            ui.add_space(24.0);
            ui.vertical(|ui| {
                ui.add_space(10.0);
                egui::Grid::new("live").spacing([14.0, 8.0]).min_row_height(24.0).show(ui, |ui| {
                    for (title, now, of) in &live {
                        ui.weak(*title);
                        value(ui, now);
                        ui.weak(RichText::new(of).size(12.0));
                        ui.end_row();
                    }
                });
            });
            let area = left.response.rect;
            ui.painter().vline(area.right() + 12.0, area.y_range().expand(16.0), line);
        });
    });
}

/// What fills the disk, as one bar.
fn disk(ui: &mut Ui, sizes: Option<&Result<Sizes, String>>, idle: bool, wanted: &mut Option<Wanted>) {
    let sizes = match sizes {
        Some(Ok(sizes)) => sizes,
        Some(Err(error)) => return drop(ui.label(format!("The sizes could not be read: {error}"))),
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Measuring images and volumes. With large volumes this takes a while.");
            });
            return;
        }
    };
    let colors = theme::palette(ui);
    let color = |kind: &Kind| match kind.name.as_str() {
        "Build cache" => colors.accent,
        "Volumes" => colors.part_light,
        "Images" => colors.part_dim,
        _ => colors.memory,
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(measured(Some(sizes.total()))).font(theme::semibold(24.0)));
        let free = match sizes.reclaimable() {
            0 => "on the disk, and nothing to free".into(),
            bytes => format!("on the disk, and {} of it can be freed", format::size(Some(bytes))),
        };
        widgets::text(ui, RichText::new(free).color(colors.secondary));
    });

    // The files that containers wrote themselves are seldom worth a place.
    let is_shown = |kind: &&Kind| kind.name != "Containers" || kind.size * 100 > sizes.total();
    let mut kinds: Vec<&Kind> = sizes.kinds.iter().filter(is_shown).collect();
    kinds.sort_by_key(|kind| std::cmp::Reverse(kind.size));
    let label: Vec<_> = kinds.iter().map(|kind| format!("{} {}", kind.name, measured(Some(kind.size)))).collect();
    let parts: Vec<_> = kinds.iter().map(|kind| (kind.size as f64, color(kind))).collect();
    ui.add_space(4.0);
    widgets::parts_bar(ui, &label.join(", "), &parts);
    ui.add_space(4.0);

    let has_cache = kinds.iter().any(|kind| kind.name == "Build cache" && kind.reclaimable > 0);
    let mut delete = |ui: &mut Ui| {
        if widgets::icon_button(ui, "", "Delete Build Cache...", "", idle).clicked() {
            let items = vec![Item::new("", "the build cache", "")];
            *wanted = Some(Wanted::Remove(Remove { thing: Thing::BuildCache, items, bulk: false }));
        }
    };
    let beside = ui.available_width() >= 140.0 * kinds.len() as f32 + 180.0;
    let room = ui.available_width() - if has_cache && beside { 180.0 } else { 0.0 };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for kind in &kinds {
            ui.vertical(|ui| {
                ui.set_width(room / kinds.len() as f32);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().interact_size.y = 0.0;
                    ui.spacing_mut().item_spacing.x = 6.0;
                    widgets::dot(ui, color(kind));
                    ui.label(RichText::new(&kind.name).color(colors.secondary));
                });
                ui.label(RichText::new(measured(Some(kind.size))).font(theme::semibold(16.0)));
                let free = match kind.reclaimable {
                    0 if kind.size == 0 => "Nothing there".into(),
                    0 => "Nothing to free".into(),
                    bytes if bytes >= kind.size => "All can be freed".into(),
                    bytes => format!("{} can be freed", format::size(Some(bytes))),
                };
                ui.weak(RichText::new(free).size(12.0));
            });
        }
        if has_cache && beside {
            widgets::right_aligned(ui, |ui| delete(ui));
        }
    });
    if has_cache && !beside {
        delete(ui);
    }
}

/// The kinds of things with their numbers, and a button for all of `removable`.
fn tabs(
    ui: &mut Ui,
    tab: &mut Thing,
    docker: &Docker,
    sizes: Option<&Result<Sizes, String>>,
    removable: &[&Row],
    idle: bool,
    wanted: &mut Option<Wanted>,
) {
    let sizes = sizes.and_then(|sizes| sizes.as_ref().ok());
    let count = |thing: Thing| match thing {
        Thing::Container => Some(docker.containers.len()),
        Thing::Image => sizes.map(|sizes| sizes.images.len()),
        Thing::Volume => sizes.map(|sizes| sizes.volumes.len()),
        _ => Some(docker.networks.len()),
    };
    let thing = *tab;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for other in [Thing::Container, Thing::Image, Thing::Volume, Thing::Network] {
            let count = count(other).map_or(String::new(), |count| count.to_string());
            if widgets::tab(ui, &capital(plural(other)), &count, other == thing).clicked() {
                *tab = other;
            }
        }
        widgets::right_aligned(ui, |ui| {
            let text = if thing == Thing::Container { "Remove Stopped..." } else { "Remove Unused..." };
            if !removable.is_empty() && widgets::icon_button(ui, "", text, "", idle).clicked() {
                // Volumes hold data, so the user has to choose each of them.
                let chosen = thing != Thing::Volume;
                let items = removable.iter().map(|row| Item { chosen, ..row.item.clone() }).collect();
                *wanted = Some(Wanted::Remove(Remove { thing, items, bulk: true }));
            }
        });
    });
}

/// What is chosen in the table. Returns true when the user wants to choose nothing after all.
fn chosen_bar(ui: &mut Ui, thing: Thing, chosen: &[&Row], idle: bool, wanted: &mut Option<Wanted>) -> bool {
    let colors = theme::palette(ui);
    let name = if chosen.len() == 1 { plural(thing).trim_end_matches('s') } else { plural(thing) };
    let bytes: u64 = chosen.iter().filter_map(|row| row.size).sum();
    let frees = match thing {
        _ if bytes == 0 => String::new(),
        // They can share parts with images that stay.
        Thing::Image => format!("Frees up to {}", format::size(Some(bytes))),
        _ => format!("Frees {}", format::size(Some(bytes))),
    };
    egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.accent_button))
        .corner_radius(12)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} {name} chosen", chosen.len())).font(theme::semibold(14.0)));
                ui.label(RichText::new(frees).color(colors.secondary));
                widgets::right_aligned(ui, |ui| {
                    let text = format!("Remove {} {}...", chosen.len(), capital(name));
                    if widgets::primary_button(ui, icons::TRASH, &text, "", idle).clicked() {
                        let items = chosen.iter().map(|row| row.item.clone()).collect();
                        *wanted = Some(Wanted::Remove(Remove { thing, items, bulk: true }));
                    }
                    widgets::icon_button(ui, "", "Clear", "Clear the choice", true).clicked()
                })
                .inner
            })
            .inner
        })
        .inner
}

/// An empty volume is not one that Docker could not measure.
fn measured(bytes: Option<u64>) -> String {
    if bytes == Some(0) { "0 B".into() } else { format::size(bytes) }
}

/// What the user clicked on.
enum Wanted {
    Remove(Remove),
    /// The ID and name of a container.
    Logs(String, String),
    /// And whether it can be removed.
    Details(Thing, Item, bool),
}

/// Everything of one kind.
struct Table {
    columns: Vec<Column>,
    rows: Vec<Row>,
    note: &'static str,
    /// What to say while there are no rows yet.
    instead: Option<String>,
}

struct Row {
    item: Item,
    /// What a screen reader says.
    label: String,
    /// What the filter looks at.
    words: String,
    in_use: bool,
    removable: bool,
    size: Option<u64>,
    /// Of a container.
    project: String,
    running: Option<bool>,
    /// All but the last column, which has the buttons.
    cells: Vec<Vec<(String, Tone)>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Normal,
    Secondary,
    Muted,
    Critical,
}

impl Table {
    fn new(thing: Thing, docker: &Docker, sizes: Option<&Result<Sizes, String>>) -> Self {
        match (thing, sizes) {
            (Thing::Container, _) => containers(docker),
            (Thing::Image, Some(Ok(sizes))) => images(docker, &sizes.images),
            (Thing::Volume, Some(Ok(sizes))) => volumes(docker, &sizes.volumes),
            (Thing::Image | Thing::Volume, _) => {
                let text = if sizes.is_none() { "They are being measured." } else { "They could not be read." };
                Table { columns: Vec::new(), rows: Vec::new(), note: "", instead: Some(text.into()) }
            }
            _ => networks(docker),
        }
    }

    fn show(
        &self,
        ui: &mut Ui,
        thing: Thing,
        filter: &mut Filter,
        chosen: &mut HashSet<(Thing, String)>,
        idle: bool,
        wanted: &mut Option<Wanted>,
    ) {
        if let Some(text) = &self.instead {
            ui.weak(text);
            return;
        }
        if self.rows.is_empty() {
            ui.weak(format!("There are no {}.", plural(thing)));
            return;
        }
        ui.horizontal(|ui| {
            let hint = if thing == Thing::Container { "Name, image, port..." } else { "Name, container..." };
            let width = (ui.available_width() - 250.0).clamp(120.0, 300.0);
            widgets::search_field(ui, "Filter", hint, width, &mut filter.text);
            let choices = [(Show::All, "All"), (Show::Used, "In use"), (Show::Unused, "Unused")];
            widgets::segments(ui, &mut filter.show, &choices);
        });
        let shown: Vec<&Row> = self.rows.iter().filter(|row| filter.matches(row)).collect();
        if shown.is_empty() {
            ui.weak(format!("No {} match the filter.", plural(thing)));
            return;
        }

        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(8.0);
        widgets::table_header(ui, &self.columns);
        let has_projects = shown.iter().any(|row| !row.project.is_empty());
        let mut project = None;
        for row in &shown {
            if has_projects && project != Some(&row.project) {
                project = Some(&row.project);
                project_title(ui, &row.project, &shown);
            }
            let key = (thing, row.item.id.clone());
            let was_chosen = row.removable && chosen.contains(&key);
            let mut is_chosen = was_chosen;
            let response = widgets::lined_row(ui, &row.label, &self.columns, was_chosen, |ui, column| {
                if column + 1 == self.columns.len() {
                    row.buttons(ui, thing, idle, wanted);
                    return;
                }
                if column == 0 {
                    if self.rows.iter().any(|row| row.removable) {
                        choose_box(ui, &row.item.name, row.removable, &mut is_chosen);
                    }
                    if let Some(running) = row.running {
                        let colors = theme::palette(ui);
                        widgets::dot(ui, if running { colors.success } else { colors.muted });
                    }
                }
                row.cell(ui, column);
            });
            let hint = format!("{}\n{}\nClick for details", row.item.name, row.item.detail);
            if response.on_hover_text(hint).clicked() {
                *wanted = Some(Wanted::Details(thing, row.item.clone(), row.removable));
            }
            if is_chosen && !was_chosen {
                chosen.insert(key);
            } else if was_chosen && !is_chosen {
                chosen.remove(&key);
            }
        }
        if !self.note.is_empty() {
            ui.add_space(10.0);
            ui.weak(RichText::new(self.note).size(13.0));
        }
    }
}

impl Row {
    fn new(item: Item, cells: Vec<Vec<(String, Tone)>>) -> Self {
        let label = item.name.clone();
        let words = item.name.clone();
        Self {
            item,
            label,
            words,
            in_use: false,
            removable: false,
            size: None,
            project: String::new(),
            running: None,
            cells,
        }
    }

    fn cell(&self, ui: &mut Ui, column: usize) {
        let colors = theme::palette(ui);
        ui.spacing_mut().item_spacing.x = 4.0;
        for (text, tone) in &self.cells[column] {
            let color = match tone {
                Tone::Normal => colors.text,
                Tone::Secondary => colors.secondary,
                Tone::Muted => colors.muted,
                Tone::Critical => colors.critical,
            };
            widgets::text(ui, RichText::new(text).color(color));
        }
    }

    /// From the right edge inwards, so that they stand below each other.
    fn buttons(&self, ui: &mut Ui, thing: Thing, idle: bool, wanted: &mut Option<Wanted>) {
        let item = &self.item;
        widgets::right_aligned(ui, |ui| {
            ui.spacing_mut().button_padding.x = 8.0;
            ui.spacing_mut().item_spacing.x = 4.0;
            if !self.removable {
                // As wide as the button, so that those for logs stand below each other.
                ui.allocate_space(vec2(33.0, 1.0));
            } else if widgets::quiet_button(ui, icons::TRASH, &format!("Remove {}", item.name), idle) {
                *wanted = Some(Wanted::Remove(Remove { thing, items: vec![item.clone()], bulk: false }));
            }
            if thing == Thing::Container
                && widgets::quiet_button(ui, icons::LOGS, &format!("Logs of {}", item.name), true)
            {
                *wanted = Some(Wanted::Logs(item.id.clone(), item.name.clone()));
            }
        });
    }
}

/// Above the containers of a project, with how many of them run.
fn project_title(ui: &mut Ui, project: &str, rows: &[&Row]) {
    let of_it = rows.iter().filter(|row| row.project == project);
    let (count, running) =
        of_it.fold((0, 0), |(count, running), row| (count + 1, running + usize::from(row.running == Some(true))));
    let containers = if count == 1 { "container" } else { "containers" };
    let state = match running {
        0 if count == 1 => "stopped".into(),
        0 => "all stopped".into(),
        _ if count == 1 => "running".into(),
        _ if running == count => "all running".into(),
        _ => format!("{running} running"),
    };
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        let title = if project.is_empty() { "Without a project" } else { project };
        ui.label(RichText::new(title).font(theme::semibold(14.0)));
        ui.weak(RichText::new(format!("{count} {containers}, {state}")).size(13.0));
    });
}

/// What cannot be removed has room in place of a box, so that all names begin at the same place.
fn choose_box(ui: &mut Ui, name: &str, removable: bool, chosen: &mut bool) {
    let size = 22.0;
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if !removable {
        return;
    }
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect));
    ui.spacing_mut().interact_size = vec2(size, size);
    // The usual line can hardly be seen on a card.
    ui.visuals_mut().widgets.inactive.bg_stroke.color = theme::palette(&ui).muted;
    let response = ui.add(Checkbox::without_text(chosen));
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, *chosen, format!("Choose {name}")));
}

fn capital(word: &str) -> String {
    word[..1].to_uppercase() + &word[1..]
}

fn containers(docker: &Docker) -> Table {
    // Without one that runs, these columns would be empty.
    let is_live = docker.containers.iter().any(|container| container.running);
    let mut columns = vec![("Container", 2.2), ("Status", 2.7), ("Image", 1.9)];
    if is_live {
        columns.extend([("CPU", 0.7), ("Memory", 0.9), ("Ports", 1.4)]);
    }
    columns.push(("", 1.0));

    let row = |container: &Container| {
        let mut cells = vec![
            vec![(docker.short_name(container), Tone::Normal)],
            status(&container.status),
            vec![(container.image.clone(), Tone::Secondary)],
        ];
        if is_live {
            let stats = container.stats.as_ref();
            let cpu = stats.map_or(String::new(), |stats| format!("{:.1}%", stats.cpu_percent));
            let memory = stats.map_or(String::new(), |stats| format::size(Some(stats.memory)));
            cells.extend([cpu, memory, container.ports.clone()].map(|text| vec![(text, Tone::Normal)]));
        }
        Row {
            label: format!("{}, {}", container.name, container.status),
            words: [
                container.name.as_str(),
                &container.id,
                &container.image,
                &container.status,
                &container.ports,
                &container.networks,
                &container.mounts.join(" "),
            ]
            .join(" "),
            in_use: !container.has_ended(),
            removable: container.has_ended(),
            project: container.project.clone(),
            running: Some(container.running),
            ..Row::new(Item::new(&container.id, &container.name, &container.status), cells)
        }
    };
    let mut rows: Vec<Row> = docker.containers.iter().map(row).collect();
    // Projects in which something runs come first, and what has none at the end.
    let busy: HashSet<String> =
        rows.iter().filter(|row| row.running == Some(true)).map(|row| row.project.clone()).collect();
    rows.sort_by_key(|row| (row.project.is_empty(), !busy.contains(&row.project), row.project.clone()));
    Table { columns, rows, note: "", instead: None }
}

/// "Exited (0) 4 days ago" in words that say whether something went wrong.
fn status(status: &str) -> Vec<(String, Tone)> {
    // The others are how Docker, or Ctrl+C, stops one.
    const FINE: [&str; 4] = ["0", "130", "137", "143"];
    if let Some((code, when)) = status.strip_prefix("Exited (").and_then(|rest| rest.split_once(") ")) {
        return match FINE.contains(&code) {
            true => vec![(format!("Stopped {when}"), Tone::Secondary)],
            false => vec![(format!("Ended with code {code}"), Tone::Critical), (when.into(), Tone::Secondary)],
        };
    }
    match status {
        "Created" => vec![("Not started yet".into(), Tone::Secondary)],
        _ if status.contains("(unhealthy)") => vec![(status.into(), Tone::Critical)],
        _ => vec![(status.into(), Tone::Normal)],
    }
}

/// `count` is what Docker says itself, as not every user can be recognised.
fn used_by(docker: &Docker, users: &[&Container], count: Option<u32>) -> Vec<(String, Tone)> {
    if !users.is_empty() {
        let names: Vec<_> = users.iter().map(|container| docker.short_name(container)).collect();
        return vec![(names.join(", "), Tone::Secondary)];
    }
    let text = match count {
        Some(0) => "Nothing".into(),
        Some(1) => "1 container".into(),
        Some(count) => format!("{count} containers"),
        None => "—".into(),
    };
    vec![(text, Tone::Muted)]
}

fn names(users: &[&Container]) -> Vec<String> {
    users.iter().map(|container| container.name.clone()).collect()
}

fn images(docker: &Docker, images: &[Image]) -> Table {
    let row = |image: &Image| {
        let users = docker.users_of_image(image);
        let is_unused = image.containers == Some(0);
        let detail = format!("{}, {}", format::size(image.size), image.created);
        let cells = vec![
            vec![(image.name.clone(), Tone::Normal)],
            vec![(format::size(image.size), Tone::Normal)],
            vec![(image.created.clone(), Tone::Secondary)],
            used_by(docker, &users, image.containers),
        ];
        Row {
            words: format!("{} {} {}", image.name, image.id, names(&users).join(" ")),
            in_use: !is_unused,
            removable: is_unused,
            size: image.size,
            ..Row::new(Item::new(&image.id, &image.name, &detail), cells)
        }
    };
    let columns = vec![("Image", 3.0), ("Size", 0.9), ("Created", 1.2), ("Used by", 2.0), ("", 0.6)];
    let note = "Images can share parts, so together they can take less than their sizes added up.";
    Table { columns, rows: images.iter().map(row).collect(), note, instead: None }
}

fn volumes(docker: &Docker, volumes: &[Volume]) -> Table {
    // Nearly always "local", which says nothing.
    let has_drivers = volumes.iter().any(|volume| volume.driver != "local");
    let row = |volume: &Volume| {
        let users = docker.users_of_volume(&volume.name);
        let is_unused = volume.containers == Some(0) && users.is_empty();
        let mut cells = vec![
            vec![(volume.name.clone(), Tone::Normal)],
            vec![(measured(volume.size), Tone::Normal)],
            used_by(docker, &users, volume.containers),
        ];
        if has_drivers {
            cells.push(vec![(volume.driver.clone(), Tone::Secondary)]);
        }
        let users = if users.is_empty() { "No container".into() } else { names(&users).join(", ") };
        Row {
            label: format!("{}, {}, {users}", volume.name, measured(volume.size)),
            words: format!("{} {users} {}", volume.name, volume.driver),
            in_use: !is_unused,
            removable: is_unused,
            size: volume.size,
            ..Row::new(Item::new(&volume.name, &volume.name, &measured(volume.size)), cells)
        }
    };
    let mut columns = vec![("Volume", 3.6), ("Size", 0.9), ("Used by", 2.0)];
    if has_drivers {
        columns.push(("Driver", 0.9));
    }
    columns.push(("", 0.6));
    Table { columns, rows: volumes.iter().map(row).collect(), note: "", instead: None }
}

fn networks(docker: &Docker) -> Table {
    let row = |network: &Network| {
        let users = docker.users_of_network(&network.name);
        let cells = vec![
            vec![(network.name.clone(), Tone::Normal)],
            vec![(network.driver.clone(), Tone::Secondary)],
            used_by(docker, &users, Some(0)),
        ];
        Row {
            words: format!("{} {} {} {}", network.name, network.driver, network.scope, names(&users).join(" ")),
            in_use: !users.is_empty(),
            removable: docker.is_unused(network),
            ..Row::new(Item::new(&network.name, &network.name, &network.driver), cells)
        }
    };
    let columns = vec![("Network", 3.0), ("Driver", 1.2), ("Used by", 2.6), ("", 0.6)];
    let note = "Docker makes bridge, host and none itself, so they cannot be removed.";
    Table { columns, rows: docker.networks.iter().map(row).collect(), note, instead: None }
}

/// What the user wants to remove: one thing, or some of all that are unused.
struct Remove {
    thing: Thing,
    items: Vec<Item>,
    bulk: bool,
}

#[derive(Clone)]
struct Item {
    /// What Docker is told.
    id: String,
    name: String,
    detail: String,
    chosen: bool,
}

impl Item {
    fn new(id: &str, name: &str, detail: &str) -> Self {
        Self { id: id.into(), name: name.into(), detail: detail.into(), chosen: true }
    }
}

fn plural(thing: Thing) -> &'static str {
    match thing {
        Thing::Container => "containers",
        Thing::Image => "images",
        Thing::Volume => "volumes",
        Thing::Network => "networks",
        Thing::BuildCache => "caches",
    }
}

/// What the user should know before it is gone.
fn consequence(thing: Thing) -> &'static str {
    match thing {
        Thing::Container => "Files and logs inside a container are gone with it. Its volumes and its image are kept.",
        Thing::Image => {
            "An image from a registry can be downloaded again. One that you built or loaded yourself and did not push \
             anywhere is gone for good."
        }
        Thing::Volume => {
            "Volumes hold data, such as databases. It is gone for good. A volume can also belong to a project whose \
             containers are removed at the moment, for example after docker compose down."
        }
        Thing::Network => "Docker Compose makes the networks of a project again when it starts.",
        Thing::BuildCache => {
            "The next builds start from the beginning, which can take long and downloads a lot. Images, containers \
             and volumes are kept."
        }
    }
}

impl App {
    fn ask_to_remove(&mut self, distro: String, remove: Remove) {
        let title = format!("Remove {} from {distro}?", remove.items[0].name);
        let text = format!("{} This cannot be undone.", consequence(remove.thing));
        self.ask(&title, &text, "Remove", move |app, ctx| app.remove(ctx, distro, remove.thing, remove.items));
    }

    fn remove(&mut self, ctx: &egui::Context, distro: String, thing: Thing, items: Vec<Item>) {
        let busy = match &items[..] {
            [item] => format!("Removing {} from {distro}...", item.name),
            _ => format!("Removing {} {} from {distro}...", items.len(), plural(thing)),
        };
        let ids: Vec<String> = items.iter().map(|item| item.id.clone()).collect();
        let name = distro.clone();
        let task = move |wsl: &Wsl, progress: &Progress| wsl.docker_remove(&name, thing, &ids, progress);
        self.operate_showing(ctx, &busy, task, move |app, _, removed| {
            // The new measurement can take long, so the rest stays in view until then.
            if let Some(Ok(sizes)) = app.docker.sizes.as_mut().filter(|_| app.docker.distro.as_ref() == Some(&distro)) {
                match thing {
                    Thing::Image => sizes.images.retain(|image| !removed.gone.contains(&image.id)),
                    Thing::Volume => sizes.volumes.retain(|volume| !removed.gone.contains(&volume.name)),
                    _ => {}
                }
            }
            app.status = match removed.gone.len() {
                _ if thing == Thing::BuildCache => format!("Deleted the build cache in {distro}."),
                0 => String::new(),
                1 => format!("Removed 1 {} from {distro}.", plural(thing).trim_end_matches('s')),
                count => format!("Removed {count} {} from {distro}.", plural(thing)),
            };
            if !removed.problems.is_empty() {
                let problem = |(id, why): &(String, String)| {
                    let name = items.iter().find(|item| &item.id == id).map_or(id, |item| &item.name);
                    format!("{name}: {why}")
                };
                let problems: Vec<String> = removed.problems.iter().map(problem).collect();
                app.inform("Not everything could be removed", &problems.join("\n\n"));
            }
        });
    }
}

/// More about one thing: where it is, and what uses it.
pub struct DetailsDialog {
    distro: String,
    thing: Thing,
    item: Item,
    removable: bool,
    details: Option<Result<Details, String>>,
    reading: bool,
}

impl DetailsDialog {
    fn new(distro: String, thing: Thing, item: Item, removable: bool) -> Self {
        Self { distro, thing, item, removable, details: None, reading: false }
    }

    pub fn show(mut self, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        self.read(app, ctx);
        let mut other = None;
        let mut remove = false;
        let mut logs = false;
        let modal = widgets::dialog(ctx, egui::Id::unique("details")).show(ctx, |ui| {
            ui.set_width(600.0);
            ui.add(Label::new(RichText::new(&self.item.name).font(theme::semibold(18.0))).truncate());
            let kind = capital(plural(self.thing).trim_end_matches('s'));
            ui.weak(format!("{kind} in {}: {}", self.distro, self.item.detail));
            ui.add_space(6.0);
            let height = (ctx.content_rect().height() - 220.0).max(120.0);
            ScrollArea::vertical().max_height(height).show(ui, |ui| match &self.details {
                None => drop(ui.spinner()),
                Some(Err(error)) => drop(ui.label(format!("The details could not be read: {error}"))),
                Some(Ok(details)) => {
                    for (title, value) in self.live(app).iter().chain(&details.facts) {
                        fact(ui, title, value);
                    }
                    if self.thing != Thing::Container {
                        other = self.users(ui, details);
                    }
                }
            });
            ui.add_space(10.0);
            widgets::right_aligned(ui, |ui| {
                let close = ui.button("Close").clicked();
                let idle = app.busy.is_none();
                remove = self.removable && widgets::icon_button(ui, icons::TRASH, "Remove...", "", idle).clicked();
                logs = self.thing == Thing::Container
                    && widgets::icon_button(ui, icons::LOGS, "Show Logs", "", true).clicked();
                close
            })
            .inner
        });
        if logs {
            return Some(Dialog::Logs(LogsDialog::new(self.distro, self.item.id, self.item.name)));
        }
        if remove {
            app.ask_to_remove(self.distro, Remove { thing: self.thing, items: vec![self.item], bulk: false });
            return None;
        }
        if other.is_some() {
            return other.map(Dialog::Details);
        }
        if modal.inner || modal.should_close() { None } else { Some(Dialog::Details(self)) }
    }

    /// What the page measures anyway, for a container that runs.
    fn live(&self, app: &App) -> Vec<(String, String)> {
        let Some(Ok(State::Ready(docker))) = &app.docker.state else {
            return Vec::new();
        };
        let container = docker.containers.iter().find(|c| self.thing == Thing::Container && c.id == self.item.id);
        let Some(stats) = container.and_then(|container| container.stats.as_ref()) else {
            return Vec::new();
        };
        let used = format!(
            "{:.1}% of one core, {} of memory, {} processes",
            stats.cpu_percent,
            format::size(Some(stats.memory)),
            stats.processes
        );
        let facts = [
            ("Uses", used),
            ("Network", format!("{} received / sent", stats.network)),
            ("Disk", format!("{} read / written", stats.disk)),
        ];
        facts.map(|(title, value)| (title.to_string(), value)).into()
    }

    /// The containers that use it. Returns the one the user wants to see.
    fn users(&self, ui: &mut Ui, details: &Details) -> Option<DetailsDialog> {
        ui.add_space(8.0);
        ui.strong("Used by");
        if details.users.is_empty() {
            ui.weak("No container uses it, not even a stopped one.");
        }
        let mut other = None;
        for user in &details.users {
            widgets::right_aligned(ui, |ui| {
                ui.add_space(12.0);
                if widgets::icon_button(ui, "", "Details", &format!("Details of {}", user.name), true).clicked() {
                    let ended = ["exited", "created", "dead"].contains(&user.state.as_str());
                    let item = Item::new(&user.id, &user.name, &user.state);
                    other = Some(DetailsDialog::new(self.distro.clone(), Thing::Container, item, ended));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let colors = theme::palette(ui);
                    widgets::dot(ui, if user.state == "running" { colors.success } else { colors.muted });
                    ui.label(&user.name);
                    ui.weak(&user.state);
                    ui.add(Label::new(&user.place).truncate()).on_hover_text(&user.place);
                });
            });
        }
        other
    }

    fn read(&mut self, app: &App, ctx: &egui::Context) {
        // A script would start a distribution again that is just being stopped.
        if self.reading || self.details.is_some() || app.busy.is_some() {
            return;
        }
        self.reading = true;
        let (distro, thing, id) = (self.distro.clone(), self.thing, self.item.id.clone());
        app.work(ctx, move |wsl| {
            let details = wsl.docker_details(&distro, thing, &id);
            Message::Then(Box::new(move |app, _| {
                if let Some(Dialog::Details(dialog)) = &mut app.dialog
                    && (dialog.thing, &dialog.item.id) == (thing, &id)
                {
                    dialog.details = Some(details);
                }
            }))
        });
    }
}

fn fact(ui: &mut Ui, title: &str, value: &str) {
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(100.0, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_min_width(100.0);
            ui.weak(title);
        });
        ui.add(Label::new(value).wrap());
    });
}

/// Everything of one kind that nothing uses, to choose from.
pub struct RemoveDialog {
    distro: String,
    thing: Thing,
    items: Vec<Item>,
}

impl RemoveDialog {
    pub fn show(mut self, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let mut start = false;
        let modal = widgets::dialog(ctx, egui::Id::unique("remove")).show(ctx, |ui| {
            ui.set_width(560.0);
            let unused = if self.thing == Thing::Container { "stopped" } else { "unused" };
            let title = format!("Remove {unused} {} from {}", plural(self.thing), self.distro);
            ui.label(RichText::new(title).font(theme::semibold(18.0)));
            ui.add_space(6.0);
            let text = format!("{} This cannot be undone.", consequence(self.thing));
            if matches!(self.thing, Thing::Image | Thing::Volume) {
                warning(ui, &text)
            } else {
                drop(ui.weak(text))
            }
            ui.add_space(6.0);

            let mut all = self.items.iter().all(|item| item.chosen);
            if self.items.len() > 1 && ui.checkbox(&mut all, "Choose all").changed() {
                self.items.iter_mut().for_each(|item| item.chosen = all);
            }
            let height = (ctx.content_rect().height() - 320.0).clamp(80.0, 360.0);
            ScrollArea::vertical().max_height(height).show(ui, |ui| {
                for item in &mut self.items {
                    widgets::right_aligned(ui, |ui| {
                        ui.add_space(12.0);
                        ui.weak(&item.detail);
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                            ui.checkbox(&mut item.chosen, &item.name).on_hover_text(&item.name);
                        });
                    });
                }
            });
            ui.add_space(10.0);

            let count = self.items.iter().filter(|item| item.chosen).count();
            widgets::right_aligned(ui, |ui| {
                let ready = count > 0 && app.busy.is_none();
                start = widgets::primary_button(ui, icons::TRASH, "Remove", "", ready).clicked();
                let close = ui.button("Cancel").clicked();
                ui.weak(format!("{count} of {} chosen", self.items.len()));
                close
            })
            .inner
        });
        if start {
            let chosen = self.items.into_iter().filter(|item| item.chosen).collect();
            app.remove(ctx, self.distro, self.thing, chosen);
            return None;
        }
        if modal.inner || modal.should_close() { None } else { Some(Dialog::Remove(self)) }
    }
}

/// The last lines a container wrote. New ones appear while it is open.
pub struct LogsDialog {
    distro: String,
    id: String,
    name: String,
    lines: Option<Result<Vec<String>, String>>,
    reading: bool,
    due: Option<Instant>,
}

impl LogsDialog {
    fn new(distro: String, id: String, name: String) -> Self {
        Self { distro, id, name, lines: None, reading: false, due: None }
    }

    pub fn show(mut self, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        self.read_when_due(app, ctx);
        let window = ctx.content_rect().size();
        let modal = widgets::dialog(ctx, egui::Id::unique("logs")).show(ctx, |ui| {
            ui.set_width((window.x - 120.0).min(960.0));
            ui.label(RichText::new(format!("Logs of {}", self.name)).font(theme::semibold(18.0)));
            ui.add_space(6.0);
            widgets::card(ui, |ui| {
                ui.set_height((window.y - 230.0).max(120.0));
                match &self.lines {
                    None => drop(ui.spinner()),
                    Some(Err(error)) => drop(ui.label(format!("The logs could not be read: {error}"))),
                    Some(Ok(lines)) if lines.is_empty() => drop(ui.weak("It has not written anything yet.")),
                    Some(Ok(lines)) => widgets::output(ui, lines.len(), |index| &lines[index]),
                }
            });
            ui.add_space(8.0);
            widgets::right_aligned(ui, |ui| {
                let close = ui.button("Close").clicked();
                if let Some(Ok(lines)) = self.lines.as_ref().filter(|lines| lines.as_ref().is_ok_and(|l| !l.is_empty()))
                {
                    if widgets::icon_button(ui, icons::COPY, "Copy", "Copy the logs", true).clicked() {
                        ui.ctx().copy_text(lines.iter().map(|line| format!("{line}\n")).collect());
                    }
                    ui.weak("The last 1000 lines at most. New ones appear by themselves.");
                }
                close
            })
            .inner
        });
        if modal.inner || modal.should_close() { None } else { Some(Dialog::Logs(self)) }
    }

    fn read_when_due(&mut self, app: &App, ctx: &egui::Context) {
        if self.reading || app.busy.is_some() || ctx.input(|input| input.viewport().minimized == Some(true)) {
            return;
        }
        let now = Instant::now();
        if let Some(due) = self.due.filter(|&due| due > now) {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.reading = true;
        let (distro, id) = (self.distro.clone(), self.id.clone());
        app.work(ctx, move |wsl| {
            let lines = wsl.docker_logs(&distro, &id);
            Message::Then(Box::new(move |app, _| {
                if let Some(Dialog::Logs(dialog)) = &mut app.dialog
                    && dialog.id == id
                {
                    dialog.reading = false;
                    dialog.due = Some(Instant::now() + LOG_INTERVAL);
                    dialog.lines = Some(lines);
                }
            }))
        });
    }
}
