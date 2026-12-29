//! The Clean Up dialog: caches and old files to delete, each with its size, in a distribution or in
//! Windows.

use eframe::egui::{self, RichText, ScrollArea, Ui};

use super::{App, Dialog, icons, theme, widgets};
use crate::cleanup::windows::{self, Folders};
use crate::cleanup::{Cleaned, Found, LARGEST, linux};
use crate::core::format;
use crate::core::progress::Progress;
use crate::platform;
use crate::wsl::{Distro, Wsl};

/// Where to clean up.
#[derive(Clone, PartialEq)]
pub enum Place {
    Windows,
    Distro(String),
}

impl Place {
    fn name(&self) -> &str {
        match self {
            Place::Windows => "Windows",
            Place::Distro(name) => name,
        }
    }

    fn find(&self, wsl: &Wsl, progress: &Progress) -> Result<Vec<Found>, String> {
        match self {
            Place::Windows => Ok(windows::find(&Folders::of_user(), progress)),
            Place::Distro(name) => linux::find(wsl, name, progress),
        }
    }

    fn clean(&self, wsl: &Wsl, chosen: &[Found], progress: &Progress) -> Result<Cleaned, String> {
        match self {
            Place::Windows => Ok(windows::clean(&Folders::of_user(), chosen, progress)),
            Place::Distro(name) => linux::clean(wsl, name, chosen, progress),
        }
    }
}

pub struct CleanUpDialog {
    place: Place,
    /// What was found and whether it is chosen; nothing until it was read.
    found: Option<Vec<(Found, bool)>>,
    can_shrink: bool,
    /// The kind whose details are shown.
    open: Option<&'static str>,
}

impl CleanUpDialog {
    pub fn open(app: &mut App, ctx: &egui::Context, place: Place) {
        let shrinks = |d: &Distro| d.name == place.name() && d.version == 2 && !d.sparse;
        let has_disk = place != Place::Windows && app.distros().iter().any(shrinks);
        let busy = format!("Looking for files to clean up in {}...", place.name());
        app.dialog = Some(Dialog::CleanUp(Self { place: place.clone(), found: None, can_shrink: false, open: None }));
        let find = move |wsl: &Wsl, progress: &Progress| Ok((place.find(wsl, progress)?, has_disk && wsl.can_shrink()));
        app.operate_showing(ctx, &busy, find, |app, _, (found, can_shrink)| {
            if let Some(Dialog::CleanUp(dialog)) = &mut app.dialog {
                dialog.found = Some(found.into_iter().map(|found| (found.clone(), found.kind.safe)).collect());
                dialog.can_shrink = can_shrink;
            }
        });
    }

    pub fn show(mut self, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let idle = app.busy.is_none();
        let mut start = None;
        let modal = widgets::dialog(ctx, egui::Id::unique("cleanup")).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.label(RichText::new(format!("Clean up {}", self.place.name())).font(theme::semibold(18.0)));
            ui.add_space(6.0);
            self.list(ui, app, idle);
            ui.add_space(10.0);

            let chosen: u64 = self.chosen().map(|found| found.bytes).sum();
            widgets::right_aligned(ui, |ui| {
                let ready = idle && chosen > 0;
                if self.can_shrink
                    && widgets::primary_button(ui, icons::BROOM, "Clean Up and Shrink", "", ready).clicked()
                {
                    start = Some(true);
                }
                if widgets::icon_button(ui, icons::BROOM, "Clean Up", "", ready).clicked() {
                    start = Some(false);
                }
                let close = ui.button("Close").clicked();
                if chosen > 0 {
                    ui.weak(format!("{} chosen", format::size(Some(chosen))));
                }
                close
            })
            .inner
        });
        if let Some(shrink) = start {
            self.ask(app, shrink);
        }
        if modal.inner || modal.should_close() { None } else { Some(Dialog::CleanUp(self)) }
    }

    fn chosen(&self) -> impl Iterator<Item = &Found> {
        self.found.iter().flatten().filter(|(_, chosen)| *chosen).map(|(found, _)| found)
    }

    fn list(&mut self, ui: &mut Ui, app: &mut App, idle: bool) {
        let Some(found) = &mut self.found else {
            if idle {
                ui.weak("It could not be read what can be cleaned up.");
            } else {
                app.show_work(ui);
            }
            return;
        };
        if found.is_empty() {
            ui.label("There is nothing worth cleaning up.");
            return;
        }
        ui.weak("Details shows what is deleted. Caches and old files that nothing needs are chosen already.");
        ui.add_space(4.0);
        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for (found, chosen) in found {
                ui.horizontal(|ui| {
                    ui.add_enabled(idle, egui::Checkbox::new(chosen, found.kind.title));
                    widgets::right_aligned(ui, |ui| {
                        ui.add_space(12.0);
                        let is_open = self.open == Some(found.kind.id);
                        let name = format!("Details of {}", found.kind.title);
                        let button =
                            widgets::icon_button(ui, "", if is_open { "Hide" } else { "Details" }, &name, true);
                        if button.clicked() {
                            self.open = (!is_open).then_some(found.kind.id);
                        }
                        ui.label(format::size(Some(found.bytes)));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            widgets::text(ui, RichText::new(found.kind.detail).size(13.0).weak());
                        });
                    });
                });
                let is_open = self.open == Some(found.kind.id);
                if !found.kind.safe {
                    warning(ui, found.kind.about);
                } else if is_open {
                    ui.label(found.kind.about);
                }
                if is_open {
                    details(ui, app, &self.place, found);
                }
            }
        });
    }

    fn ask(&self, app: &mut App, shrink: bool) {
        let chosen: Vec<Found> = self.chosen().cloned().collect();
        let size = format::size(Some(chosen.iter().map(|found| found.bytes).sum()));
        let titles: Vec<&str> = chosen.iter().map(|found| found.kind.title).collect();
        let place = self.place.clone();
        let name = place.name().to_string();
        let mut text = format!("This deletes from {name}: {}. It cannot be undone.", titles.join(", "));
        for risky in chosen.iter().filter(|found| !found.kind.safe) {
            text += &format!("\n\n{}: {}", risky.kind.title, risky.kind.about);
        }
        if shrink {
            text += &format!("\n\nThen {name} is stopped, with all programs in it, and its disk file is made smaller.");
        }
        let button = if shrink { "Delete and Shrink" } else { "Delete" };
        app.ask(&format!("Delete {size} from {name}?"), &text, button, move |app, ctx| {
            app.dialog = None;
            app.clean_up(ctx, place, chosen, shrink);
        });
    }
}

impl App {
    fn clean_up(&mut self, ctx: &egui::Context, place: Place, chosen: Vec<Found>, shrink: bool) {
        let name = place.name().to_string();
        let busy = format!("Cleaning up {name}... this can take a few minutes.");
        let task = move |wsl: &Wsl, progress: &Progress| place.clean(wsl, &chosen, progress);
        self.operate_showing(ctx, &busy, task, move |app, ctx, cleaned| {
            app.status = describe(&name, &cleaned);
            if !cleaned.problems.is_empty() {
                app.inform("Not everything could be deleted", &cleaned.problems.join("\n"));
            }
            if shrink {
                let cleaned = std::mem::take(&mut app.status);
                app.shrink(ctx, name, false, format!("{cleaned} "));
            }
        });
    }
}

pub(super) fn warning(ui: &mut Ui, text: &str) {
    ui.horizontal_top(|ui| {
        let color = theme::palette(ui).warning;
        ui.label(RichText::new(icons::WARNING).font(theme::icon(16.0)).color(color));
        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
    });
}

/// The folders that are emptied, and the largest things in them.
fn details(ui: &mut Ui, app: &mut App, place: &Place, found: &Found) {
    widgets::card(ui, |ui| {
        if found.kind.id == windows::RECYCLE_BIN {
            if widgets::icon_button(ui, icons::OPEN, "Open Recycle Bin", "", true).clicked() {
                app.error = platform::open("shell:RecycleBinFolder").err();
            }
            return;
        }
        let what = match found.kind.id {
            windows::TEMPORARY => "Files older than a day in",
            "packages" => "Downloaded packages in",
            _ => "Everything in",
        };
        for folder in &found.folders {
            widgets::right_aligned(ui, |ui| {
                if widgets::icon_button(ui, icons::FOLDER, "Open", &format!("Open {folder}"), true).clicked() {
                    let folder = match place {
                        Place::Windows => folder.clone(),
                        Place::Distro(name) => format!(r"\\wsl.localhost\{name}{}", folder.replace('/', r"\")),
                    };
                    app.error = platform::open_folder(&folder).err();
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    widgets::text(ui, RichText::new(format!("{what} {folder}")).strong());
                });
            });
        }
        for (name, bytes) in &found.largest {
            // Below its folder, the rest of the path is enough.
            let inside = found.folders.iter().find_map(|folder| name.strip_prefix(folder.as_str()));
            let short = inside.map_or(name.as_str(), |name| name.trim_start_matches(['/', '\\']));
            widgets::right_aligned(ui, |ui| {
                ui.label(format::size(Some(*bytes)));
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(short).truncate()).on_hover_text(name);
                });
            });
        }
        let listed: u64 = found.largest.iter().map(|(_, bytes)| bytes).sum();
        let rest = found.bytes.saturating_sub(listed);
        if found.largest.is_empty() {
            ui.weak("There is no list of its parts.");
        } else if found.kind.id == "docker-images" {
            // Images share parts, so their sizes do not add up.
            if found.largest.len() == LARGEST {
                ui.weak(format!("These are the {LARGEST} largest; there can be more."));
            }
        } else if rest >= 1 << 20 {
            ui.weak(format!("And smaller ones, {} together", format::size(Some(rest))));
        }
    });
}

fn describe(place: &str, cleaned: &Cleaned) -> String {
    let skipped = match cleaned.skipped {
        0 => String::new(),
        1 => " One file is in use and was left alone.".into(),
        count => format!(" {count} files are in use and were left alone."),
    };
    match cleaned.freed {
        0 => format!("Nothing was freed in {place}.{skipped}"),
        freed => format!("Cleaned up {} in {place}.{skipped}", format::size(Some(freed))),
    }
}
