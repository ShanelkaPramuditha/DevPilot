//! What can be done with a distribution, from the buttons, the menu and the command palette.

use std::thread;
use std::time::Duration;

use eframe::egui;

use super::{App, Message, Question};
use crate::platform;
use crate::wsl::Distro;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Terminal(String),
    Files(String),
    Start(String),
    Stop(String),
    Restart(String),
    SetDefault(String),
    Install(String),
    FreeCache,
}

impl Action {
    /// The actions for a distribution, in menu order.
    pub fn all(distro: &str) -> [Action; 6] {
        let name = || distro.to_string();
        [
            Action::Terminal(name()),
            Action::Files(name()),
            Action::Start(name()),
            Action::Stop(name()),
            Action::Restart(name()),
            Action::SetDefault(name()),
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Action::Terminal(_) => "Open Terminal",
            Action::Files(_) => "Open Files",
            Action::Start(_) => "Start",
            Action::Stop(_) => "Stop",
            Action::Restart(_) => "Restart",
            Action::SetDefault(_) => "Set as Default",
            Action::Install(_) => "Install",
            Action::FreeCache => "Free Cached Memory",
        }
    }

    /// Whether it makes sense for the distribution as it is now.
    pub fn applies_to(&self, distro: &Distro) -> bool {
        match self {
            Action::Start(_) => !distro.running,
            Action::Stop(_) | Action::Restart(_) => distro.running,
            Action::SetDefault(_) => !distro.is_default,
            _ => true,
        }
    }
}

impl App {
    /// Runs an action, after a question when it closes programs or downloads something.
    pub(super) fn request(&mut self, ctx: &egui::Context, action: Action) {
        self.question = match &action {
            Action::Restart(name) => Some(Question {
                title: format!("Restart {name}?"),
                text: "Programs running in it will be closed.".into(),
                button: format!("Restart {name}"),
                action,
            }),
            Action::Install(name) => Some(Question {
                title: format!("Install {name}?"),
                text: "A console window will open to download the distribution. When it finishes, it asks you to \
                       create a Linux username and password. Type 'exit' to close the window when you are done."
                    .into(),
                button: format!("Install {name}"),
                action,
            }),
            _ => {
                self.run(ctx, action);
                None
            }
        };
    }

    pub(super) fn run(&mut self, ctx: &egui::Context, action: Action) {
        let opened = match &action {
            Action::Terminal(name) => platform::open_terminal(name),
            Action::Install(name) => platform::install(name),
            Action::Files(name) => platform::open_files(name),
            _ => return self.run_in_background(ctx, action),
        };

        match opened {
            Ok(mut window) => {
                // The distribution starts with the window, and may stop or be new when it closes.
                self.work(ctx, |_| {
                    thread::sleep(Duration::from_secs(3));
                    Message::Changed
                });
                self.work(ctx, move |_| {
                    let _ = window.wait();
                    Message::Changed
                });
            }
            Err(error) => self.error = Some(format!("{} failed: {error}", action.label())),
        }
    }

    fn run_in_background(&mut self, ctx: &egui::Context, action: Action) {
        // One at a time: starting while stopping has no good outcome.
        if self.busy.is_some() {
            return;
        }

        let (busy, done) = match &action {
            Action::Start(name) => (format!("Starting {name}..."), format!("{name} is running")),
            Action::Stop(name) => (format!("Stopping {name}..."), format!("{name} is stopped")),
            Action::Restart(name) => (format!("Restarting {name}..."), format!("{name} was restarted")),
            Action::SetDefault(name) => (format!("Setting {name} as default..."), format!("{name} is the default")),
            _ => ("Freeing cached memory...".into(), "Cached memory was freed".into()),
        };
        self.busy = Some(busy);
        self.work(ctx, move |wsl| {
            let result = match &action {
                Action::Start(name) => wsl.start(name),
                Action::Stop(name) => wsl.stop(name),
                Action::Restart(name) => wsl.restart(name),
                Action::SetDefault(name) => wsl.set_default(name),
                _ => wsl.free_cache(),
            };
            Message::Done(result.map(|()| done))
        });
    }
}
