//! What DevPilot does besides showing its pages: the icon in the notification area, hiding and
//! closing the window, notifications, and work that repeats while it runs.

use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, UserAttentionType, ViewportCommand};

use super::{App, Installed, Message, turn_off};
use crate::core::version::Version;
use crate::platform::{self, Tray, TrayEvent};
use crate::preferences::StartupWindow;
use crate::wsl::version;
use crate::{remote, updates};

/// Update checks run at most this often, unless the user asks.
const UPDATE_INTERVAL: Duration = Duration::from_secs(12 * 3600);
const HOUR: Duration = Duration::from_secs(3600);
const SESSION_INTERVAL: Duration = Duration::from_secs(30);

impl App {
    /// Starts what runs besides the window: the notification area icon, the distributions that are
    /// kept running and the update checks. `window` is how to appear, and
    /// `by_windows` whether the user just signed in.
    pub fn start(&mut self, ctx: &egui::Context, window: StartupWindow, by_windows: bool) {
        self.unseen = window != StartupWindow::Open;
        let (sender, repaint) = (self.sender.clone(), ctx.clone());
        self.tray = Tray::start(self.wsl.clone(), move |event| {
            let _ = sender.send(Message::Tray(event));
            repaint.request_repaint();
        });
        match window {
            StartupWindow::Hidden if self.tray.is_some() => self.hide(ctx),
            StartupWindow::Open => {}
            _ => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
        }
        self.update_tray();
        self.update_keep_awake(ctx);

        let kept = self.settings.keep_running.clone();
        self.work(ctx, move |wsl| {
            let installed = wsl.list().unwrap_or_default();
            for distro in installed.iter().filter(|d| kept.contains(&d.name)) {
                // Also those that run now, which WSL stops once they are idle. An error is not fatal:
                // it can still be started from the Installed page.
                let _ = wsl.start(&distro.name);
            }
            Message::Changed
        });
        if by_windows && self.settings.turn_wsl_off {
            self.turn_wsl_off_after(ctx, turn_off::WAIT, turn_off::COUNTDOWN);
        }

        let (sender, repaint) = (self.sender.clone(), ctx.clone());
        thread::spawn(move || {
            updates::clean_up();
            // This also notices the end of a long sleep, within the hour.
            while sender.send(Message::Then(Box::new(App::check_versions))).is_ok() {
                repaint.request_repaint();
                thread::sleep(HOUR);
            }
        });
    }

    pub(super) fn tray_event(&mut self, ctx: &egui::Context, event: TrayEvent) {
        match event {
            TrayEvent::Open => self.open_window(ctx),
            TrayEvent::Exit if self.is_working() => self.ask_to_exit(ctx),
            TrayEvent::Exit => self.exit(),
            TrayEvent::Changed => {
                self.wsl_used = true;
                self.keep_wsl_on();
                self.list(ctx);
            }
        }
    }

    /// Reacts to the window being minimized or closed, and remembers its size.
    pub(super) fn follow_window(&mut self, ctx: &egui::Context) {
        let window = ctx.input(|input| input.viewport().clone());
        // Only at the moment it is minimized: a window that is being opened again still says that it is.
        let minimized = window.minimized == Some(true);
        let just_minimized = minimized && !self.minimized;
        self.minimized = minimized;
        if self.tray.is_some() && self.settings.minimize_to_tray && just_minimized && !self.hidden {
            self.hide(ctx);
        }
        if window.close_requested() {
            if self.tray.is_some() && self.settings.close_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide(ctx);
                // Once, not at every close.
                if let Some(tray) = self.tray.as_ref().filter(|_| !self.settings.tray_hint_shown) {
                    let text = "Open it from the notification area. Right-click the icon to exit.";
                    tray.notify("DevPilot is still running", text);
                    self.settings.tray_hint_shown = true;
                    self.save_settings();
                }
                return;
            }
            if self.is_working() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                return self.ask_to_exit(ctx);
            }
            self.before_exit();
        }

        if self.hidden || minimized {
            return;
        }
        // The keyboard tells that it was opened; it starts without it.
        if self.unseen && window.focused == Some(true) {
            self.unseen = false;
            self.open_page(ctx, self.page);
        }
        if let Some(maximized) = window.maximized {
            self.settings.maximized = maximized;
        }
        if let Some(area) = window.inner_rect.filter(|_| !self.settings.maximized) {
            self.settings.window = Some([area.width(), area.height()]);
        }
    }

    fn hide(&mut self, ctx: &egui::Context) {
        self.hidden = true;
        self.update_tray();
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
    }

    fn open_window(&mut self, ctx: &egui::Context) {
        self.hidden = false;
        self.update_tray();
        for command in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] {
            ctx.send_viewport_cmd(command);
        }
        self.refresh_after_change(ctx);
        ctx.request_repaint();
    }

    /// The icon is there while an option uses it, or while it is the only way back to the window.
    pub(super) fn update_tray(&self) {
        if let Some(tray) = &self.tray {
            tray.show(self.has_tray_icon());
        }
    }

    fn has_tray_icon(&self) -> bool {
        self.tray.is_some()
            && (self.settings.close_to_tray || self.settings.minimize_to_tray || self.hidden || self.turn_off.is_some())
    }

    fn before_exit(&mut self) {
        // The window closes either way, so there is nowhere to show an error.
        let _ = self.settings.save(self.settings_path.as_deref());
        if let Some(tray) = &self.tray {
            tray.remove();
        }
    }

    /// Exiting now would cut off what is running.
    fn ask_to_exit(&mut self, ctx: &egui::Context) {
        self.open_window(ctx);
        let text = "DevPilot is still working. If you exit now, that work is not finished and can leave files behind.";
        self.ask("Exit DevPilot?", text, "Exit Anyway", |app, _| app.exit());
    }

    pub(super) fn exit(&mut self) {
        self.before_exit();
        std::process::exit(0);
    }

    /// Tells the user that something finished while they were in another app: a notification when
    /// the icon is there, and otherwise a flashing taskbar button.
    pub(super) fn notify(&self, ctx: &egui::Context, title: &str, text: &str) {
        if self.settings.notify {
            self.warn(ctx, title, text);
        }
    }

    /// The same for what the user has to know also without that option.
    pub(super) fn warn(&self, ctx: &egui::Context, title: &str, text: &str) {
        let focused = !self.hidden && ctx.input(|input| input.viewport().focused) != Some(false);
        if focused {
            return;
        }
        match self.tray.as_ref().filter(|_| self.has_tray_icon()) {
            Some(tray) => tray.notify(title, text),
            None => ctx.send_viewport_cmd(ViewportCommand::RequestUserAttention(UserAttentionType::Informational)),
        }
    }

    /// Starts or stops watching for remote sessions, as the option says.
    pub(super) fn update_keep_awake(&mut self, ctx: &egui::Context) {
        let on = self.settings.keep_awake;
        self.remote.sessions = None;
        if let Some(switch) = &self.keep_awake {
            let _ = switch.send(on);
        } else if on {
            let (switch, switched) = channel();
            self.keep_awake = Some(switch);
            let (wsl, sender, ctx) = (self.wsl.clone(), self.sender.clone(), ctx.clone());
            // Windows ties the request to the thread that makes it.
            thread::spawn(move || {
                let mut on = true;
                loop {
                    // Without an answer from WSL the PC may sleep, rather than staying awake for nothing.
                    let sessions = if on { remote::sessions(&wsl).unwrap_or_default() } else { Vec::new() };
                    platform::keep_awake(!sessions.is_empty());
                    let _ = sender.send(Message::Then(Box::new(|app, _| app.remote.sessions = Some(sessions))));
                    ctx.request_repaint();
                    let next = if on { SESSION_INTERVAL } else { Duration::MAX };
                    match switched.recv_timeout(next) {
                        Ok(now_on) => on = now_on,
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
            });
        }
    }

    /// Runs hourly.
    fn check_versions(&mut self, ctx: &egui::Context) {
        if !matches!(self.installed, Installed::NoWsl) {
            self.check_wsl_version(ctx);
        }
        self.check_updates_when_due(ctx);
    }

    pub(super) fn check_wsl_version(&self, ctx: &egui::Context) {
        self.work(ctx, |wsl| {
            let installed = wsl.version_details().ok().and_then(|details| version::installed(&details));
            let newer = installed.and_then(|installed| version::latest().filter(|latest| *latest > installed));
            Message::Then(Box::new(move |app, _| {
                app.wsl_version = installed.map(version::text);
                app.wsl_update = newer.map(version::text);
            }))
        });
    }

    fn check_updates_when_due(&mut self, ctx: &egui::Context) {
        if updates::REPOSITORY.is_none() || !self.settings.check_updates {
            return;
        }
        let last = UNIX_EPOCH + Duration::from_secs(self.settings.last_update_check);
        // An error means that the clock was set back since.
        let due = SystemTime::now().duration_since(last).map_or(true, |age| age >= UPDATE_INTERVAL);
        // Found before this start: looked up again to show it.
        let known = self.update.is_none() && self.settings.available_version != self.settings.skipped_version && {
            let available = self.settings.available_version.as_deref().and_then(Version::parse);
            available.is_some_and(|available| available > updates::current())
        };
        if !due && !known {
            return;
        }

        let pre_releases = self.settings.pre_releases;
        self.work(ctx, move |_| {
            let found = updates::check(pre_releases);
            Message::Then(Box::new(move |app, ctx| {
                // Without an answer it is tried again in an hour. The user did not ask, so there is
                // nothing to report.
                let Ok(found) = found else {
                    return;
                };
                app.remember_check(found.as_ref());
                let Some(release) = found else {
                    return;
                };
                let version = release.version.to_string();
                let is_new = app.update.as_ref().is_none_or(|known| known.version != release.version);
                if is_new && app.settings.skipped_version.as_ref() != Some(&version) {
                    app.show_banner(release);
                    let text = format!("DevPilot {version} is available. Open DevPilot to update.");
                    app.notify(ctx, "Update available", &text);
                }
            }))
        });
    }

    pub(super) fn remember_check(&mut self, found: Option<&updates::Release>) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        self.settings.last_update_check = now.as_secs();
        self.settings.available_version = found.map(|release| release.version.to_string());
        self.save_settings();
    }
}
