use devpilot::preferences::{load, save};
use eframe::egui::ThemePreference;

#[test]
fn the_theme_is_remembered() {
    let folder = std::env::temp_dir().join(format!("devpilot-test-{}", std::process::id()));
    let file = folder.join("DevPilot").join("settings.json");

    assert_eq!(load(Some(&file)), ThemePreference::System, "nothing saved yet");
    for theme in [ThemePreference::Dark, ThemePreference::Light, ThemePreference::System] {
        save(Some(&file), theme).unwrap();
        assert_eq!(load(Some(&file)), theme);
    }

    std::fs::write(&file, "not json").unwrap();
    assert_eq!(load(Some(&file)), ThemePreference::System, "a damaged file does not stop DevPilot");
    std::fs::remove_dir_all(folder).unwrap();
}
