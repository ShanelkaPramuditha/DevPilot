//! Opens the window.

// No console window behind the app.
#![cfg_attr(windows, windows_subsystem = "windows")]

use devpilot::platform;
use devpilot::preferences::{self, Preferences, StartupWindow};
use devpilot::ui::App;
use devpilot::wsl::{SystemRunner, Wsl, settings};
use eframe::egui::{self, ViewportBuilder};

struct Window(App);

impl eframe::App for Window {
    /// Runs before each frame, and also while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.0.update(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.0.show(ui);
    }
}

fn main() {
    // There is no console to print to, so a crash would otherwise look like nothing happened.
    std::panic::set_hook(Box::new(|panic| {
        platform::show_error(&format!("DevPilot has to close because of an unexpected error.\n\n{panic}"));
        // Also when it was in a thread, whose work would otherwise seem to run forever.
        std::process::exit(1);
    }));

    if platform::open_running_instance() {
        return;
    }

    platform::remove_old_startup_entry();
    let path = preferences::default_path();
    let settings = Preferences::load(path.as_deref());
    let by_windows = std::env::args().any(|arg| arg.eq_ignore_ascii_case(platform::STARTED_BY_WINDOWS));
    let start = if by_windows { settings.startup_window } else { StartupWindow::Open };
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("DevPilot")
            .with_app_id("DevPilot")
            .with_icon(icon)
            .with_inner_size(settings.window.unwrap_or([1100.0, 760.0]))
            .with_min_inner_size([760.0, 480.0])
            .with_maximized(settings.maximized)
            // Does not take the keyboard from another app when Windows starts it.
            .with_active(start == StartupWindow::Open),
        centered: true,
        ..Default::default()
    };
    let mut app = App::new(Wsl::new(Box::new(SystemRunner)), path, settings::shared_path());
    let result = eframe::run_native(
        "DevPilot",
        options,
        Box::new(move |creation| {
            app.start(&creation.egui_ctx, start);
            Ok(Box::new(Window(app)))
        }),
    );
    if let Err(error) = result {
        platform::show_error(&format!("DevPilot could not open its window. It needs OpenGL 2.0 or later.\n\n{error}"));
    }
}
