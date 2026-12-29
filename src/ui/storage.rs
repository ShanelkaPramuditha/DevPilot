//! The Storage page: what the disk files of the distributions take from Windows, and shrinking them.

use eframe::egui::{self, ScrollArea, Ui};

use super::actions::Action;
use super::explore::Explorer;
use super::widgets::{self, Badge, Item};
use super::{App, Message, icons, theme};
use crate::core::format;
use crate::core::progress::Progress;
use crate::platform;
use crate::wsl::Wsl;
use crate::wsl::storage::{Disk, Disks, ShrinkError};

#[derive(Default)]
pub struct StoragePage {
    disks: Option<Result<Disks, String>>,
    /// Counts the measurements, so that an old one that took longer does not replace a new one.
    measurement: u64,
    /// Whether the explorer is open instead of the clean up part.
    exploring: bool,
    pub(super) explorer: Explorer,
}

impl App {
    pub(super) fn load_disks(&mut self, ctx: &egui::Context) {
        self.storage.measurement += 1;
        let measurement = self.storage.measurement;
        self.work(ctx, move |wsl| {
            let disks = wsl.disks();
            Message::Then(Box::new(move |app, _| {
                if app.storage.measurement == measurement {
                    app.storage.disks = Some(disks);
                }
            }))
        });
    }

    pub(super) fn storage_page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (exploring, title) in [(false, "Overview"), (true, "Explore")] {
                if ui.selectable_label(self.storage.exploring == exploring, title).clicked() {
                    self.storage.exploring = exploring;
                    if exploring {
                        self.load_drives(ui.ctx());
                    }
                }
            }
        });
        ui.add_space(6.0);
        if self.storage.exploring {
            return self.explore_page(ui);
        }

        let idle = self.busy.is_none();
        let mut chosen = None;
        let mut open_folder = None;
        let mut open_cleanup = false;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let item = Item {
                label: "Windows, temporary files, developer caches and the Recycle Bin",
                selected: false,
                badge: Badge::Icon(icons::WINDOW),
                title: "Windows",
                chips: &[],
                detail: "Temporary files, developer caches and the Recycle Bin",
            };
            widgets::item(ui, &item, |ui| {
                if widgets::icon_button(ui, icons::BROOM, "Clean Up...", "Clean up Windows", idle).clicked() {
                    chosen = Some(Action::CleanUpWindows);
                }
                let system = widgets::icon_button(ui, icons::OPEN, "System Files", "", true);
                open_cleanup = system
                    .on_hover_text("Opens the storage page of Windows, which can also remove old updates.")
                    .clicked();
            });
            ui.add_space(4.0);
            let disks = match &self.storage.disks {
                Some(Ok(disks)) => disks,
                Some(Err(error)) => {
                    return widgets::placeholder(ui, icons::WARNING, "The disks could not be read", error);
                }
                None => return widgets::placeholder(ui, "", "Measuring the disks...", ""),
            };
            if disks.rows.is_empty() && disks.docker.is_none() {
                return;
            }

            widgets::card(ui, |ui| {
                ui.label(
                    "The disk file of a distribution grows when it needs more space, but does not get smaller when you \
                     delete files in it. Shrink it to give that space back to Windows.",
                );
                ui.weak(summary(disks));
                if !disks.can_shrink && disks.rows.iter().any(Disk::can_shrink) {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let color = theme::palette(ui).warning;
                        ui.label(egui::RichText::new(icons::WARNING).font(theme::icon(18.0)).color(color));
                        ui.label("Your version of WSL cannot shrink disk files yet.");
                        if widgets::icon_button(ui, icons::UPDATE, "Update WSL", "", idle).clicked() {
                            chosen = Some(Action::UpdateWsl);
                        }
                    });
                }
            });
            ui.add_space(4.0);

            for disk in &disks.rows {
                let name = &disk.distro.name;
                let colors = theme::palette(ui);
                let much = format!("About {} to get back", format::size(disk.reclaimable()));
                let mut chips = Vec::new();
                if disk.has_much_to_reclaim() {
                    chips.push((much.as_str(), colors.warning));
                }
                if disk.distro.sparse {
                    chips.push(("Sparse", colors.muted));
                }
                let detail = describe(disk);
                let item = Item {
                    label: &format!("{name}, {}. {detail}", format::size(disk.distro.disk_bytes)),
                    selected: false,
                    badge: Badge::Letter(name, widgets::distro_color(name)),
                    title: name,
                    chips: &chips,
                    detail: &detail,
                };
                widgets::item(ui, &item, |ui| {
                    if disk.can_shrink() {
                        let (label, enabled) = (format!("Shrink {name}"), idle && disks.can_shrink);
                        let shrink = if disk.has_much_to_reclaim() {
                            widgets::primary_button(ui, icons::CONVERT, "Shrink", &label, enabled)
                        } else {
                            widgets::icon_button(ui, icons::CONVERT, "Shrink", &label, enabled)
                        };
                        if shrink.clicked() {
                            chosen = Some(Action::Shrink(name.clone()));
                        }
                    }
                    let label = format!("Clean up {name}");
                    if widgets::icon_button(ui, icons::BROOM, "Clean Up...", &label, idle).clicked() {
                        chosen = Some(Action::CleanUp(name.clone()));
                    }
                });
            }

            if let Some((file, size)) = &disks.docker {
                let detail = format!("{} · Docker's images, containers and volumes", format::size(Some(*size)));
                let item = Item {
                    label: &format!("Docker Desktop, {detail}"),
                    selected: false,
                    badge: Badge::Icon(icons::CUBE),
                    title: "Docker Desktop",
                    chips: &[],
                    detail: &detail,
                };
                widgets::item(ui, &item, |ui| {
                    if widgets::icon_button(ui, icons::FOLDER, "", "Open the folder of Docker Desktop", true).clicked()
                    {
                        open_folder = file.parent().map(|folder| folder.to_string_lossy().into_owned());
                    }
                });
            }
        });

        let ctx = ui.ctx().clone();
        if let Some(action) = chosen {
            self.request(&ctx, action);
        }
        if open_cleanup && let Err(error) = platform::open("ms-settings:storagesense") {
            self.error = Some(error);
        }
        if let Some(folder) = open_folder {
            self.opened(&ctx, "Opening the folder", platform::open_folder(&folder));
        }
    }

    /// `before` is what was done before it, for the message at the end.
    pub(super) fn shrink(&mut self, ctx: &egui::Context, name: String, shut_down: bool, before: String) {
        let keep = self.settings.keep_running.clone();
        let distro = name.clone();
        let task = move |wsl: &Wsl, progress: &Progress| match wsl.shrink(&distro, shut_down, &keep, progress) {
            Err(ShrinkError::Failed(error)) => Err(error),
            result => Ok(result),
        };
        let busy = format!("Shrinking the disk of {name}... this can take several minutes.");
        self.operate_showing(ctx, &busy, task, move |app, _, result| match result {
            Ok(0) => app.status = format!("{before}The disk file of {name} is already as small as it can be."),
            Ok(freed) => {
                app.status = format!("{before}Windows got {} back from {name}.", format::size(Some(freed)));
            }
            Err(ShrinkError::InUse) => {
                let text = format!(
                    "Something still uses the disk of {name}. WSL can be shut down first, which stops ALL \
                     distributions and their running programs."
                );
                app.ask("Shut down WSL and try again?", &text, "Shut Down and Shrink", move |app, ctx| {
                    app.shrink(ctx, name, true, before);
                });
            }
            Err(_) => {
                let text = "Your version of WSL cannot shrink disk files yet. Update it, and then try again.";
                app.ask("Update WSL?", text, "Update WSL", |app, ctx| app.request(ctx, Action::UpdateWsl));
            }
        });
    }
}

fn describe(disk: &Disk) -> String {
    if disk.distro.version != 2 {
        return "WSL 1 keeps its files directly in Windows, so there is no disk file to shrink.".into();
    }
    let size = format::size(disk.distro.disk_bytes);
    let place = disk.drive.as_ref().map(|(drive, _)| format!(" on {drive}")).unwrap_or_default();
    let more = match (disk.distro.sparse, disk.used) {
        (true, _) => "gives freed space back to Windows by itself".into(),
        (false, Some(used)) => format!("{} used by its files", format::size(Some(used))),
        (false, None) if disk.distro.running => "how full it is could not be read".into(),
        (false, None) => "start it to see how much can come back".into(),
    };
    format!("{size}{place} · {more}")
}

/// What all disk files take together, and the free space of the drives they are on.
fn summary(disks: &Disks) -> String {
    let docker = disks.docker.as_ref().map_or(0, |(_, size)| *size);
    let total: u64 = disks.rows.iter().filter_map(|row| row.distro.disk_bytes).sum::<u64>() + docker;
    let mut drives: Vec<_> = disks.rows.iter().filter_map(|row| row.drive.as_ref()).collect();
    drives.sort();
    drives.dedup_by_key(|(drive, _)| drive);
    let free = drives.iter().map(|(drive, free)| format!(" {drive} has {} free.", format::size(Some(*free))));
    format!("Together they take {}.{}", format::size(Some(total)), free.collect::<String>())
}
