//! Turns WSL off after Windows started, when something else turned it on. The user sees it coming
//! and can keep it on, as this ends every program in it.

use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use super::{App, Message, icons, theme, widgets};
use crate::wsl::Wsl;

/// How long after signing in: other programs start WSL a while later.
pub(super) const WAIT: Duration = Duration::from_secs(120);
/// How long the user can keep it on.
pub(super) const COUNTDOWN: Duration = Duration::from_secs(60);

pub(super) struct TurnOff {
    distros: Vec<String>,
    at: Instant,
}

/// Docker Desktop turns its own off by itself, and does not expect others to do it.
pub(super) fn is_managed(name: &str) -> bool {
    !name.starts_with("docker-desktop")
}

impl App {
    /// Waits, and then warns when a distribution runs that the user does not keep running.
    pub fn turn_wsl_off_after(&self, ctx: &egui::Context, wait: Duration, countdown: Duration) {
        self.work(ctx, move |wsl| {
            thread::sleep(wait);
            let running = wsl.list().unwrap_or_default().into_iter().filter(|d| d.running && is_managed(&d.name));
            let distros: Vec<String> = running.map(|d| d.name).collect();
            Message::Then(Box::new(move |app, ctx| app.warn_before_turning_off(ctx, distros, countdown)))
        });
    }

    fn warn_before_turning_off(&mut self, ctx: &egui::Context, mut distros: Vec<String>, countdown: Duration) {
        // As the settings are now: the user may have changed them while this waited.
        distros.retain(|name| self.settings.turn_wsl_off && !self.settings.keep_running.contains(name));
        // Whoever used DevPilot for a distribution meanwhile wants WSL on.
        if distros.is_empty() || self.wsl_used || self.is_working() {
            return;
        }
        self.turn_off = Some(TurnOff { distros, at: Instant::now() + countdown });
        self.update_tray();
        self.warn(ctx, "WSL will be turned off", "Click here to keep it on, or to see what is running.");
        self.work(ctx, move |_| {
            thread::sleep(countdown);
            Message::Then(Box::new(|app, ctx| app.turn_wsl_off(ctx)))
        });
    }

    pub(super) fn keep_wsl_on(&mut self) {
        self.turn_off = None;
        self.update_tray();
    }

    /// Does nothing when the user kept it on.
    fn turn_wsl_off(&mut self, ctx: &egui::Context) {
        let Some(TurnOff { distros, .. }) = self.turn_off.take() else {
            return;
        };
        self.update_tray();
        if self.is_working() {
            return;
        }
        let task = move |wsl: &Wsl| {
            for distro in wsl.list()?.iter().filter(|d| d.running && distros.contains(&d.name)) {
                wsl.stop(&distro.name)?;
            }
            // Without this, WSL itself stays on for another minute, or for good when it is told so.
            let is_unused = !wsl.list()?.iter().any(|d| d.running);
            if is_unused {
                wsl.shutdown()?;
            }
            Ok((distros, is_unused))
        };
        self.operate(ctx, "Turning WSL off...", task, |app, _, (distros, is_unused)| {
            app.status = match is_unused {
                true => "WSL was turned off.".into(),
                false => format!("Stopped: {}. Another distribution still runs.", distros.join(", ")),
            };
        });
    }

    pub(super) fn show_turn_off(&mut self, ctx: &egui::Context) {
        let Some(turn_off) = &self.turn_off else {
            return;
        };
        let left = turn_off.at.saturating_duration_since(Instant::now()).as_secs();
        let modal = widgets::dialog(ctx, egui::Id::unique("turn off")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new(format!("WSL will be turned off in {left} s")).font(theme::semibold(18.0)));
            ui.label(format!("Running since Windows started: {}", turn_off.distros.join(", ")));
            ui.label("All programs in there will be closed. Keep WSL on if you are using it.");
            ui.add_space(8.0);
            widgets::right_aligned(ui, |ui| {
                let keep = widgets::primary_button(ui, icons::POWER, "Keep WSL On", "", true).clicked();
                (keep, ui.button("Turn Off Now").clicked())
            })
            .inner
        });
        let (keep, now) = modal.inner;
        if now {
            self.turn_wsl_off(ctx);
        } else if keep || modal.should_close() {
            self.keep_wsl_on();
        }
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}
