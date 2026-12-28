//! Opens the window.

// No console window behind the app.
#![cfg_attr(windows, windows_subsystem = "windows")]

use devpilot::ui::App;
use devpilot::wsl::{SystemRunner, Wsl, settings};
use devpilot::{platform, preferences};
use eframe::egui::{self, ViewportBuilder};

struct Window(App);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.0.show(ui);
    }
}

fn main() {
    // There is no console to print to, so a crash would otherwise look like nothing happened.
    std::panic::set_hook(Box::new(|panic| {
        platform::show_error(&format!("DevPilot has to close because of an unexpected error.\n\n{panic}"));
    }));

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("DevPilot")
            .with_app_id("DevPilot")
            .with_icon(icon)
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([760.0, 480.0]),
        centered: true,
        ..Default::default()
    };
    let app = App::new(Wsl::new(Box::new(SystemRunner)), preferences::default_path(), settings::shared_path());
    let result = eframe::run_native("DevPilot", options, Box::new(|_| Ok(Box::new(Window(app)))));
    if let Err(error) = result {
        platform::show_error(&format!("DevPilot could not open its window. It needs OpenGL 2.0 or later.\n\n{error}"));
    }
}
