//! The SSH Keys page: the key pairs in the .ssh folder, and ssh-agent.

use std::path::PathBuf;

use eframe::egui::{self, Button, RichText, ScrollArea, TextEdit, Ui};

use super::copies::{field, form};
use super::{App, Dialog, Message, theme, widgets};
use crate::core::format;
use crate::platform;
use crate::ssh::folder;
use crate::ssh::keys::{self, Key, NewKey};

const COLUMNS: [(&str, f32); 6] =
    [("Name", 2.0), ("Type", 1.0), ("Comment", 2.2), ("Fingerprint", 2.8), ("Created", 1.1), ("ssh-agent", 1.0)];

/// Where a public key goes.
const PASTE_IT: &str = "Paste it into GitHub (Settings → SSH and GPG keys) or a server's ~/.ssh/authorized_keys.";

#[derive(Default)]
pub struct KeysPage {
    /// Nothing until they are read.
    keys: Option<Vec<Key>>,
    /// How many keys ssh-agent has; none when it is not running.
    agent: Option<usize>,
    selected: Option<String>,
}

impl KeysPage {
    pub fn count(&self) -> usize {
        self.keys.as_ref().map_or(0, Vec::len)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum KeyAction {
    Copy,
    AddToAgent,
    CreatePublic,
    Show,
    Delete,
}

impl KeyAction {
    const ALL: [(KeyAction, &str); 5] = [
        (KeyAction::Copy, "Copy Public Key"),
        (KeyAction::AddToAgent, "Add to ssh-agent"),
        (KeyAction::CreatePublic, "Create Public Key"),
        (KeyAction::Show, "Show in Explorer"),
        (KeyAction::Delete, "Delete..."),
    ];

    fn can(self, key: &Key, agent: bool) -> bool {
        match self {
            KeyAction::Copy => key.public.is_some(),
            KeyAction::AddToAgent => agent && key.private.is_some() && !key.in_agent,
            KeyAction::CreatePublic => key.public.is_none(),
            KeyAction::Show | KeyAction::Delete => true,
        }
    }

    /// Creating a public key only makes sense where it is missing.
    fn shown(self, key: &Key) -> bool {
        self != KeyAction::CreatePublic || key.public.is_none()
    }
}

impl App {
    pub(super) fn load_keys(&self, ctx: &egui::Context) {
        self.work(ctx, |_| {
            let mut found = keys::find(&folder());
            let agent = keys::in_agent();
            for key in &mut found {
                let info = key.info.as_ref();
                key.in_agent = info.zip(agent.as_ref()).is_some_and(|(info, agent)| agent.contains(&info.fingerprint));
            }
            Message::Then(Box::new(move |app, _| {
                app.keys.keys = Some(found);
                app.keys.agent = agent.map(|agent| agent.len());
            }))
        });
    }

    pub(super) fn generate_key(&mut self) {
        self.dialog = Some(Dialog::NewKey(Box::new(KeyForm::new())));
    }

    pub(super) fn keys_page(&mut self, ui: &mut Ui) {
        let Some(keys) = &self.keys.keys else {
            return widgets::placeholder(ui, "Reading your keys...", "");
        };

        let agent = self.keys.agent;
        let mut chosen = None;
        let mut select = None;
        let (mut generate, mut open_folder, mut enable) = (false, false, false);
        let selected = keys.iter().find(|key| Some(&key.name) == self.keys.selected.as_ref()).or(keys.first());
        ui.horizontal_wrapped(|ui| {
            if let Some(key) = selected {
                for (action, text) in KeyAction::ALL.into_iter().filter(|(action, _)| action.shown(key)) {
                    if ui.add_enabled(action.can(key, agent.is_some()), Button::new(text)).clicked() {
                        chosen = Some((action, key.clone()));
                    }
                }
            }
            generate = widgets::primary_button(ui, "Generate Key...", true).clicked();
            open_folder = ui.button("Open Folder").clicked();
        });
        if let Some(problem) = selected.and_then(Key::problem) {
            ui.colored_label(theme::palette(ui).warning, problem);
        }

        ui.horizontal_wrapped(|ui| {
            let colors = theme::palette(ui);
            widgets::dot(ui, if agent.is_some() { colors.success } else { colors.muted });
            match agent {
                Some(count) => ui
                    .label(format!("ssh-agent is running · {count} key(s) loaded"))
                    .on_hover_text("Keys in the agent are used without typing their passphrase again."),
                None => {
                    enable = ui.button("Turn On ssh-agent").on_hover_text("Asks for administrator rights").clicked();
                    ui.weak("It lets you type each key's passphrase only once per sign-in.")
                }
            }
        });

        if keys.is_empty() {
            let text = format!(
                "Generate one to sign in to servers and GitHub without a password. It is saved in {}.",
                folder().display()
            );
            widgets::placeholder(ui, "No SSH keys yet", &text);
        } else {
            let offset = platform::utc_offset();
            widgets::card(ui, |ui| {
                widgets::table_header(ui, &COLUMNS);
                ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for key in keys {
                        let is_selected = selected.is_some_and(|selected| selected.name == key.name);
                        let row = widgets::table_row(ui, &key.name, &COLUMNS, is_selected, |ui, column| {
                            let colors = theme::palette(ui);
                            let info =
                                |text: fn(&keys::PublicKey) -> &String| key.info.as_ref().map_or("—", |i| text(i));
                            let created = key.created.map_or("—".into(), |time| format::date(time, offset));
                            let text = match column {
                                0 => &key.name,
                                1 => info(|info| &info.kind),
                                2 => info(|info| &info.comment),
                                3 => info(|info| &info.fingerprint),
                                4 => &created,
                                _ if key.in_agent => "Loaded",
                                _ => "—",
                            };
                            let color = match column {
                                0 if key.problem().is_some() => colors.warning,
                                0 => colors.text,
                                5 if key.in_agent => colors.success,
                                _ => colors.secondary,
                            };
                            widgets::text(ui, RichText::new(text).color(color));
                        });
                        if row.clicked() || row.secondary_clicked() {
                            select = Some(key.name.clone());
                        }
                        if row.double_clicked() && key.public.is_some() {
                            chosen = Some((KeyAction::Copy, key.clone()));
                        }
                        row.context_menu(|ui| {
                            for (action, text) in KeyAction::ALL.into_iter().filter(|(action, _)| action.shown(key)) {
                                if ui.add_enabled(action.can(key, agent.is_some()), Button::new(text)).clicked() {
                                    chosen = Some((action, key.clone()));
                                    ui.close();
                                }
                            }
                        });
                    }
                });
            });
        }

        let ctx = ui.ctx().clone();
        if select.is_some() {
            self.keys.selected = select;
        }
        if generate {
            self.generate_key();
        }
        if open_folder {
            let opened = std::fs::create_dir_all(folder()).map_err(|error| error.to_string());
            self.error = opened.and_then(|()| platform::open(&folder().to_string_lossy())).err();
        }
        if enable {
            self.operate(&ctx, "Turning on ssh-agent...", |_| keys::enable_agent(), |app, ctx, ()| app.load_keys(ctx));
        }
        if let Some((action, key)) = chosen {
            self.run_key_action(&ctx, action, key);
        }
    }

    fn run_key_action(&mut self, ctx: &egui::Context, action: KeyAction, key: Key) {
        let private = key.private.clone().unwrap_or_default();
        match action {
            KeyAction::Copy => match std::fs::read_to_string(key.public.unwrap_or_default()) {
                Ok(text) => {
                    ctx.copy_text(text.trim().into());
                    self.status = format!("Copied the public key of {}. {PASTE_IT}", key.name);
                }
                Err(error) => self.error = Some(error.to_string()),
            },
            KeyAction::AddToAgent => self.add_to_agent(ctx, private),
            KeyAction::CreatePublic => self.operate(
                ctx,
                "Creating the public key...",
                move |_| keys::create_public(&private),
                move |app, ctx, ()| {
                    app.status = format!("Created {}.pub.", key.name);
                    app.load_keys(ctx);
                },
            ),
            KeyAction::Show => {
                let file = key.private.or(key.public).unwrap_or_default();
                self.error = platform::show_file(&file).err();
            }
            KeyAction::Delete => {
                let text = "Its files go to the Recycle Bin. Servers and services where this key was added will no longer \
                            accept it from this PC.";
                self.ask(&format!("Delete the key {}?", key.name), text, "Delete Key", move |app, ctx| {
                    let mut files = key.private.iter().chain(&key.public);
                    match files.try_for_each(|file| platform::recycle(file)) {
                        Ok(()) => app.status = format!("Moved {} to the Recycle Bin.", key.name),
                        Err(error) => app.error = Some(error),
                    }
                    app.load_keys(ctx);
                });
            }
        }
    }

    fn add_to_agent(&mut self, ctx: &egui::Context, private: PathBuf) {
        match keys::add_to_agent(&private) {
            Ok(mut window) => {
                self.status = "A terminal window adds the key. It asks for the passphrase, if the key has one.".into();
                self.work(ctx, move |_| {
                    let _ = window.wait();
                    Message::Then(Box::new(|app, ctx| app.load_keys(ctx)))
                });
            }
            Err(error) => self.error = Some(error),
        }
    }
}

pub struct KeyForm {
    rsa: bool,
    name: String,
    comment: String,
    passphrase: String,
    repeated: String,
    add_to_agent: bool,
    error: String,
}

/// id_ed25519, or id_ed25519_2 when that exists already.
fn free_name(rsa: bool) -> String {
    let name = if rsa { "id_rsa" } else { "id_ed25519" };
    let mut names = std::iter::once(name.to_string()).chain((2..).map(|number| format!("{name}_{number}")));
    names.find(|name| !folder().join(name).exists()).unwrap_or_default()
}

impl KeyForm {
    fn new() -> Self {
        Self {
            rsa: false,
            name: free_name(false),
            comment: format!("{}@{}", platform::user_name(), platform::computer_name()).to_lowercase(),
            passphrase: String::new(),
            repeated: String::new(),
            add_to_agent: false,
            error: String::new(),
        }
    }

    pub fn show(mut self: Box<Self>, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let error = std::mem::take(&mut self.error);
        let answer = form(ctx, "Generate an SSH key", "Generate", &error, |ui| self.fields(ui));
        self.error = error;
        match answer {
            None => return Some(Dialog::NewKey(self)),
            Some(false) => return None,
            Some(true) => {}
        }

        let name = self.name.trim().to_string();
        let key = NewKey {
            path: folder().join(&name),
            rsa: self.rsa,
            comment: self.comment.trim().into(),
            passphrase: std::mem::take(&mut self.passphrase),
        };
        let checked = key.check(&name, &self.repeated).and_then(|()| match &app.busy {
            Some(busy) => Err(format!("DevPilot is still working: {busy} Please try again when it is done.")),
            None => Ok(()),
        });
        if let Err(error) = checked {
            self.error = error;
            self.passphrase = key.passphrase;
            return Some(Dialog::NewKey(self));
        }

        let private = key.path.clone();
        let add_to_agent = self.add_to_agent;
        app.operate(
            ctx,
            "Generating the key...",
            move |_| key.generate(),
            move |app, ctx, public| {
                ctx.copy_text(public);
                app.status = format!("Created {name}. Its public key is on the clipboard. {PASTE_IT}");
                app.load_keys(ctx);
                if add_to_agent && app.keys.agent.is_some() {
                    app.add_to_agent(ctx, private);
                } else if add_to_agent {
                    app.status += " Turn on ssh-agent to add the key to it.";
                }
            },
        );
        None
    }

    fn fields(&mut self, ui: &mut Ui) {
        let before = self.rsa;
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.rsa, false, "Ed25519 (recommended)");
            ui.radio_value(&mut self.rsa, true, "RSA 4096 (for old servers)");
        });
        if self.rsa != before {
            self.name = free_name(self.rsa);
        }
        field(ui, "File name", &mut self.name);
        ui.weak(format!("Saved in {}. ssh uses id_ed25519 and id_rsa automatically.", folder().display()));
        field(ui, "Comment", &mut self.comment);
        ui.weak("Shown next to the key on servers and on GitHub.");
        for (label, text) in
            [("Passphrase (recommended)", &mut self.passphrase), ("Passphrase again", &mut self.repeated)]
        {
            let label = ui.label(label);
            let input = TextEdit::singleline(text).password(true).desired_width(f32::INFINITY);
            ui.add(input).labelled_by(label.id);
        }
        ui.weak("Protects the key if someone copies the file. With ssh-agent you type it only once per sign-in.");
        ui.checkbox(&mut self.add_to_agent, "Add the key to ssh-agent afterwards");
    }
}

/// Reads the public keys on this PC: each name with its text.
pub(super) fn public_keys() -> Vec<(String, String)> {
    let read = |key: Key| Some((key.name, std::fs::read_to_string(key.public?).ok()?));
    keys::find(&folder()).into_iter().filter_map(read).collect()
}
