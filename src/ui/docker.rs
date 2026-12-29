//! The Docker page: containers with their live figures and logs, what images and volumes take, and
//! removing what nothing uses.

use std::time::{Duration, Instant};

use eframe::egui::{self, RichText, ScrollArea, Ui};

use super::actions::Action;
use super::cleanup::warning;
use super::usage::{INTERVALS, tile};
use super::{App, Dialog, Installed, Message, Page, icons, theme, widgets};
use crate::core::format;
use crate::core::progress::Progress;
use crate::docker::{Container, Docker, Image, Kind, Network, Sizes, State, Thing, Volume};
use crate::wsl::Wsl;

/// How often open logs are read again.
const LOG_INTERVAL: Duration = Duration::from_secs(3);

const CONTAINERS: [(&str, f32); 7] =
    [("Container", 2.0), ("Status", 2.0), ("Image", 1.8), ("CPU", 0.8), ("Memory", 0.9), ("Ports", 1.5), ("", 1.45)];
const KINDS: [(&str, f32); 5] = [("Data", 1.6), ("Number", 0.8), ("In use", 0.8), ("Size", 1.0), ("Can be freed", 1.0)];
const IMAGES: [(&str, f32); 5] = [("Image", 3.0), ("Size", 1.0), ("Created", 1.4), ("Containers", 1.0), ("", 0.6)];
const VOLUMES: [(&str, f32); 5] = [("Volume", 3.0), ("Size", 1.0), ("Used by", 2.0), ("Driver", 0.8), ("", 0.6)];
const NETWORKS: [(&str, f32); 4] = [("Network", 3.0), ("Driver", 1.0), ("Scope", 1.0), ("", 0.6)];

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
}

impl DockerPage {
    pub fn read_soon(&mut self) {
        self.due = None;
        self.sizes_due = true;
    }

    fn choose(&mut self, distro: Option<String>) {
        self.distro = distro;
        (self.state, self.sizes) = (None, None);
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

        let mut chosen = distro.clone();
        let mut interval = self.settings.usage_interval;
        let names: Vec<String> = self.own_distros().map(|d| d.name.clone()).collect();
        let choices: Vec<_> = names.iter().map(|name| (name.clone(), name.as_str())).collect();
        ui.horizontal(|ui| {
            widgets::choose_inline(ui, "Distribution", &mut chosen, &choices);
            ui.add_space(12.0);
            widgets::choose_inline(ui, "Measure", &mut interval, &INTERVALS);
        });
        ui.add_space(4.0);

        let mut request = None;
        let mut logs = None;
        let mut remove = None;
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
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    figures(ui, docker, self.docker.sizes.as_ref());
                    containers(ui, docker, idle, &mut logs, &mut remove);
                    match &self.docker.sizes {
                        None => widgets::card(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.weak("Measuring images and volumes. With large volumes this takes a while.");
                            });
                        }),
                        Some(Err(error)) => widgets::card(ui, |ui| {
                            ui.label(format!("The sizes could not be read: {error}"));
                        }),
                        Some(Ok(sizes)) => {
                            data(ui, &sizes.kinds, idle, &mut remove);
                            images(ui, &sizes.images, idle, &mut remove);
                            volumes(ui, &sizes.volumes, docker, idle, &mut remove);
                        }
                    }
                    networks(ui, docker, idle, &mut remove);
                    ui.weak(format!("Docker {} · {}", docker.version, docker.system));
                });
            }
        }

        let ctx = ui.ctx().clone();
        if interval != self.settings.usage_interval {
            self.settings.usage_interval = interval;
            self.save_settings();
            self.docker.due = None;
            self.usage.interval_changed();
        }
        if chosen != distro {
            self.docker.choose(Some(chosen));
        }
        if let Some(action) = request {
            self.request(&ctx, action);
        }
        match remove {
            Some(Remove { items, bulk: true, thing }) => {
                self.dialog = Some(Dialog::Remove(RemoveDialog { distro, thing, items }));
                return;
            }
            Some(remove) => return self.ask_to_remove(distro, remove),
            None => {}
        }
        if let Some((id, name)) = logs {
            self.dialog = Some(Dialog::Logs(LogsDialog { distro, id, name, lines: None, reading: false, due: None }));
        }
    }
}

fn figures(ui: &mut Ui, docker: &Docker, sizes: Option<&Result<Sizes, String>>) {
    let colors = theme::palette(ui);
    let size = |bytes| format::size(Some(bytes));
    let running = docker.containers.iter().filter(|container| container.running).count();
    ui.columns(4, |columns| {
        let gap = |ui: &mut Ui| ui.add_space(6.0 + ui.spacing().item_spacing.y);
        tile(&mut columns[0], "Running", &running.to_string(), |ui| {
            gap(ui);
            ui.weak(format!("of {} containers", docker.containers.len()));
        });
        tile(&mut columns[1], "CPU", &format!("{:.0}%", docker.cpu_percent()), |ui| {
            widgets::meter(ui, docker.cpu_percent().min(100.0), colors.accent);
            ui.weak(format!("of {} cores", docker.cpus));
        });
        let used = docker.memory_used();
        tile(&mut columns[2], "Memory", &size(used), |ui| {
            widgets::meter(ui, (100.0 * used as f64 / docker.memory.max(1) as f64).min(100.0), colors.memory);
            ui.weak(format!("of {}", size(docker.memory)));
        });
        let sizes = sizes.and_then(|sizes| sizes.as_ref().ok());
        tile(&mut columns[3], "Disk", &format::size(sizes.map(Sizes::total)), |ui| {
            gap(ui);
            ui.weak(match sizes {
                Some(sizes) if sizes.reclaimable() == 0 => "Nothing to free".into(),
                Some(sizes) => format!("{} can be freed", size(sizes.reclaimable())),
                None => "Not measured yet".into(),
            });
        });
    });
}

/// An empty volume is not one that Docker could not measure.
fn measured(bytes: Option<u64>) -> String {
    if bytes == Some(0) { "0 B".into() } else { format::size(bytes) }
}

/// `logs` takes the container whose logs the user wants to read.
fn containers(
    ui: &mut Ui,
    docker: &Docker,
    idle: bool,
    logs: &mut Option<(String, String)>,
    remove: &mut Option<Remove>,
) {
    let item = |container: &Container| Item::new(&container.id, &container.name, &container.status);
    widgets::card(ui, |ui| {
        let ended = docker.containers.iter().filter(|container| container.has_ended()).map(item);
        title(ui, "Containers", "Remove Stopped Containers...", Thing::Container, ended, idle, remove);
        if docker.containers.is_empty() {
            ui.weak("There are no containers.");
            return;
        }
        widgets::table_header(ui, &CONTAINERS);
        ui.spacing_mut().item_spacing.y = 2.0;
        for container in &docker.containers {
            let mut open = false;
            let label = format!("{}, {}", container.name, container.status);
            let stats = container.stats.as_ref();
            let row = widgets::table_row(ui, &label, &CONTAINERS, false, |ui, column| match column {
                0 => {
                    let colors = theme::palette(ui);
                    widgets::dot(ui, if container.running { colors.success } else { colors.muted });
                    widgets::text(ui, &container.name);
                }
                1 => widgets::text(ui, &container.status),
                2 => widgets::text(ui, &container.image),
                3 => widgets::text(ui, stats.map_or("—".into(), |stats| format!("{:.1}%", stats.cpu_percent))),
                4 => widgets::text(ui, format::size(stats.map(|stats| stats.memory))),
                5 => widgets::text(ui, if container.ports.is_empty() { "—" } else { &container.ports }),
                _ => {
                    let name = format!("Logs of {}", container.name);
                    open = widgets::icon_button(ui, icons::LOGS, "", &name, true).clicked();
                    if container.has_ended() {
                        remove_button(ui, Thing::Container, item(container), idle, remove);
                    }
                }
            });
            if row.on_hover_text(details(container)).clicked() || open {
                *logs = Some((container.id.clone(), container.name.clone()));
            }
        }
    });
}

/// What has no column.
fn details(container: &Container) -> String {
    let id: String = container.id.chars().take(12).collect();
    let mut lines =
        vec![format!("Status: {}", container.status), format!("ID: {id}"), format!("Command: {}", container.command)];
    let mut add = |title: &str, text: &str| {
        if !text.is_empty() {
            lines.push(format!("{title}: {text}"));
        }
    };
    add("Image", &container.image);
    add("Ports", &container.ports);
    add("Networks", &container.networks);
    add("Volumes and folders", &container.mounts.join(", "));
    if let Some(stats) = &container.stats {
        add("Network received / sent", &stats.network);
        add("Disk read / written", &stats.disk);
        add("Processes", &stats.processes.to_string());
    }
    lines.join("\n")
}

fn data(ui: &mut Ui, kinds: &[Kind], idle: bool, remove: &mut Option<Remove>) {
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.strong("What Docker keeps on the disk");
            widgets::right_aligned(ui, |ui| {
                let has_cache = kinds.iter().any(|kind| kind.name == "Build cache" && kind.reclaimable > 0);
                if has_cache && widgets::icon_button(ui, icons::BROOM, "Delete Build Cache...", "", idle).clicked() {
                    let items = vec![Item::new("", "the build cache", "")];
                    *remove = Some(Remove { thing: Thing::BuildCache, items, bulk: false });
                }
            });
        });
        widgets::table_header(ui, &KINDS);
        ui.spacing_mut().item_spacing.y = 0.0;
        for kind in kinds {
            widgets::table_row(ui, &kind.name, &KINDS, false, |ui, column| match column {
                0 => widgets::text(ui, &kind.name),
                1 => widgets::text(ui, kind.count.to_string()),
                2 => widgets::text(ui, kind.active.to_string()),
                3 => widgets::text(ui, measured(Some(kind.size))),
                _ => widgets::text(ui, measured(Some(kind.reclaimable))),
            });
        }
    });
}

fn images(ui: &mut Ui, images: &[Image], idle: bool, remove: &mut Option<Remove>) {
    let is_unused = |image: &&Image| image.containers == Some(0);
    let item = |image: &Image| {
        let detail = format!("{}, {}", format::size(image.size), image.created);
        Item::new(&image.id, &image.name, &detail)
    };
    widgets::card(ui, |ui| {
        let unused = images.iter().filter(is_unused).map(item);
        title(ui, "Images", "Remove Unused Images...", Thing::Image, unused, idle, remove);
        if images.is_empty() {
            ui.weak("There are no images.");
            return;
        }
        widgets::table_header(ui, &IMAGES);
        ui.spacing_mut().item_spacing.y = 0.0;
        for image in images {
            let row = widgets::table_row(ui, &image.name, &IMAGES, false, |ui, column| match column {
                0 => widgets::text(ui, &image.name),
                1 => widgets::text(ui, format::size(image.size)),
                2 => widgets::text(ui, &image.created),
                3 => widgets::text(ui, image.containers.map_or("—".into(), |count| count.to_string())),
                _ if is_unused(&image) => remove_button(ui, Thing::Image, item(image), idle, remove),
                _ => {}
            });
            row.on_hover_text(&image.name);
        }
        ui.add_space(4.0);
        ui.weak("Images can share parts, so together they can take less than their sizes added up.");
    });
}

fn volumes(ui: &mut Ui, volumes: &[Volume], docker: &Docker, idle: bool, remove: &mut Option<Remove>) {
    let is_unused = |volume: &&Volume| volume.containers == Some(0) && docker.users_of(&volume.name).is_empty();
    let item = |volume: &Volume| Item::new(&volume.name, &volume.name, &measured(volume.size));
    widgets::card(ui, |ui| {
        let unused = volumes.iter().filter(is_unused).map(item);
        title(ui, "Volumes", "Remove Unused Volumes...", Thing::Volume, unused, idle, remove);
        if volumes.is_empty() {
            ui.weak("There are no volumes.");
            return;
        }
        widgets::table_header(ui, &VOLUMES);
        ui.spacing_mut().item_spacing.y = 0.0;
        for volume in volumes {
            let users = match docker.users_of(&volume.name)[..] {
                [] => "No container".into(),
                ref names => names.join(", "),
            };
            let label = format!("{}, {}, {users}", volume.name, measured(volume.size));
            let row = widgets::table_row(ui, &label, &VOLUMES, false, |ui, column| match column {
                0 => widgets::text(ui, &volume.name),
                1 => widgets::text(ui, measured(volume.size)),
                2 => widgets::text(ui, &users),
                3 => widgets::text(ui, &volume.driver),
                _ if is_unused(&volume) => remove_button(ui, Thing::Volume, item(volume), idle, remove),
                _ => {}
            });
            row.on_hover_text(format!("{}\nUsed by: {users}", volume.name));
        }
    });
}

fn networks(ui: &mut Ui, docker: &Docker, idle: bool, remove: &mut Option<Remove>) {
    let item = |network: &Network| Item::new(&network.name, &network.name, &network.driver);
    widgets::card(ui, |ui| {
        let unused = docker.networks.iter().filter(|network| docker.is_unused(network)).map(item);
        title(ui, "Networks", "Remove Unused Networks...", Thing::Network, unused, idle, remove);
        widgets::table_header(ui, &NETWORKS);
        ui.spacing_mut().item_spacing.y = 0.0;
        for network in &docker.networks {
            widgets::table_row(ui, &network.name, &NETWORKS, false, |ui, column| match column {
                0 => widgets::text(ui, &network.name),
                1 => widgets::text(ui, &network.driver),
                2 => widgets::text(ui, &network.scope),
                _ if docker.is_unused(network) => remove_button(ui, Thing::Network, item(network), idle, remove),
                _ => {}
            });
        }
    });
}

/// What the user wants to remove: one thing, or some of all that are unused.
struct Remove {
    thing: Thing,
    items: Vec<Item>,
    bulk: bool,
}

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

/// The title of a card, with a button for all of its things that nothing uses.
fn title(
    ui: &mut Ui,
    text: &str,
    button: &str,
    thing: Thing,
    unused: impl Iterator<Item = Item>,
    idle: bool,
    remove: &mut Option<Remove>,
) {
    let mut unused = unused.peekable();
    ui.horizontal(|ui| {
        ui.strong(text);
        widgets::right_aligned(ui, |ui| {
            if unused.peek().is_some() && widgets::icon_button(ui, icons::BROOM, button, "", idle).clicked() {
                // Volumes hold data, so the user has to choose each of them.
                let items = unused.map(|item| Item { chosen: thing != Thing::Volume, ..item }).collect();
                *remove = Some(Remove { thing, items, bulk: true });
            }
        });
    });
}

fn remove_button(ui: &mut Ui, thing: Thing, item: Item, idle: bool, remove: &mut Option<Remove>) {
    if widgets::icon_button(ui, icons::TRASH, "", &format!("Remove {}", item.name), idle).clicked() {
        *remove = Some(Remove { thing, items: vec![item], bulk: false });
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
