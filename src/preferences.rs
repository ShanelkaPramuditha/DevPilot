//! What DevPilot remembers. DevPilot 1 was another program with its own file, settings.json, which is
//! read the first time and left alone, so going back to it is possible.

use std::path::{Path, PathBuf};

use eframe::egui::ThemePreference;
use serde_json::{Value, json};

/// How DevPilot appears when it starts with Windows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StartupWindow {
    /// Only the icon in the notification area.
    Hidden,
    /// Minimized on the taskbar.
    Minimized,
    Open,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preferences {
    pub theme: ThemePreference,
    /// Show the sidebar as icons only.
    pub narrow_sidebar: bool,
    /// Size of the window when it last closed.
    pub window: Option<[f32; 2]>,
    pub maximized: bool,
    /// Closing the window keeps DevPilot running in the notification area.
    pub close_to_tray: bool,
    pub minimize_to_tray: bool,
    /// The user was told once that closing the window does not end DevPilot.
    pub tray_hint_shown: bool,
    pub startup_window: StartupWindow,
    /// Turn off what runs shortly after Windows started, except `keep_running`.
    pub turn_wsl_off: bool,
    /// The page to open on; none for the one used last.
    pub start_page: Option<String>,
    pub last_page: Option<String>,
    /// Tell the user when long work finishes while they are in another app.
    pub notify: bool,
    /// Distributions that are started with DevPilot, for remote access.
    pub keep_running: Vec<String>,
    /// Keep Windows awake while someone is connected to a distribution.
    pub keep_awake: bool,
    pub check_updates: bool,
    pub pre_releases: bool,
    /// When the last update check succeeded, in seconds since 1970.
    pub last_update_check: u64,
    /// The newer version that check found.
    pub available_version: Option<String>,
    /// A version the user does not want to be told about again.
    pub skipped_version: Option<String>,
    /// The SSH config file to manage; none for the default one.
    pub ssh_config: Option<PathBuf>,
    /// Seconds between two measurements on the Usage page; 0 measures only when asked.
    pub usage_interval: u64,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            narrow_sidebar: false,
            window: None,
            maximized: false,
            close_to_tray: false,
            minimize_to_tray: false,
            tray_hint_shown: false,
            startup_window: StartupWindow::Minimized,
            turn_wsl_off: false,
            start_page: None,
            last_page: None,
            notify: true,
            keep_running: Vec::new(),
            keep_awake: false,
            check_updates: true,
            pre_releases: false,
            last_update_check: 0,
            available_version: None,
            skipped_version: None,
            ssh_config: None,
            usage_interval: 5,
        }
    }
}

const THEMES: [(ThemePreference, &str); 3] =
    [(ThemePreference::System, "system"), (ThemePreference::Light, "light"), (ThemePreference::Dark, "dark")];
const STARTUP_WINDOWS: [(StartupWindow, &str); 3] =
    [(StartupWindow::Hidden, "hidden"), (StartupWindow::Minimized, "minimized"), (StartupWindow::Open, "open")];

fn name_of<T: PartialEq>(names: &[(T, &'static str)], value: T) -> &'static str {
    names.iter().find(|(known, _)| *known == value).map_or("", |(_, name)| name)
}

fn value_of<T: Copy>(names: &[(T, &str)], name: &Value, default: T) -> T {
    names.iter().find(|(_, known)| name.as_str() == Some(known)).map_or(default, |(value, _)| *value)
}

/// %LocalAppData%\DevPilot\rust-settings.json
pub fn default_path() -> Option<PathBuf> {
    let folder = std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_CONFIG_HOME" })?;
    Some(PathBuf::from(folder).join("DevPilot").join("rust-settings.json"))
}

/// The settings of DevPilot 1 in the same folder, with the names used here.
fn from_version_1(path: &Path) -> Option<Value> {
    let old: Value = serde_json::from_str(&std::fs::read_to_string(path.with_file_name("settings.json")).ok()?).ok()?;
    let page = match old["StartPage"].as_str() {
        Some("InstalledTab") => Some("Installed"),
        Some("AvailableTab") => Some("Available"),
        Some("UsageTab") => Some("Usage"),
        Some("RemoteTab") => Some("Remote Access"),
        Some("ToolsTab") => Some("Dev Tools"),
        Some("SshTab") => Some("SSH"),
        Some("KeysTab") => Some("SSH Keys"),
        _ => None,
    };
    let startup_window = match old["StartupWindow"].as_str() {
        Some("NotificationArea") => "hidden",
        Some("Window") => "open",
        // From before there was a choice.
        None if old["CloseToTray"] == Value::Bool(true) => "hidden",
        _ => "minimized",
    };
    Some(json!({
        "theme": old["Theme"].as_str().map(str::to_lowercase),
        "narrowSidebar": old["SidebarCollapsed"],
        "windowWidth": old["WindowWidth"],
        "windowHeight": old["WindowHeight"],
        "maximized": old["WindowMaximized"],
        "closeToTray": old["CloseToTray"],
        "minimizeToTray": old["MinimizeToTray"],
        "startupWindow": startup_window,
        "startPage": page,
        "notify": old["NotifyWhenDone"],
        "keepRunning": old["RemoteKeepRunning"],
        "keepAwake": old["RemoteKeepAwake"],
        "checkUpdates": old["CheckForUpdatesAutomatically"],
        "preReleases": old["IncludePreReleases"],
        "skippedVersion": old["SkippedVersion"],
        "sshConfig": old["SshConfigPath"],
    }))
}

impl Preferences {
    /// Reads the file. What is missing or cannot be read gets its default.
    pub fn load(path: Option<&Path>) -> Self {
        let saved = match path.map(std::fs::read_to_string) {
            Some(Ok(text)) => serde_json::from_str(&text).unwrap_or_default(),
            Some(Err(_)) => path.and_then(from_version_1).unwrap_or_default(),
            None => Value::Null,
        };
        let default = Self::default();
        let flag = |name: &str, default: bool| saved[name].as_bool().unwrap_or(default);
        let text = |name: &str| saved[name].as_str().map(String::from);
        let size = |name: &str| saved[name].as_f64().map(|size| size as f32).filter(|size| size.is_finite());
        Self {
            theme: value_of(&THEMES, &saved["theme"], default.theme),
            narrow_sidebar: flag("narrowSidebar", default.narrow_sidebar),
            window: size("windowWidth").zip(size("windowHeight")).map(|(width, height)| [width, height]),
            maximized: flag("maximized", default.maximized),
            close_to_tray: flag("closeToTray", default.close_to_tray),
            minimize_to_tray: flag("minimizeToTray", default.minimize_to_tray),
            // Files from before this was saved: with that option on, the user has seen it.
            tray_hint_shown: flag("trayHintShown", flag("closeToTray", default.tray_hint_shown)),
            startup_window: value_of(&STARTUP_WINDOWS, &saved["startupWindow"], default.startup_window),
            turn_wsl_off: flag("turnWslOff", default.turn_wsl_off),
            start_page: text("startPage"),
            last_page: text("lastPage"),
            notify: flag("notify", default.notify),
            keep_running: saved["keepRunning"]
                .as_array()
                .map(|names| names.iter().filter_map(|name| name.as_str().map(String::from)).collect())
                .unwrap_or_default(),
            keep_awake: flag("keepAwake", default.keep_awake),
            check_updates: flag("checkUpdates", default.check_updates),
            pre_releases: flag("preReleases", default.pre_releases),
            last_update_check: saved["lastUpdateCheck"].as_u64().unwrap_or(default.last_update_check),
            available_version: text("availableVersion"),
            skipped_version: text("skippedVersion"),
            ssh_config: text("sshConfig").map(PathBuf::from),
            usage_interval: saved["usageInterval"].as_u64().unwrap_or(default.usage_interval),
        }
    }

    /// Writes a temporary file first, so an interrupted save does not damage the settings.
    pub fn save(&self, path: Option<&Path>) -> std::io::Result<()> {
        let Some(path) = path else {
            return Ok(());
        };

        let text = json!({
            "theme": name_of(&THEMES, self.theme),
            "narrowSidebar": self.narrow_sidebar,
            "windowWidth": self.window.map(|size| size[0]),
            "windowHeight": self.window.map(|size| size[1]),
            "maximized": self.maximized,
            "closeToTray": self.close_to_tray,
            "minimizeToTray": self.minimize_to_tray,
            "trayHintShown": self.tray_hint_shown,
            "startupWindow": name_of(&STARTUP_WINDOWS, self.startup_window),
            "turnWslOff": self.turn_wsl_off,
            "startPage": self.start_page,
            "lastPage": self.last_page,
            "notify": self.notify,
            "keepRunning": self.keep_running,
            "keepAwake": self.keep_awake,
            "checkUpdates": self.check_updates,
            "preReleases": self.pre_releases,
            "lastUpdateCheck": self.last_update_check,
            "availableVersion": self.available_version,
            "skippedVersion": self.skipped_version,
            "sshConfig": self.ssh_config,
            "usageInterval": self.usage_interval,
        });
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = path.with_extension("tmp");
        std::fs::write(&new, format!("{text:#}\n"))?;
        std::fs::rename(new, path)
    }

    /// The choices on the Settings page, and to turn WSL off, as they were at first. What DevPilot remembered by itself,
    /// and what other pages save, is kept.
    pub fn reset(&mut self) {
        let old = std::mem::take(self);
        *self = Self {
            window: old.window,
            maximized: old.maximized,
            last_page: old.last_page,
            tray_hint_shown: old.tray_hint_shown,
            keep_running: old.keep_running,
            last_update_check: old.last_update_check,
            available_version: old.available_version,
            skipped_version: old.skipped_version,
            ssh_config: old.ssh_config,
            usage_interval: old.usage_interval,
            ..Self::default()
        };
    }
}
