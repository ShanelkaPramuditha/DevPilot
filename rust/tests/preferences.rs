//! The settings file.

use std::fs;

use devpilot::preferences::{Preferences, StartupWindow};
use eframe::egui::ThemePreference;

fn changed() -> Preferences {
    Preferences {
        theme: ThemePreference::Dark,
        window: Some([1200.0, 800.0]),
        close_to_tray: true,
        startup_window: StartupWindow::Hidden,
        start_page: Some("Usage".into()),
        notify: false,
        keep_running: vec!["Ubuntu".into()],
        keep_awake: true,
        check_updates: false,
        last_update_check: 1_800_000_000,
        ssh_config: Some("D:/ssh/config".into()),
        usage_interval: 0,
        ..Default::default()
    }
}

#[test]
fn settings_survive_a_restart() {
    let folder = std::env::temp_dir().join(format!("devpilot-test-{}", std::process::id()));
    let path = folder.join("nested").join("settings.json");
    assert_eq!(Preferences::load(Some(&path)), Preferences::default());

    changed().save(Some(&path)).unwrap();
    assert_eq!(Preferences::load(Some(&path)), changed());

    // A folder in the way of the temporary file makes the next save fail; the old file stays.
    let blocker = path.with_extension("tmp");
    fs::create_dir(&blocker).unwrap();
    assert!(Preferences::default().save(Some(&path)).is_err());
    assert_eq!(Preferences::load(Some(&path)), changed());

    // Files from before the other options existed, and damaged ones.
    fs::write(&path, r#"{"theme":"light"}"#).unwrap();
    assert_eq!(Preferences::load(Some(&path)), Preferences { theme: ThemePreference::Light, ..Default::default() });
    fs::write(&path, "not json").unwrap();
    assert_eq!(Preferences::load(Some(&path)), Preferences::default());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_reset_keeps_what_is_not_on_the_settings_page() {
    let mut preferences = changed();
    preferences.reset();
    let expected = Preferences {
        window: Some([1200.0, 800.0]),
        keep_running: vec!["Ubuntu".into()],
        last_update_check: 1_800_000_000,
        ssh_config: Some("D:/ssh/config".into()),
        usage_interval: 0,
        ..Default::default()
    };
    assert_eq!(preferences, expected);
}
