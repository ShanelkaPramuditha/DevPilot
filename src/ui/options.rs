//! The Settings page: how DevPilot itself behaves. Every change is saved and applied at once.

use eframe::egui::{self, RichText, ScrollArea, ThemePreference, Ui};

use super::widgets::{choose, switch};
use super::{App, Page, icons, theme, turn_off, widgets};
use crate::platform::{self, InstallKind};
use crate::preferences::StartupWindow;
use crate::updates;

const SHORTCUTS: [(&str, &str); 8] = [
    ("Ctrl+K", "Find any page, action, distribution or SSH host"),
    ("Ctrl+1 to Ctrl+8", "Open a page, in the order of the sidebar"),
    ("Ctrl+,", "Open the settings"),
    ("Ctrl+F", "Search the available distributions"),
    ("F5", "Refresh"),
    ("Enter", "Open a terminal in the selected distribution"),
    ("Up and Down", "Select another distribution"),
    ("Escape", "Close a dialog"),
];

fn section(ui: &mut Ui, icon: &str, title: &str, add: impl FnOnce(&mut Ui)) {
    widgets::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon).font(theme::icon(20.0)).color(theme::palette(ui).accent_text));
            ui.label(RichText::new(title).font(theme::semibold(16.0)));
        });
        add(ui);
    });
}

impl App {
    pub(super) fn save_settings(&mut self) {
        if let Err(error) = self.settings.save(self.settings_path.as_deref()) {
            self.error = Some(format!("The settings could not be saved: {error}"));
        }
    }

    pub(super) fn settings_page(&mut self, ui: &mut Ui) {
        let mut changed = false;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            section(ui, icons::POWER, "Startup", |ui| changed |= self.startup_options(ui));
            section(ui, icons::SIDEBAR, "Look and behaviour", |ui| changed |= self.window_options(ui));
            section(ui, icons::GLOBE, "Remote access", |ui| self.keep_awake_option(ui));
            section(ui, icons::UPDATE, "Updates", |ui| changed |= self.update_options(ui));
            section(ui, icons::KEYBOARD, "Keyboard shortcuts", |ui| {
                egui::Grid::new("shortcuts").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
                    for (keys, text) in SHORTCUTS {
                        ui.strong(keys);
                        ui.label(text);
                        ui.end_row();
                    }
                });
            });
            section(ui, icons::GEAR, "Your settings", |ui| self.settings_file(ui));
        });
        if changed {
            self.save_settings();
        }
    }

    fn startup_options(&mut self, ui: &mut Ui) -> bool {
        let mut with_windows = *self.starts_with_windows.get_or_insert_with(platform::starts_with_windows);
        let hint = "Useful with remote access: distributions you keep running are started too.";
        if switch(ui, &mut with_windows, "Start DevPilot when I sign in to Windows", hint) {
            self.set_starts_with_windows(with_windows);
        }
        let windows = [
            (StartupWindow::Hidden, "Hidden in the notification area"),
            (StartupWindow::Minimized, "Minimized on the taskbar"),
            (StartupWindow::Open, "Open the window"),
        ];
        let mut changed = false;
        ui.add_enabled_ui(with_windows, |ui| {
            changed = choose(ui, "When it starts with Windows", &mut self.settings.startup_window, &windows);
            let text = "Choose which distributions run after I sign in";
            let hint = "The others are turned off when another program started them, two minutes after you sign in. \
                        You get a minute to keep them on.";
            changed |= switch(ui, &mut self.settings.turn_wsl_off, text, hint);
            if self.settings.turn_wsl_off {
                self.startup_distros(ui);
            }
        });

        let mut pages = vec![(None, "The page I used last")];
        let start_pages = Page::ALL.into_iter().filter(|page| *page != Page::Settings);
        pages.extend(start_pages.map(|page| (Some(page.title().to_string()), page.title())));
        changed | choose(ui, "Open on page", &mut self.settings.start_page, &pages)
    }

    /// Remote Access has the same option for one distribution.
    fn startup_distros(&mut self, ui: &mut Ui) {
        let names: Vec<String> =
            self.distros().iter().filter(|d| turn_off::is_managed(&d.name)).map(|d| d.name.clone()).collect();
        ui.indent("startup distributions", |ui| {
            for name in names {
                let mut on = self.settings.keep_running.contains(&name);
                let hint = if on { "On: started when you sign in, and kept running" } else { "Off after you sign in" };
                if switch(ui, &mut on, &name, hint) {
                    self.keep_running(ui.ctx(), name, on);
                }
            }
        });
    }

    fn set_starts_with_windows(&mut self, on: bool) {
        if let Err(error) = platform::set_starts_with_windows(on) {
            self.error = Some(format!("The startup setting could not be changed: {error}"));
        }
        // Read again when the page is drawn next.
        self.starts_with_windows = None;
    }

    fn window_options(&mut self, ui: &mut Ui) -> bool {
        let themes = [
            (ThemePreference::System, "Use the Windows setting"),
            (ThemePreference::Light, "Light"),
            (ThemePreference::Dark, "Dark"),
        ];
        let mut changed = false;
        if choose(ui, "Theme", &mut self.settings.theme, &themes) {
            ui.ctx().set_theme(self.settings.theme);
            changed = true;
        }
        changed |= switch(ui, &mut self.settings.narrow_sidebar, "Show the sidebar as icons only", "");

        let minimize = [(false, "Minimize to the taskbar"), (true, "Hide in the notification area")];
        let close = [(false, "Exit DevPilot"), (true, "Keep running in the notification area")];
        let mut tray = choose(ui, "When I minimize the window", &mut self.settings.minimize_to_tray, &minimize);
        tray |= choose(ui, "When I close the window", &mut self.settings.close_to_tray, &close);
        if tray {
            self.update_tray();
        }
        ui.weak(
            "Right-click the icon in the notification area to open a terminal, start or stop distributions, or exit.",
        );

        let text = "Tell me when long tasks finish while I'm in another app";
        changed |= switch(ui, &mut self.settings.notify, text, "");
        changed | tray
    }

    fn update_options(&mut self, ui: &mut Ui) -> bool {
        let current = updates::current();
        ui.horizontal_wrapped(|ui| {
            let installed = match *self.install_kind.get_or_insert_with(platform::install_kind) {
                InstallKind::CurrentUser => "installed for the current user",
                InstallKind::AllUsers => "installed for all users",
                InstallKind::Portable => "portable or development build",
            };
            ui.label(format!("DevPilot {current} ({}, {installed})", updates::ARCHITECTURE));
            if ui.add_enabled(self.busy.is_none(), egui::Button::new("Check Now")).clicked() {
                self.check_for_updates(ui.ctx());
            }
            if let Some(page) = updates::releases_page() {
                ui.hyperlink_to("Releases on GitHub", page);
            }
        });
        if let Some(release) = &self.update {
            let text = format!("Version {} is available. Click Check Now to install it.", release.version);
            ui.colored_label(theme::palette(ui).accent_text, text);
        }

        let hint = "At most every 12 hours. You choose whether to install.";
        let mut changed = switch(ui, &mut self.settings.check_updates, "Check for updates automatically", hint);
        let text = "Include pre-releases (beta versions and release candidates)";
        if current.is_pre_release() {
            ui.add_enabled_ui(false, |ui| switch(ui, &mut true, text, "Always on while a pre-release is installed."));
        } else {
            changed |= switch(ui, &mut self.settings.pre_releases, text, "");
        }
        changed
    }

    fn settings_file(&mut self, ui: &mut Ui) {
        let folder = self.settings_path.as_ref().and_then(|path| path.parent()).map(|folder| folder.to_path_buf());
        if let Some(folder) = &folder {
            ui.weak(format!("Saved in {}", folder.display()));
        }
        ui.horizontal(|ui| {
            if let Some(folder) = folder.filter(|_| ui.button("Open Folder").clicked()) {
                let created = std::fs::create_dir_all(&folder).map_err(|error| error.to_string());
                self.error = created.and_then(|()| platform::open(&folder.to_string_lossy())).err();
            }
            if ui.button("Reset to Defaults...").clicked() {
                let text = "DevPilot also stops starting with Windows. Your SSH config file, the distributions you keep \
                            running and the window size are kept.";
                self.ask("Put every option on this page back to its default?", text, "Reset Settings", |app, ctx| {
                    app.settings.reset();
                    app.save_settings();
                    app.set_starts_with_windows(false);
                    ctx.set_theme(app.settings.theme);
                    app.update_tray();
                    app.update_keep_awake(ctx);
                });
            }
        });
    }
}
