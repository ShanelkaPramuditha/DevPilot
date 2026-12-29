//! What can be done with a distribution, from the buttons, the menu and the command palette.

use std::thread;
use std::time::Duration;

use eframe::egui;

use super::cleanup::{CleanUpDialog, Place};
use super::copies::{CloneForm, ImportForm};
use super::icons;
use super::mounts::MountsDialog;
use super::settings::SettingsDialog;
use super::{App, Dialog, Message};
use crate::core::progress::Progress;
use crate::platform;
use crate::wsl::{Distro, Wsl};

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Terminal(String),
    VsCode(String),
    Files(String),
    Start(String),
    Stop(String),
    Restart(String),
    SetDefault(String),
    Mounts(String),
    Settings(String),
    /// To the other WSL version, 1 or 2.
    Convert(String, u8),
    /// Deletes caches in it.
    CleanUp(String),
    CleanUpWindows,
    /// Makes the disk file smaller.
    Shrink(String),
    Clone(String),
    Export(String),
    Unregister(String),
    Install(String),
    Import,
    SharedSettings,
    InstallWsl,
    UpdateWsl,
    Shutdown,
    FreeCache,
}

impl Action {
    /// The actions that make sense for a distribution as it is now, in menu order.
    pub fn all(distro: &Distro) -> Vec<Action> {
        let name = || distro.name.clone();
        let mut all = vec![Action::Terminal(name())];
        if platform::vs_code().is_some() {
            all.push(Action::VsCode(name()));
        }
        all.push(Action::Files(name()));
        if distro.running {
            all.extend([Action::Stop(name()), Action::Restart(name())]);
        } else {
            all.push(Action::Start(name()));
        }
        if !distro.is_default {
            all.push(Action::SetDefault(name()));
        }
        all.extend([
            Action::Mounts(name()),
            Action::Settings(name()),
            Action::Convert(name(), if distro.version == 2 { 1 } else { 2 }),
            Action::Clone(name()),
            Action::Export(name()),
            Action::CleanUp(name()),
        ]);
        if distro.version == 2 && !distro.sparse {
            all.push(Action::Shrink(name()));
        }
        all.push(Action::Unregister(name()));
        all
    }

    /// The actions that are not about one distribution.
    pub fn general() -> [Action; 6] {
        [
            Action::Import,
            Action::SharedSettings,
            Action::Shutdown,
            Action::FreeCache,
            Action::UpdateWsl,
            Action::CleanUpWindows,
        ]
    }

    /// The ones an item of the Installed page has its own buttons for; the others are in its menu.
    pub fn has_button(&self) -> bool {
        matches!(self, Action::Terminal(_) | Action::VsCode(_) | Action::Files(_) | Action::Start(_) | Action::Stop(_))
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Action::Terminal(_) => icons::TERMINAL,
            Action::VsCode(_) => icons::CODE,
            Action::Files(_) => icons::FOLDER,
            Action::Start(_) => icons::PLAY,
            Action::Stop(_) => icons::STOP,
            Action::Restart(_) => icons::REFRESH,
            Action::SetDefault(_) => icons::STAR,
            Action::Mounts(_) => icons::DISK,
            Action::Settings(_) | Action::SharedSettings => icons::GEAR,
            Action::Convert(..) | Action::Shrink(_) => icons::CONVERT,
            Action::Clone(_) => icons::COPY,
            Action::Export(_) => icons::EXPORT,
            Action::Unregister(_) => icons::TRASH,
            Action::Install(_) | Action::InstallWsl => icons::DOWNLOAD,
            Action::Import => icons::IMPORT,
            Action::UpdateWsl => icons::UPDATE,
            Action::Shutdown => icons::POWER,
            Action::FreeCache | Action::CleanUp(_) | Action::CleanUpWindows => icons::BROOM,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Action::Terminal(_) => "Open Terminal",
            Action::VsCode(_) => "Open in VS Code",
            Action::Files(_) => "Open Files",
            Action::Start(_) => "Start",
            Action::Stop(_) => "Stop",
            Action::Restart(_) => "Restart",
            Action::SetDefault(_) => "Set as Default",
            Action::Mounts(_) => "Folder Mounts...",
            Action::Settings(_) => "Settings...",
            Action::Convert(_, 1) => "Convert to WSL 1",
            Action::Convert(..) => "Convert to WSL 2",
            Action::CleanUp(_) => "Clean Up...",
            Action::CleanUpWindows => "Clean Up Windows...",
            Action::Shrink(_) => "Shrink Disk...",
            Action::Clone(_) => "Clone...",
            Action::Export(_) => "Export...",
            Action::Unregister(_) => "Unregister...",
            Action::Install(_) => "Install",
            Action::Import => "Import...",
            Action::SharedSettings => "WSL Settings...",
            Action::InstallWsl => "Install WSL",
            Action::UpdateWsl => "Update WSL",
            Action::Shutdown => "Shut Down WSL",
            Action::FreeCache => "Free Cached Memory",
        }
    }
}

impl App {
    /// Runs an action, after a question when it closes programs, deletes or downloads something.
    pub(super) fn request(&mut self, ctx: &egui::Context, action: Action) {
        let (title, text, button) = match &action {
            Action::Restart(name) => {
                (format!("Restart {name}?"), "Programs running in it will be closed.".into(), format!("Restart {name}"))
            }
            Action::Install(name) => (
                format!("Install {name}?"),
                "A console window will open to download the distribution. When it finishes, it asks you to create a \
                 Linux username and password. Type 'exit' to close the window when you are done."
                    .into(),
                format!("Install {name}"),
            ),
            Action::Convert(name, version) => (
                format!("Convert {name} to WSL {version}?"),
                "This can take several minutes and the distribution will be stopped.".into(),
                format!("Convert {name}"),
            ),
            Action::Shrink(name) => (
                format!("Shrink the disk of {name}?"),
                format!(
                    "{name} will be stopped first, and programs running in it will be closed. Its disk file is checked \
                     and made as small as its files allow, which can take several minutes. Do not turn off the PC \
                     meanwhile. Nothing in {name} is deleted."
                ),
                "Stop and Shrink".into(),
            ),
            Action::Unregister(name) => (
                format!("Unregister {name}?"),
                "This permanently DELETES the distribution and all files inside it. Export it first if you want to \
                 keep a backup."
                    .into(),
                format!("Delete {name}"),
            ),
            Action::InstallWsl => (
                "Install WSL?".into(),
                "Windows asks for administrator rights, and may need a restart afterwards.".into(),
                "Install".into(),
            ),
            Action::Shutdown => (
                "Shut down WSL?".into(),
                "This will stop ALL WSL distributions and their running programs.".to_string(),
                "Shut down".into(),
            ),
            _ => return self.run(ctx, action),
        };
        self.ask(&title, &text, &button, move |app, ctx| app.run(ctx, action));
    }

    fn run(&mut self, ctx: &egui::Context, action: Action) {
        let label = action.label();
        let distro = |app: &App, name: &str| app.distros().iter().find(|d| d.name == name).cloned();
        self.wsl_used |= matches!(
            action,
            Action::Terminal(_) | Action::Files(_) | Action::VsCode(_) | Action::Start(_) | Action::Restart(_)
        );
        match action {
            Action::Terminal(name) => self.opened(ctx, label, platform::open_terminal(&name, "~")),
            Action::Install(name) => self.opened(ctx, label, platform::install(&name)),
            Action::Files(name) => self.opened(ctx, label, platform::open_files(&name)),
            Action::VsCode(name) => self.operate(
                ctx,
                &format!("Opening {name} in VS Code..."),
                move |wsl| platform::open_vs_code(&name, &wsl.default_user(&name)?.home),
                |_, _, ()| {},
            ),
            Action::Start(name) => {
                self.change(ctx, format!("Starting {name}..."), format!("{name} is running"), move |w| w.start(&name));
            }
            Action::Stop(name) => {
                self.change(ctx, format!("Stopping {name}..."), format!("{name} is stopped"), move |w| w.stop(&name));
            }
            Action::Restart(name) => {
                let done = format!("{name} was restarted");
                self.change(ctx, format!("Restarting {name}..."), done, move |wsl| wsl.restart(&name));
            }
            Action::SetDefault(name) => {
                let done = format!("{name} is the default");
                self.change(ctx, format!("Setting {name} as default..."), done, move |wsl| wsl.set_default(&name));
            }
            Action::Convert(name, version) => {
                let busy = format!("Converting {name} to WSL {version}... this can take several minutes.");
                let done = format!("{name} uses WSL {version}");
                self.change_stopped(ctx, name, busy, done, move |wsl, name| wsl.set_version(name, version));
            }
            Action::Unregister(name) => {
                let done = format!("{name} was unregistered");
                self.change(ctx, format!("Unregistering {name}..."), done, move |wsl| wsl.unregister(&name));
            }
            Action::CleanUp(name) => CleanUpDialog::open(self, ctx, Place::Distro(name)),
            Action::CleanUpWindows => CleanUpDialog::open(self, ctx, Place::Windows),
            Action::Shrink(name) => self.shrink(ctx, name, false, String::new()),
            Action::InstallWsl => self.operate(
                ctx,
                "Installing WSL. Follow the console window...",
                |wsl| {
                    platform::install_wsl()?;
                    Ok(wsl.is_installed())
                },
                |app, _, ready| {
                    let text = if ready {
                        "Choose a distribution on the Available page."
                    } else {
                        "Restart Windows to finish the installation, and then open DevPilot again."
                    };
                    app.inform("WSL has been installed", text);
                },
            ),
            Action::UpdateWsl => {
                let keep = self.settings.keep_running.clone();
                let update = move |wsl: &Wsl| {
                    // It stops all distributions.
                    wsl.keeping(None, &keep, |_| {
                        platform::update_wsl()?.wait().map(drop).map_err(|error| error.to_string())
                    })
                };
                self.operate(ctx, "Updating WSL. Follow the console window...", update, |app, ctx, ()| {
                    app.check_wsl_version(ctx);
                });
            }
            Action::Shutdown => {
                self.change(ctx, "Shutting down WSL...".into(), "WSL is shut down".into(), |wsl| wsl.shutdown());
            }
            Action::FreeCache => {
                let done = "Cached memory was freed".into();
                self.change(ctx, "Freeing cached memory...".into(), done, |wsl| wsl.free_cache());
            }
            Action::Export(name) => self.export(ctx, name),
            Action::Mounts(name) => MountsDialog::open(self, ctx, name),
            Action::Settings(name) => {
                if let Some(distro) = distro(self, &name) {
                    SettingsDialog::open(self, ctx, Some(distro));
                }
            }
            Action::SharedSettings => SettingsDialog::open(self, ctx, None),
            Action::Clone(name) => {
                if let Some(original) = distro(self, &name) {
                    self.dialog = Some(Dialog::Clone(CloneForm::new(original, self.distros())));
                }
            }
            Action::Import => self.dialog = Some(Dialog::Import(ImportForm::new())),
        }
    }

    /// Runs one command that changes a distribution.
    pub(super) fn change(
        &mut self,
        ctx: &egui::Context,
        busy: String,
        done: String,
        task: impl FnOnce(&Wsl) -> Result<(), String> + Send + 'static,
    ) {
        self.operate(ctx, &busy, task, |app, _, ()| app.status = done);
    }

    /// The same for a command that stops the distribution. One that is kept running starts again afterwards.
    pub(super) fn change_stopped(
        &mut self,
        ctx: &egui::Context,
        name: String,
        busy: String,
        done: String,
        task: impl FnOnce(&Wsl, &str) -> Result<(), String> + Send + 'static,
    ) {
        let keep = self.settings.keep_running.clone();
        self.change(ctx, busy, done, move |wsl| wsl.keeping(Some(&name), &keep, |wsl| task(wsl, &name)));
    }

    /// The same for a command that tells how far it is.
    pub(super) fn change_stopped_showing(
        &mut self,
        ctx: &egui::Context,
        name: String,
        busy: &str,
        done: String,
        task: impl FnOnce(&Wsl, &Progress) -> Result<(), String> + Send + 'static,
    ) {
        let keep = self.settings.keep_running.clone();
        let task = move |wsl: &Wsl, progress: &Progress| wsl.keeping(Some(&name), &keep, |wsl| task(wsl, progress));
        self.operate_showing(ctx, busy, task, |app, _, ()| app.status = done);
    }

    /// Follows a window that was opened: the distribution starts with it, and may stop or be new
    /// when it closes.
    pub(super) fn opened(&mut self, ctx: &egui::Context, label: &str, window: Result<std::process::Child, String>) {
        match window {
            Ok(mut window) => {
                self.work(ctx, |_| {
                    thread::sleep(Duration::from_secs(3));
                    Message::Changed
                });
                self.work(ctx, move |_| {
                    let _ = window.wait();
                    Message::Changed
                });
            }
            Err(error) => self.error = Some(format!("{label} failed: {error}")),
        }
    }
}
