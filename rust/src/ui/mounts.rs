//! The Folder Mounts dialog: Windows folders inside a distribution.

use std::path::Path;

use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Ui};

use super::copies::{browse_field, field};
use super::{App, Dialog, theme, widgets};
use crate::platform::{self, Pick};
use crate::wsl::Wsl;
use crate::wsl::mounts::{Mount, User, check_linux_path, suggest_linux_path};

const COLUMNS: [(&str, f32); 5] =
    [("Windows folder", 3.0), ("Linux folder", 2.6), ("Now", 1.2), ("At startup", 1.0), ("Access", 1.1)];

pub struct MountsDialog {
    distro: String,
    /// Nothing until they are read.
    found: Option<(User, Vec<Mount>)>,
    selected: Option<String>,
    adding: Option<AddForm>,
}

struct AddForm {
    windows_path: String,
    linux_path: String,
    /// What was filled in for the user, so it can follow the Windows folder until they change it.
    suggested: String,
    persistent: bool,
    read_only: bool,
    error: String,
}

impl MountsDialog {
    pub fn open(app: &mut App, ctx: &egui::Context, distro: String) {
        let busy = format!("Reading the mounts of {distro}...");
        app.dialog = Some(Dialog::Mounts(Self { distro: distro.clone(), found: None, selected: None, adding: None }));
        Self::run(app, ctx, distro, &busy, |_, _| Ok(()));
    }

    /// Runs a command and reads the mounts again.
    fn run(
        app: &mut App,
        ctx: &egui::Context,
        distro: String,
        busy: &str,
        task: impl FnOnce(&Wsl, &str) -> Result<(), String> + Send + 'static,
    ) {
        let read = move |wsl: &Wsl| {
            task(wsl, &distro)?;
            Ok((wsl.default_user(&distro)?, wsl.mounts(&distro)?))
        };
        app.operate(ctx, busy, read, |app, _, found| {
            if let Some(Dialog::Mounts(dialog)) = &mut app.dialog {
                dialog.found = Some(found);
            }
        });
    }

    pub fn show(mut self, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let idle = app.busy.is_none();
        let modal = egui::Modal::new(egui::Id::unique("mounts")).show(ctx, |ui| {
            ui.set_width(720.0);
            ui.label(RichText::new(format!("Windows folders in {}", self.distro)).font(theme::semibold(18.0)));
            match &app.busy {
                Some(busy) => ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(busy)
                }),
                None => ui.horizontal(|ui| ui.weak("Double-click a mount to open the Windows folder.")),
            };
            ui.add_enabled_ui(idle, |ui| {
                self.list(ui, app, ctx);
                if self.adding.is_some() {
                    self.add_form(ui, app, ctx);
                } else {
                    self.buttons(ui, app, ctx);
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.button("Close").clicked()).inner
        });
        if modal.inner || modal.should_close() { None } else { Some(Dialog::Mounts(self)) }
    }

    fn list(&mut self, ui: &mut Ui, app: &mut App, ctx: &egui::Context) {
        let Some((_, mounts)) = &self.found else {
            let text = if app.busy.is_some() { "Reading..." } else { "The mounts could not be read. Click Refresh." };
            ui.weak(text);
            return;
        };
        widgets::card(ui, |ui| {
            widgets::table_header(ui, &COLUMNS);
            if mounts.is_empty() {
                ui.weak("No Windows folders are mounted. Click \"Add...\" to mount one.");
            }
            ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for mount in mounts {
                    let selected = self.selected.as_ref() == Some(&mount.linux_path);
                    let label = format!("{} at {}", mount.windows_path, mount.linux_path);
                    let row = widgets::table_row(ui, &label, &COLUMNS, selected, |ui, column| {
                        let text = match column {
                            0 => &mount.windows_path,
                            1 => &mount.linux_path,
                            2 if mount.mounted => "Mounted",
                            2 => "Not mounted",
                            3 if mount.persistent => "Yes",
                            3 => "No",
                            _ if mount.read_only => "Read-only",
                            _ => "Read/write",
                        };
                        widgets::text(ui, text);
                    });
                    if row.clicked() {
                        self.selected = Some(mount.linux_path.clone());
                    }
                    if row.double_clicked() {
                        app.opened(ctx, "Opening the folder", platform::open_folder(&mount.windows_path));
                    }
                }
            });
        });
    }

    fn buttons(&mut self, ui: &mut Ui, app: &mut App, ctx: &egui::Context) {
        let mounts = self.found.as_ref().map_or(&[][..], |(_, mounts)| mounts);
        let mount = mounts.iter().find(|m| Some(&m.linux_path) == self.selected.as_ref()).cloned();
        let has = |test: fn(&Mount) -> bool| mount.as_ref().is_some_and(test);
        let mut clicked = "";
        ui.horizontal_wrapped(|ui| {
            for (label, enabled) in [
                ("Add...", self.found.is_some()),
                ("Open Terminal", has(|m| m.mounted)),
                ("Open in VS Code", has(|m| m.mounted) && platform::vs_code().is_some()),
                ("Mount", has(|m| !m.mounted && m.persistent)),
                ("Unmount", has(|m| m.mounted)),
                ("Remove...", mount.is_some()),
                ("Refresh", true),
            ] {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    clicked = label;
                }
            }
        });

        let distro = self.distro.clone();
        match (clicked, mount) {
            ("Add...", _) => {
                self.adding = Some(AddForm {
                    windows_path: String::new(),
                    linux_path: String::new(),
                    suggested: String::new(),
                    persistent: true,
                    read_only: false,
                    error: String::new(),
                });
            }
            ("Refresh", _) => Self::run(app, ctx, distro, "Reading the mounts...", |_, _| Ok(())),
            ("Open Terminal", Some(mount)) => {
                app.opened(ctx, "Open Terminal", platform::open_terminal(&distro, &mount.linux_path));
            }
            ("Open in VS Code", Some(mount)) => {
                if let Err(error) = platform::open_vs_code(&distro, &mount.linux_path) {
                    app.error = Some(format!("VS Code could not be opened: {error}"));
                }
            }
            ("Mount", Some(mount)) => {
                let busy = format!("Mounting {}...", mount.linux_path);
                Self::run(app, ctx, distro, &busy, move |wsl, distro| wsl.mount(distro, &mount.linux_path));
            }
            ("Unmount", Some(mount)) => {
                let busy = format!("Unmounting {}...", mount.linux_path);
                Self::run(app, ctx, distro, &busy, move |wsl, distro| wsl.unmount(distro, &mount.linux_path));
            }
            ("Remove...", Some(mount)) => {
                let title = format!("Remove the mount at {}?", mount.linux_path);
                let fstab = if mount.persistent { " and removed from /etc/fstab" } else { "" };
                let text = format!("It will be unmounted{fstab}. The files in {} are not deleted.", mount.windows_path);
                app.ask(&title, &text, "Remove", move |app, ctx| {
                    let busy = format!("Removing {}...", mount.linux_path);
                    Self::run(app, ctx, distro, &busy, move |wsl, distro| wsl.remove_mount(distro, &mount.linux_path));
                });
            }
            _ => {}
        }
    }

    fn add_form(&mut self, ui: &mut Ui, app: &mut App, ctx: &egui::Context) {
        let (Some(form), Some((user, _))) = (&mut self.adding, &self.found) else {
            return;
        };

        if browse_field(ui, "Windows folder", &mut form.windows_path) {
            app.pick(ctx, Pick::Folder, "Choose the Windows folder to mount", |app, folder| {
                if let Some(Dialog::Mounts(MountsDialog { adding: Some(form), .. })) = &mut app.dialog {
                    form.windows_path = folder.to_string_lossy().into_owned();
                }
            });
        }
        if form.linux_path == form.suggested {
            form.suggested = suggest_linux_path(&form.windows_path);
            form.linux_path = form.suggested.clone();
        }
        field(ui, "Linux folder (new or empty)", &mut form.linux_path);
        ui.checkbox(&mut form.persistent, "Mount it each time the distribution starts");
        ui.checkbox(&mut form.read_only, "Read-only");
        if !form.error.is_empty() {
            ui.colored_label(theme::palette(ui).critical, &form.error);
        }

        let mut add = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            add = widgets::primary_button(ui, "Add Mount", true).clicked();
            cancel = ui.button("Cancel").clicked();
        });
        if cancel {
            self.adding = None;
        } else if add {
            let folder = Path::new(form.windows_path.trim());
            let checked = match std::path::absolute(folder) {
                Ok(folder) if folder.is_dir() => check_linux_path(&form.linux_path, user).map(|path| (folder, path)),
                _ => Err("Choose a Windows folder that exists.".into()),
            };
            match checked {
                Err(error) => form.error = error,
                Ok((folder, linux_path)) => {
                    let mount = Mount {
                        windows_path: folder.to_string_lossy().into_owned(),
                        linux_path: linux_path.clone(),
                        mounted: false,
                        persistent: form.persistent,
                        read_only: form.read_only,
                    };
                    let (user, distro) = (user.clone(), self.distro.clone());
                    let busy = format!("Mounting {}...", mount.windows_path);
                    self.selected = Some(linux_path);
                    self.adding = None;
                    Self::run(app, ctx, distro, &busy, move |wsl, distro| wsl.add_mount(distro, &mount, &user));
                }
            }
        }
    }
}
