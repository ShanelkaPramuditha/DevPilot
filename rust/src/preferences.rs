//! What DevPilot remembers. The file is separate from the C# app's settings.json, so the two
//! versions can be used side by side.

use std::path::{Path, PathBuf};

use eframe::egui::ThemePreference;
use serde_json::{Value, json};

/// %LocalAppData%\DevPilot\rust-settings.json
pub fn default_path() -> Option<PathBuf> {
    let folder = std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "XDG_CONFIG_HOME" })?;
    Some(PathBuf::from(folder).join("DevPilot").join("rust-settings.json"))
}

/// The saved theme; the one Windows uses when there is none or the file cannot be read.
pub fn load(path: Option<&Path>) -> ThemePreference {
    let text = path.and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_default();
    let saved: Value = serde_json::from_str(&text).unwrap_or_default();
    match saved["theme"].as_str() {
        Some("light") => ThemePreference::Light,
        Some("dark") => ThemePreference::Dark,
        _ => ThemePreference::System,
    }
}

pub fn save(path: Option<&Path>, theme: ThemePreference) -> std::io::Result<()> {
    let Some(path) = path else {
        return Ok(());
    };

    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let name = match theme {
        ThemePreference::System => "system",
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
    };
    std::fs::write(path, json!({ "theme": name }).to_string())
}
