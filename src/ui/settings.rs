//! The settings of a distribution (/etc/wsl.conf and its disk) and those all distributions share
//! (.wslconfig), as a form or as text.

use std::path::{Path, PathBuf};

use eframe::egui::{self, FontId, RichText, ScrollArea, TextEdit, Ui};

use super::copies::field;
use super::{App, Dialog, theme, widgets};
use crate::core::format;
use crate::platform::{self, Pick};
use crate::wsl::settings::{self, Config, Definition, Kind, normalize_size};
use crate::wsl::{Distro, Wsl};

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Distro,
    Shared,
    Disk,
    Files,
}

pub struct SettingsDialog {
    distro: Option<Distro>,
    tab: Tab,
    /// Nothing until it is read. A file that cannot be read is never saved.
    conf: Option<Result<Config, String>>,
    shared: Result<Config, String>,
    shared_path: Option<PathBuf>,
    /// The text editor, and which of the two files it shows.
    text: String,
    text_is_shared: bool,
    size: String,
    problems: Vec<String>,
    status: String,
    /// The user wants to close it while there are changes.
    closing: bool,
}

impl SettingsDialog {
    pub fn open(app: &mut App, ctx: &egui::Context, distro: Option<Distro>) {
        let path = app.shared_config.clone();
        let shared = match &path {
            Some(path) => settings::read_shared(path).map(|text| Config::new(settings::shared(), &text)),
            None => Err("The user folder was not found.".into()),
        };
        let name = distro.as_ref().map(|d| d.name.clone());
        app.dialog = Some(Dialog::Settings(Box::new(Self {
            tab: if distro.is_some() { Tab::Distro } else { Tab::Shared },
            text_is_shared: distro.is_none(),
            distro,
            conf: None,
            shared,
            shared_path: path,
            text: String::new(),
            size: String::new(),
            problems: Vec::new(),
            status: String::new(),
            closing: false,
        })));

        let Some(name) = name else {
            return;
        };
        let busy = format!("Reading the settings of {name}...");
        // The error is shown in the dialog, in place of the settings.
        let read = move |wsl: &Wsl| {
            let read = || Ok(Config::new(settings::for_distro(&wsl.users(&name)?), &wsl.read_conf(&name)?));
            Ok(read())
        };
        app.operate(ctx, &busy, read, |app, _, conf| {
            if let Some(Dialog::Settings(dialog)) = &mut app.dialog {
                dialog.conf = Some(conf);
                dialog.show_text();
            }
        });
    }

    fn config(&mut self, shared: bool) -> Option<&mut Config> {
        if shared { self.shared.as_mut().ok() } else { self.conf.as_mut()?.as_mut().ok() }
    }

    fn configs(&mut self) -> impl Iterator<Item = &mut Config> {
        self.shared.as_mut().ok().into_iter().chain(self.conf.as_mut().and_then(|conf| conf.as_mut().ok()))
    }

    /// Brings the files up to date with what was typed. False when something is wrong with it.
    fn commit(&mut self) -> bool {
        self.problems.clear();
        if self.tab == Tab::Files {
            let text = std::mem::take(&mut self.text);
            if let Some(config) = self.config(self.text_is_shared) {
                config.set_text(&text);
            }
            self.text = text;
        } else {
            self.problems = self.configs().flat_map(Config::apply).collect();
        }
        self.problems.is_empty()
    }

    fn changed(&mut self) -> bool {
        self.configs().any(|config| config.changed())
    }

    fn show_text(&mut self) {
        self.text = self.config(self.text_is_shared).map(|config| config.text()).unwrap_or_default();
    }

    pub fn show(mut self: Box<Self>, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let idle = app.busy.is_none();
        let title = match &self.distro {
            Some(distro) => format!("Settings of {}", distro.name),
            None => "WSL Settings".into(),
        };
        let height = (ctx.content_rect().height() - 260.0).clamp(160.0, 520.0);
        let modal = widgets::dialog(ctx, egui::Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(700.0);
            ui.label(RichText::new(title).font(theme::semibold(18.0)));
            ui.add_enabled_ui(idle, |ui| {
                self.tabs(ui);
                ScrollArea::vertical().id_salt(self.tab as u8).max_height(height).min_scrolled_height(height).show(
                    ui,
                    |ui| match self.tab {
                        Tab::Distro => self.distro_form(ui),
                        Tab::Shared => self.shared_form(ui),
                        Tab::Disk => self.disk(ui, app, ctx),
                        Tab::Files => self.files(ui),
                    },
                );
            });
            ui.separator();
            for problem in &self.problems {
                ui.colored_label(theme::palette(ui).critical, problem);
            }
            self.footer(ui, app, ctx)
        });

        // Closing while a file is written would hide what became of it.
        let mut close = modal.inner;
        if modal.should_close() && idle && !self.closing {
            let fine = self.commit();
            self.closing = !fine || self.changed();
            close = !self.closing;
        }
        if close { None } else { Some(Dialog::Settings(self)) }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let has_disk = self.distro.as_ref().is_some_and(|d| d.disk_file.is_some());
        ui.horizontal(|ui| {
            for (tab, label, visible) in [
                (Tab::Distro, "This distribution", self.distro.is_some()),
                (Tab::Shared, "All distributions", true),
                (Tab::Disk, "Disk", has_disk),
                (Tab::Files, "Config files", true),
            ] {
                if visible && ui.selectable_label(self.tab == tab, label).clicked() && self.tab != tab {
                    self.commit();
                    self.tab = tab;
                    self.show_text();
                }
            }
        });
    }

    fn distro_form(&mut self, ui: &mut Ui) {
        match &mut self.conf {
            None => {
                ui.weak("Reading...");
            }
            Some(Err(error)) => {
                ui.colored_label(theme::palette(ui).critical, format!("The settings could not be read: {error}"));
            }
            Some(Ok(config)) => {
                ui.weak(
                    "Saved in /etc/wsl.conf. They only affect this distribution and apply after it restarts. Leave a \
                     value on Default to let WSL decide.",
                );
                form(ui, config);
            }
        }
    }

    fn shared_form(&mut self, ui: &mut Ui) {
        match &mut self.shared {
            Err(error) => {
                let text = format!(".wslconfig could not be read, so it cannot be changed here: {error}");
                ui.colored_label(theme::palette(ui).critical, text);
            }
            Ok(config) => {
                ui.weak(
                    "Saved in .wslconfig in your user folder. They affect every WSL 2 distribution and apply after WSL \
                     is shut down.",
                );
                form(ui, config);
            }
        }
    }

    fn files(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (shared, label, visible) in
                [(false, "/etc/wsl.conf", self.distro.is_some()), (true, ".wslconfig", true)]
            {
                if visible
                    && ui.selectable_label(self.text_is_shared == shared, label).clicked()
                    && self.text_is_shared != shared
                {
                    self.commit();
                    self.text_is_shared = shared;
                    self.show_text();
                }
            }
        });
        if self.config(self.text_is_shared).is_none() {
            ui.weak("This file could not be read.");
            return;
        }
        let editor = TextEdit::multiline(&mut self.text).code_editor().desired_rows(16).desired_width(f32::INFINITY);
        ui.add(editor.font(FontId::monospace(13.0)));
    }

    fn disk(&mut self, ui: &mut Ui, app: &mut App, ctx: &egui::Context) {
        let Some(distro) = self.distro.clone() else {
            return;
        };
        let (name, file) = (distro.name.clone(), distro.disk_file.unwrap_or_default());
        let stops = format!("{name} will be stopped first. Programs running in it will be closed.");

        ui.strong("Location");
        ui.label(format!("{} · {}", file.display(), format::size(distro.disk_bytes)));
        ui.horizontal(|ui| {
            if ui.button("Open Folder").clicked() {
                let folder = distro.location.unwrap_or_default();
                app.opened(ctx, "Opening the folder", platform::open_folder(&folder));
            }
            if ui.button("Move...").clicked() {
                let (name, stops) = (name.clone(), stops.clone());
                app.pick(ctx, Pick::Folder, &format!("Choose where to move {name}"), move |app, folder| {
                    let target = folder.join(&name);
                    let title = format!("Move {name} to {}?", target.display());
                    let text = format!("This copies the whole disk file and can take a while. {stops}");
                    app.ask(&title, &text, "Move", move |app, ctx| {
                        let busy = format!("Moving {name}... this can take several minutes.");
                        let done = format!("{name} was moved to {}.", target.display());
                        Self::change_disk(app, ctx, name, &busy, done, move |wsl, name| wsl.move_to(name, &target));
                    });
                });
            }
        });

        ui.add_space(8.0);
        ui.strong("Sparse disk");
        let sparse = platform::is_sparse(&file);
        ui.label(if sparse { "On: freed space is given back to Windows." } else { "Off" });
        let button = if sparse { "Turn Off" } else { "Turn On" };
        if ui.button(button).clicked() {
            let name = name.clone();
            let warning = "Microsoft calls sparse disks experimental, and some people reported damaged files. Shrink on \
                           the Storage page gives space back without it.";
            let text = if sparse { stops.clone() } else { format!("{warning}\n\n{stops}") };
            app.ask(&format!("{button} the sparse disk?"), &text, button, move |app, ctx| {
                Self::set_sparse(app, ctx, name, !sparse, false);
            });
        }

        ui.add_space(8.0);
        ui.strong("Maximum size");
        field(ui, "The disk grows as needed up to this size, for example 256GB.", &mut self.size);
        if ui.button("Resize").clicked() {
            match normalize_size(&self.size).filter(|size| size != "0") {
                None => self.problems = vec!["Maximum size: enter a size such as 256GB.".into()],
                Some(size) => {
                    self.problems.clear();
                    let title = format!("Set the maximum disk size of {name} to {size}?");
                    app.ask(&title, &stops, "Resize", move |app, ctx| {
                        let busy = format!("Resizing the disk to {size}...");
                        let done = format!("The maximum disk size is now {size}.");
                        Self::change_disk(app, ctx, name, &busy, done, move |wsl, name| wsl.resize(name, &size));
                    });
                }
            }
        }
    }

    fn set_sparse(app: &mut App, ctx: &egui::Context, name: String, sparse: bool, force: bool) {
        let (distro, keep) = (name.clone(), app.settings.keep_running.clone());
        // Some WSL versions refuse until they are forced; the user decides.
        let task =
            move |wsl: &Wsl| match wsl.keeping(Some(&distro), &keep, |wsl| wsl.set_sparse(&distro, sparse, force)) {
                Err(error) if !force && error.contains("allow-unsafe") => Ok(Some(error)),
                result => result.map(|()| None),
            };
        app.operate(ctx, "Changing the disk...", task, move |app, _, refused| match refused {
            Some(message) => {
                let text = format!("{message}\n\nExport a backup first if the data is important.");
                app.ask("Force it anyway?", &text, "Force", move |app, ctx| {
                    Self::set_sparse(app, ctx, name, sparse, true);
                });
            }
            None => {
                if let Some(Dialog::Settings(dialog)) = &mut app.dialog {
                    dialog.status = format!("Sparse disk turned {}.", if sparse { "on" } else { "off" });
                }
            }
        });
    }

    fn change_disk(
        app: &mut App,
        ctx: &egui::Context,
        name: String,
        busy: &str,
        done: String,
        task: impl FnOnce(&Wsl, &str) -> Result<(), String> + Send + 'static,
    ) {
        let keep = app.settings.keep_running.clone();
        let task = move |wsl: &Wsl| {
            wsl.keeping(Some(&name), &keep, |wsl| task(wsl, &name))?;
            Ok(wsl.list()?.into_iter().find(|d| d.name == name))
        };
        app.operate(ctx, busy, task, |app, _, distro| {
            if let Some(Dialog::Settings(dialog)) = &mut app.dialog {
                dialog.distro = distro.or(dialog.distro.take());
                dialog.status = done;
            }
        });
    }

    /// The buttons at the bottom. True when the dialog can close.
    fn footer(&mut self, ui: &mut Ui, app: &mut App, ctx: &egui::Context) -> bool {
        if let Some(busy) = &app.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(busy);
            });
            return false;
        }

        let mut close = false;
        widgets::right_aligned(ui, |ui| {
            if self.closing {
                if ui.button("Keep Editing").clicked() {
                    self.closing = false;
                }
                if ui.button("Discard Changes").clicked() {
                    close = true;
                }
                if widgets::primary_button(ui, "", "Save and Close", "", true).clicked() {
                    self.closing = false;
                    self.save(app, ctx, false, true);
                }
                ui.label("Save your changes?");
                return;
            }

            if ui.button("Close").clicked() {
                let fine = self.commit();
                self.closing = !fine || self.changed();
                close = !self.closing;
            }
            if ui.button("Save and Restart").clicked() {
                self.save(app, ctx, true, false);
            }
            if widgets::primary_button(ui, "", "Save", "", true).clicked() {
                self.save(app, ctx, false, false);
            }
            ui.weak(&self.status);
        });
        close
    }

    fn save(&mut self, app: &mut App, ctx: &egui::Context, restart: bool, close: bool) {
        self.status.clear();
        if !self.commit() {
            return;
        }

        let name = self.distro.as_ref().map(|d| d.name.clone());
        let changed = |config: Option<&mut Config>| config.filter(|c| c.changed()).map(|c| c.text());
        let conf = changed(self.config(false));
        let shared = changed(self.config(true)).zip(self.shared_path.clone());
        if conf.is_none() && shared.is_none() && !restart {
            self.status = "No changes to save.".into();
            return;
        }

        // Without a distribution there is only WSL as a whole to restart.
        let shut_down = shared.is_some() || name.is_none();
        let keep = app.settings.keep_running.clone();
        let job = SaveJob { name, conf, shared, restart, shut_down, close, keep };
        if restart && shut_down {
            let text = "The settings of all distributions apply after WSL is shut down. This stops ALL running \
                        distributions.";
            app.ask("Restart WSL?", text, "Save and restart WSL", move |app, ctx| job.run(app, ctx));
        } else {
            job.run(app, ctx);
        }
    }
}

/// What "Save" has to do.
struct SaveJob {
    name: Option<String>,
    conf: Option<String>,
    shared: Option<(String, PathBuf)>,
    restart: bool,
    shut_down: bool,
    close: bool,
    /// The distributions that are kept running.
    keep: Vec<String>,
}

impl SaveJob {
    fn run(self, app: &mut App, ctx: &egui::Context) {
        let (close, restart, shut_down) = (self.close, self.restart, self.shut_down);
        let hint = match (&self.name, restart, shut_down) {
            (_, true, _) => "Saved and restarted.".to_string(),
            (Some(name), false, false) => format!("Saved. Restart {name} to apply the changes."),
            _ => "Saved. Shut down WSL to apply the changes.".to_string(),
        };
        // The files that were written count as saved, also when the restart fails.
        let task = move |wsl: &Wsl| {
            let mut written = (false, false);
            let result = self.write(wsl, &mut written);
            Ok((written, result))
        };
        app.operate(ctx, "Saving...", task, move |app, _, ((conf, shared), result)| {
            let Some(Dialog::Settings(dialog)) = &mut app.dialog else {
                return;
            };
            for (is_shared, written) in [(false, conf), (true, shared)] {
                if let Some(config) = dialog.config(is_shared).filter(|_| written) {
                    config.mark_saved();
                }
            }
            match result {
                Ok(()) if close => {
                    app.dialog = None;
                    app.status = hint;
                }
                Ok(()) => dialog.status = hint,
                Err(error) => app.error = Some(error),
            }
        });
    }

    fn write(&self, wsl: &Wsl, (conf_written, shared_written): &mut (bool, bool)) -> Result<(), String> {
        if let (Some(name), Some(text)) = (&self.name, &self.conf) {
            wsl.write_conf(name, text)?;
            *conf_written = true;
        }
        if let Some((text, path)) = &self.shared {
            settings::write_shared(Path::new(path), text)?;
            *shared_written = true;
        }
        if !self.restart {
            return Ok(());
        }
        // This one is started in any case.
        let others: Vec<String> = self.keep.iter().filter(|kept| Some(*kept) != self.name.as_ref()).cloned().collect();
        let stopped = match &self.name {
            Some(name) if !self.shut_down => wsl.stop(name),
            _ => wsl.keeping(None, &others, |wsl| wsl.shutdown()),
        };
        // Also when another one did not start again.
        let started = self.name.as_ref().map_or(Ok(()), |name| wsl.start(name));
        stopped.and(started)
    }
}

/// One row per setting: its name and description on the left, the editor on the right.
fn form(ui: &mut Ui, config: &mut Config) {
    let mut group = "";
    for (definition, value) in config.definitions.iter().zip(&mut config.values) {
        if definition.group != group {
            group = definition.group;
            ui.add_space(6.0);
            ui.label(RichText::new(group).font(theme::semibold(15.0)));
        }
        ui.horizontal_top(|ui| {
            let editor_width = 220.0;
            let label = ui
                .vertical(|ui| {
                    ui.set_width(ui.available_width() - editor_width - 16.0);
                    let label = ui.label(definition.label);
                    ui.label(RichText::new(definition.description).size(12.0).color(theme::palette(ui).muted));
                    label.id
                })
                .inner;
            editor(ui, definition, value, editor_width).labelled_by(label);
        });
    }
}

fn editor(ui: &mut Ui, definition: &Definition, value: &mut String, width: f32) -> egui::Response {
    let default = format!("Default ({})", definition.default);
    if !matches!(definition.kind, Kind::Bool | Kind::Choice) {
        let hint = format!("Default: {}", definition.default);
        return ui.add(TextEdit::singleline(value).hint_text(hint).desired_width(width));
    }

    let bools = ["true".to_string(), "false".to_string()];
    let is_bool = definition.kind == Kind::Bool;
    let choices = if is_bool { &bools[..] } else { &definition.choices };
    let name = |choice: &str| match choice.to_ascii_lowercase().as_str() {
        "" => default.clone(),
        "true" if is_bool => "On".into(),
        "false" if is_bool => "Off".into(),
        // A value DevPilot does not know is kept.
        _ => choice.to_string(),
    };
    egui::ComboBox::from_id_salt((definition.section, definition.key))
        .width(width)
        .selected_text(name(value))
        .truncate()
        .show_ui(ui, |ui| {
            for choice in std::iter::once("").chain(choices.iter().map(String::as_str)) {
                if ui.selectable_label(value.eq_ignore_ascii_case(choice), name(choice)).clicked() {
                    *value = choice.into();
                }
            }
        })
        .response
}
