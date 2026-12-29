//! The Clean Up dialog: caches and old files to delete, each with its size, in a distribution or in
//! Windows.

use eframe::egui::{self, RichText, ScrollArea, Ui};

use super::{App, Dialog, icons, theme, widgets};
use crate::cleanup::windows::{self, Folders};
use crate::cleanup::{Cleaned, Found, linux};
use crate::core::format;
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

    fn find(&self, wsl: &Wsl) -> Result<Vec<Found>, String> {
        match self {
            Place::Windows => Ok(windows::find(&Folders::of_user())),
            Place::Distro(name) => linux::find(wsl, name),
        }
    }

    fn clean(&self, wsl: &Wsl, chosen: &[Found]) -> Result<Cleaned, String> {
        match self {
            Place::Windows => Ok(windows::clean(&Folders::of_user(), chosen)),
            Place::Distro(name) => linux::clean(wsl, name, chosen),
        }
    }
}

pub struct CleanUpDialog {
    place: Place,
    /// What was found and whether it is chosen; nothing until it was read.
    found: Option<Vec<(Found, bool)>>,
    can_shrink: bool,
}

impl CleanUpDialog {
    pub fn open(app: &mut App, ctx: &egui::Context, place: Place) {
        let shrinks = |d: &Distro| d.name == place.name() && d.version == 2 && !d.sparse;
        let has_disk = place != Place::Windows && app.distros().iter().any(shrinks);
        let busy = format!("Looking for files to clean up in {}...", place.name());
        app.dialog = Some(Dialog::CleanUp(Self { place: place.clone(), found: None, can_shrink: false }));
        let find = move |wsl: &Wsl| Ok((place.find(wsl)?, has_disk && wsl.can_shrink()));
        app.operate(ctx, &busy, find, |app, _, (found, can_shrink)| {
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
            self.list(ui, idle);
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

    fn list(&mut self, ui: &mut Ui, idle: bool) {
        let Some(found) = &mut self.found else {
            ui.horizontal(|ui| {
                if idle {
                    ui.weak("It could not be read what can be cleaned up.");
                } else {
                    ui.spinner();
                    ui.label("Looking for caches and old files. This can take a minute...");
                }
            });
            return;
        };
        if found.is_empty() {
            ui.label("There is nothing worth cleaning up.");
            return;
        }
        ui.weak("Caches and old files that nothing needs are chosen already.");
        ui.add_space(4.0);
        ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for (found, chosen) in found {
                ui.horizontal(|ui| {
                    ui.add_enabled(idle, egui::Checkbox::new(chosen, found.kind.title));
                    widgets::right_aligned(ui, |ui| {
                        ui.add_space(12.0);
                        ui.label(format::size(Some(found.bytes)));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            widgets::text(ui, RichText::new(found.kind.detail).size(13.0).weak());
                        });
                    });
                });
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
        let task = move |wsl: &Wsl| place.clean(wsl, &chosen);
        self.operate(ctx, &busy, task, move |app, ctx, cleaned| {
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
