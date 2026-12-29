//! The SSH Keys page: the key pairs in the .ssh folder, and ssh-agent.

use std::path::PathBuf;

use eframe::egui::{self, ScrollArea, TextEdit, Ui};

use super::copies::{field, form};
use super::widgets::{Badge, Item};
use super::{App, Dialog, Message, icons, theme, widgets};
use crate::core::format;
use crate::platform;
use crate::ssh::folder;
use crate::ssh::keys::{self, Key, NewKey};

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
    const ALL: [(KeyAction, &'static str, &'static str); 5] = [
        (KeyAction::Copy, icons::COPY, "Copy Public Key"),
        (KeyAction::AddToAgent, icons::SHIELD, "Add to ssh-agent"),
        (KeyAction::CreatePublic, icons::PLUS, "Create Public Key"),
        (KeyAction::Show, icons::SHOW, "Show in Explorer"),
        (KeyAction::Delete, icons::TRASH, "Delete..."),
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
            return widgets::placeholder(ui, "", "Reading your keys...", "");
        };

        let agent = self.keys.agent;
        let idle = self.busy.is_none();
        let mut chosen = None;
        let mut select = None;
        let (mut generate, mut open_folder, mut enable) = (false, false, false);
        let (title, text) = match agent {
            Some(0) => ("ssh-agent is on", "No keys are loaded. Add one to type its passphrase only once.".to_string()),
            Some(count) => ("ssh-agent is on", format!("{count} loaded. You type their passphrases only once.")),
            None => ("ssh-agent is off", "Turned on, it lets you type a passphrase only once per sign-in.".into()),
        };
        widgets::toolbar(
            ui,
            |ui| {
                let colors = theme::palette(ui);
                widgets::dot(ui, if agent.is_some() { colors.success } else { colors.muted });
                ui.label(title).on_hover_text(&text);
                if agent.is_none() {
                    let button = widgets::icon_button(ui, icons::POWER, "Turn On", "Turn On ssh-agent", idle);
                    enable = button.on_hover_text(format!("{text} Asks for administrator rights.")).clicked();
                }
            },
            |ui| {
                generate = widgets::primary_button(ui, icons::PLUS, "Generate Key...", "", true).clicked();
                open_folder = widgets::icon_button(ui, icons::FOLDER, "Open Folder", "", true).clicked();
            },
        );

        if keys.is_empty() {
            let text = format!(
                "Generate one to sign in to servers and GitHub without a password. It is saved in {}.",
                folder().display()
            );
            widgets::placeholder(ui, icons::KEY, "No SSH keys yet", &text);
        } else {
            let offset = platform::utc_offset();
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for key in keys {
                    let colors = theme::palette(ui);
                    let mut chips = Vec::new();
                    if let Some(info) = &key.info {
                        chips.push((info.kind.as_str(), colors.muted));
                    }
                    if key.in_agent {
                        chips.push(("In ssh-agent", colors.success));
                    }
                    if key.problem().is_some() {
                        chips.push(("Incomplete", colors.warning));
                    }
                    let mut detail: Vec<String> = key.problem().map(String::from).into_iter().collect();
                    detail.extend(key.info.as_ref().map(|info| info.comment.clone()));
                    detail.extend(key.created.map(|time| format!("created {}", format::date(time, offset))));
                    detail.extend(key.info.as_ref().map(|info| info.fingerprint.clone()));
                    detail.retain(|text| !text.is_empty());
                    let item = Item {
                        label: &key.name,
                        selected: self.keys.selected.as_ref() == Some(&key.name),
                        badge: Badge::Icon(icons::KEY),
                        title: &key.name,
                        chips: &chips,
                        detail: &detail.join(" · "),
                    };
                    let mut menu = |ui: &mut Ui| {
                        for (action, icon, text) in KeyAction::ALL.into_iter().filter(|(action, ..)| action.shown(key))
                        {
                            // Making a public key waits for other work.
                            let enabled =
                                action.can(key, agent.is_some()) && (idle || action != KeyAction::CreatePublic);
                            if widgets::menu_item(ui, icon, text, enabled) {
                                chosen = Some((action, key.clone()));
                            }
                        }
                    };
                    let mut copy = false;
                    let row = widgets::item(ui, &item, |ui| {
                        widgets::more_menu(ui, &format!("More actions for {}", key.name), &mut menu);
                        let name = format!("Copy Public Key of {}", key.name);
                        if key.public.is_some() {
                            copy = widgets::icon_button(ui, icons::COPY, "Copy Public Key", &name, true).clicked();
                        }
                    });
                    row.context_menu(menu);
                    if copy || (row.double_clicked() && key.public.is_some()) {
                        chosen = Some((KeyAction::Copy, key.clone()));
                    }
                    if row.clicked() || row.secondary_clicked() {
                        select = Some(key.name.clone());
                    }
                }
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
