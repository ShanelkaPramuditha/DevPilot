//! The small forms for cloning, importing and exporting.

use std::path::{Path, PathBuf};

use eframe::egui::{self, ScrollArea, TextEdit, Ui};

use super::{App, Dialog, theme, widgets};
use crate::core::progress::Progress;
use crate::platform::{self, FileType, Pick};
use crate::wsl::copies::ClonePlan;
use crate::wsl::{Distro, Wsl, names};

const ARCHIVE: FileType = ("Tar archive", &["tar"]);
const DISK: FileType = ("Virtual disk or tar archive", &["vhdx", "tar"]);
const ANY_BACKUP: FileType = ("Distribution archives", &["tar", "gz", "xz", "vhdx"]);

pub struct CloneForm {
    original: Distro,
    name: String,
    error: String,
}

impl CloneForm {
    pub fn new(original: Distro, distros: &[Distro]) -> Self {
        let existing: Vec<&str> = distros.iter().map(|d| d.name.as_str()).collect();
        let name = names::suggest_copy(&original.name, &existing);
        Self { original, name, error: String::new() }
    }

    pub fn show(mut self, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let plan = ClonePlan::new(&self.original, self.name.trim());
        let title = format!("Clone {}", self.original.name);
        let answer = form(ctx, &title, "Clone", &self.error, |ui| {
            field(ui, "Name", &mut self.name);
            ui.weak(format!("The copy is stored in {}.", plan.location.display()));
            if self.original.running {
                ui.weak(format!("{} will be stopped while it is copied.", self.original.name));
            }
        });
        match answer {
            None => return Some(Dialog::Clone(self)),
            Some(false) => return None,
            Some(true) => {}
        }

        let existing = app.distros().iter().map(|d| d.name.as_str());
        let checked = names::validate_new(&plan.name, existing).and_then(|()| plan.check_space(&self.original));
        if let Err(error) = checked {
            self.error = error;
            return Some(Dialog::Clone(self));
        }

        let original = self.original;
        let name = original.name.clone();
        let busy = format!("Cloning {} as {}... this can take several minutes.", original.name, plan.name);
        let done = format!("{} is a copy of {}", plan.name, original.name);
        let copy = move |wsl: &Wsl, progress: &Progress| wsl.clone_distro(&original, &plan, progress);
        app.change_stopped_showing(ctx, name, &busy, done, copy);
        None
    }
}

pub struct ImportForm {
    file: String,
    name: String,
    folder: String,
    error: String,
}

impl ImportForm {
    pub fn new() -> Self {
        let folder = platform::local_data().join("wsl").to_string_lossy().into_owned();
        Self { file: String::new(), name: String::new(), folder, error: String::new() }
    }

    pub fn show(mut self, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let answer = form(ctx, "Import a distribution", "Import", &self.error, |ui| {
            if browse_field(ui, "Backup file (.tar, .tar.gz or .vhdx)", &mut self.file) {
                app.pick(ctx, Pick::Open(ANY_BACKUP), "Choose a distribution to import", |app, file| {
                    if let Some(Dialog::Import(form)) = &mut app.dialog {
                        let name = file.file_name().unwrap_or_default().to_string_lossy();
                        form.name = names::of_backup(&name).into();
                        form.file = file.to_string_lossy().into_owned();
                    }
                });
            }
            field(ui, "Name", &mut self.name);
            if browse_field(ui, "Store it in", &mut self.folder) {
                app.pick(ctx, Pick::Folder, "Choose where to store the distribution", |app, folder| {
                    if let Some(Dialog::Import(form)) = &mut app.dialog {
                        form.folder = folder.to_string_lossy().into_owned();
                    }
                });
            }
        });
        match answer {
            None => return Some(Dialog::Import(self)),
            Some(false) => return None,
            Some(true) => {}
        }

        let name = self.name.trim().to_string();
        let file = PathBuf::from(self.file.trim());
        let checked = if !file.is_file() {
            Err("Choose a backup file that exists.".into())
        } else if self.folder.trim().is_empty() {
            Err("Choose a folder to store it in.".into())
        } else {
            names::validate_new(&name, app.distros().iter().map(|d| d.name.as_str()))
        };
        if let Err(error) = checked {
            self.error = error;
            return Some(Dialog::Import(self));
        }

        let location = Path::new(self.folder.trim()).join(&name);
        let done = format!("{name} was imported to {}", location.display());
        let busy = format!("Importing {name}... this can take several minutes.");
        app.change(ctx, busy, done, move |wsl| wsl.import(&name, &location, &file));
        None
    }
}

impl App {
    pub(super) fn export(&mut self, ctx: &egui::Context, distro: String) {
        // WSL 1 has no disk file, so only an archive is possible.
        let is_wsl2 = self.distros().iter().any(|d| d.name == distro && d.version == 2);
        let (kind, extension) = if is_wsl2 { (DISK, "vhdx") } else { (ARCHIVE, "tar") };
        let pick = Pick::Save(format!("{distro}.{extension}"), kind);
        let ctx_later = ctx.clone();
        self.pick(ctx, pick, &format!("Export {distro}"), move |app, file| {
            let is_running = app.distros().iter().any(|d| d.name == distro && d.running);
            let title = format!("Export {distro}?");
            let export = move |app: &mut App, ctx: &egui::Context| {
                let done = format!("{distro} was exported to {}", file.display());
                let busy = format!("Exporting {distro}... this can take several minutes.");
                let original = app.distros().iter().find(|d| d.name == distro).cloned();
                let original = original.unwrap_or_else(|| Distro { name: distro.clone(), ..Default::default() });
                let copy = move |wsl: &Wsl, progress: &Progress| wsl.export_with_progress(&original, &file, progress);
                app.change_stopped_showing(ctx, distro, &busy, done, copy);
            };
            if is_running {
                let text = "It will be stopped while it is exported. Programs running in it will be closed.";
                app.ask(&title, text, "Stop and Export", export);
            } else {
                export(app, &ctx_later);
            }
        });
    }
}

/// A dialog with some fields. Returns true for the main button and false when it is closed.
pub fn form(ctx: &egui::Context, title: &str, button: &str, error: &str, add: impl FnOnce(&mut Ui)) -> Option<bool> {
    let modal = widgets::dialog(ctx, egui::Id::unique("form")).show(ctx, |ui| {
        ui.set_width(480.0);
        ui.label(egui::RichText::new(title).font(theme::semibold(18.0)));
        // The buttons stay in view in a low window.
        let height = (ctx.content_rect().height() - 200.0).max(120.0);
        ScrollArea::vertical().auto_shrink([false, true]).max_height(height).min_scrolled_height(height).show(ui, add);
        if !error.is_empty() {
            ui.colored_label(theme::palette(ui).critical, error);
        }
        ui.add_space(8.0);
        widgets::right_aligned(ui, |ui| {
            let cancel = ui.button("Cancel").clicked();
            let accept = widgets::primary_button(ui, "", button, "", true).clicked();
            accept.then_some(true).or(cancel.then_some(false))
        })
        .inner
    });
    let closed = modal.should_close();
    modal.inner.or(closed.then_some(false))
}

/// A text box with its name above it.
pub fn field(ui: &mut Ui, label: &str, text: &mut String) -> egui::Response {
    let label = ui.label(label);
    ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY)).labelled_by(label.id)
}

/// A text box for a path. Returns true when "Browse..." is clicked.
pub fn browse_field(ui: &mut Ui, label: &str, text: &mut String) -> bool {
    let label = ui.label(label);
    widgets::right_aligned(ui, |ui| {
        let clicked = ui.button("Browse...").clicked();
        ui.add(TextEdit::singleline(text).desired_width(f32::INFINITY)).labelled_by(label.id);
        clicked
    })
    .inner
}
