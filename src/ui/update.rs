//! A newer DevPilot: the banner, and the dialog that downloads and installs it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use eframe::egui::{self, Align, Button, Layout, ProgressBar, RichText, ScrollArea, Ui};

use super::{App, Dialog, Message, theme, widgets};
use crate::core::format;
use crate::platform::{self, InstallKind};
use crate::process::CANCELLED;
use crate::updates::{self, Release};

pub struct UpdateDialog {
    release: Release,
    kind: InstallKind,
    download: Option<Download>,
    error: String,
}

#[derive(Clone, Default)]
struct Download {
    received: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

impl App {
    pub(super) fn show_banner(&mut self, release: Release) {
        self.update = Some(release);
        self.banner = true;
    }

    pub(super) fn update_banner(&mut self, ui: &mut Ui) {
        let Some(release) = self.update.as_ref().filter(|_| self.banner) else {
            return;
        };
        let text = format!("DevPilot {} is available. You have {}.", release.version, updates::current());
        let (mut open, mut dismiss) = (false, false);
        widgets::card(ui, |ui| {
            widgets::right_aligned(ui, |ui| {
                dismiss = ui.button("Later").clicked();
                open = widgets::primary_button(ui, "", "What's New...", "", true).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.label(text));
            });
        });
        if open {
            self.open_update();
        }
        if dismiss {
            self.banner = false;
        }
    }

    pub(super) fn open_update(&mut self) {
        if let Some(release) = self.update.clone() {
            let kind = platform::install_kind();
            self.dialog =
                Some(Dialog::Update(Box::new(UpdateDialog { release, kind, download: None, error: String::new() })));
        }
    }

    /// Looks for a newer version because the user asked.
    pub(super) fn check_for_updates(&mut self, ctx: &egui::Context) {
        if updates::REPOSITORY.is_none() {
            let text = "This build of DevPilot does not know where its releases are published. Builds made by the release \
                        workflow do.";
            return self.inform("Updates are off", text);
        }

        let pre_releases = self.settings.pre_releases;
        self.operate(
            ctx,
            "Checking for updates...",
            move |_| {
                updates::check(pre_releases)
                    .map_err(|error| format!("GitHub could not be asked for updates.\n\n{error}"))
            },
            |app, _, found| {
                app.remember_check(found.as_ref());
                match found {
                    // Shown even when this version was skipped before.
                    Some(release) => {
                        app.show_banner(release);
                        // A form that was opened meanwhile stays; the banner says the same.
                        if app.dialog.is_none() {
                            app.open_update();
                        }
                    }
                    None => {
                        app.update = None;
                        let text = format!("DevPilot {} is the latest version.", updates::current());
                        app.inform("You're up to date", &text);
                    }
                }
            },
        );
    }
}

impl UpdateDialog {
    pub fn show(mut self: Box<Self>, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let setup = self.release.setup(updates::ARCHITECTURE).filter(|_| self.kind != InstallKind::Portable).cloned();
        let mut close = false;
        let modal = widgets::dialog(ctx, egui::Id::unique("update")).show(ctx, |ui| {
            ui.set_width(560.0);
            let version = self.release.version.to_string();
            ui.label(RichText::new(format!("DevPilot {version} is available")).font(theme::semibold(18.0)));
            let kind = if self.release.pre_release { "Pre-release · " } else { "" };
            let published = self.release.published.as_ref().map_or(String::new(), |day| format!(" · released {day}"));
            ui.weak(format!("{kind}You have version {}{published}", updates::current()));

            let notes = updates::clean_notes(&self.release.notes);
            widgets::card(ui, |ui| {
                ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
                    ui.label(if notes.is_empty() { "No release notes were published for this version." } else { &notes });
                });
            });
            if setup.is_none() {
                ui.label(
                    "This copy of DevPilot was not installed with the setup, so it cannot update itself. Download the new \
                     version from GitHub instead.",
                );
            }
            if let (Some(download), Some(setup)) = (&self.download, &setup) {
                let received = download.received.load(Ordering::Relaxed);
                let text = format!("{} of {}", format::size(Some(received)), format::size(Some(setup.size)));
                ui.add(ProgressBar::new(received as f32 / setup.size.max(1) as f32).text(text));
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            if !self.error.is_empty() {
                ui.colored_label(theme::palette(ui).critical, &self.error);
            }

            ui.add_space(8.0);
            widgets::right_aligned(ui, |ui| match &self.download {
                Some(download) => {
                    if ui.button("Cancel").clicked() {
                        download.cancel.store(true, Ordering::Relaxed);
                    }
                }
                None => {
                    close = ui.button("Later").clicked();
                    if ui.button("Skip This Version").clicked() {
                        app.settings.skipped_version = Some(version);
                        app.banner = false;
                        app.save_settings();
                        close = true;
                    }
                    if ui.add(Button::new("View on GitHub")).clicked() {
                        self.error = platform::open(&self.release.page).err().unwrap_or_default();
                    }
                    let text = if setup.is_some() { "Update Now" } else { "Download" };
                    if widgets::primary_button(ui, "", text, "", !app.is_working()).clicked() {
                        if setup.is_some() {
                            self.start(app, ctx);
                        } else {
                            self.error = platform::open(&self.release.page).err().unwrap_or_default();
                            close = self.error.is_empty();
                        }
                    }
                }
            });
        });
        if modal.should_close() {
            match &self.download {
                Some(download) => download.cancel.store(true, Ordering::Relaxed),
                None => close = true,
            }
        }
        (!close).then_some(Dialog::Update(self))
    }

    fn start(&mut self, app: &App, ctx: &egui::Context) {
        let download = Download::default();
        self.download = Some(download.clone());
        self.error.clear();
        let (release, kind) = (self.release.clone(), self.kind);
        app.work(ctx, move |_| {
            let received = &download.received;
            let result =
                updates::download(&release, |bytes| received.store(bytes, Ordering::Relaxed), &download.cancel)
                    // It can also be cancelled while the finished download is checked.
                    .and_then(|setup| match download.cancel.load(Ordering::Relaxed) {
                        true => Err(CANCELLED.into()),
                        false => updates::install(&setup, kind),
                    });
            Message::Then(Box::new(move |app, _| match result {
                // The setup replaces the files and starts DevPilot again.
                Ok(()) => app.exit(),
                Err(error) => {
                    if let Some(Dialog::Update(dialog)) = &mut app.dialog {
                        dialog.download = None;
                        dialog.error =
                            if error == CANCELLED { String::new() } else { format!("The update failed: {error}") };
                    }
                }
            }))
        });
    }
}
