//! The settings file.

use std::fs;

use devpilot::preferences::{Preferences, StartupWindow};
use eframe::egui::ThemePreference;

fn changed() -> Preferences {
    Preferences {
        theme: ThemePreference::Dark,
        window: Some([1200.0, 800.0]),
        close_to_tray: true,
        tray_hint_shown: true,
        startup_window: StartupWindow::Hidden,
        turn_wsl_off: true,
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
        tray_hint_shown: true,
        window: Some([1200.0, 800.0]),
        keep_running: vec!["Ubuntu".into()],
        last_update_check: 1_800_000_000,
        ssh_config: Some("D:/ssh/config".into()),
        usage_interval: 0,
        ..Default::default()
    };
    assert_eq!(preferences, expected);
}

#[test]
fn the_settings_of_version_1_are_taken_over() {
    let folder = std::env::temp_dir().join(format!("devpilot-old-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let (old, path) = (folder.join("settings.json"), folder.join("rust-settings.json"));
    let text = r#"{
        "Theme": "Dark", "WindowWidth": 1200, "WindowHeight": 800, "WindowMaximized": false,
        "SidebarCollapsed": false, "CloseToTray": true, "MinimizeToTray": false, "StartupWindow": null,
        "StartPage": "UsageTab", "LastPage": "SshTab", "NotifyWhenDone": false, "RemoteKeepRunning": ["Ubuntu"],
        "RemoteKeepAwake": true, "CheckForUpdatesAutomatically": false, "IncludePreReleases": false,
        "LastUpdateCheck": "2026-12-01T10:00:00+05:30", "SkippedVersion": null, "SshConfigPath": "D:/ssh/config"
    }"#;
    fs::write(&old, text).unwrap();
    let expected = Preferences { last_update_check: 0, usage_interval: 5, turn_wsl_off: false, ..changed() };
    assert_eq!(Preferences::load(Some(&path)), expected);
    assert_eq!(fs::read_to_string(&old).unwrap(), text);

    // Only until this version has saved its own.
    Preferences::default().save(Some(&path)).unwrap();
    assert_eq!(Preferences::load(Some(&path)), Preferences::default());
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_hint_about_the_notification_area_is_shown_once() {
    let folder = std::env::temp_dir().join(format!("devpilot-hint-{}", std::process::id()));
    let path = folder.join("settings.json");
    // Turned on now: the user has not seen it, and then sees it once.
    for shown in [false, true] {
        let preferences = Preferences { close_to_tray: true, tray_hint_shown: shown, ..Default::default() };
        preferences.save(Some(&path)).unwrap();
        assert_eq!(Preferences::load(Some(&path)).tray_hint_shown, shown);
    }
    // From before DevPilot remembered it.
    fs::write(&path, r#"{"closeToTray":true}"#).unwrap();
    assert!(Preferences::load(Some(&path)).tray_hint_shown);
    fs::remove_dir_all(folder).unwrap();
}
