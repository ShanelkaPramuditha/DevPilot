//! The SSH page: the hosts in the SSH config file, with connect, test and edit.

use std::path::{Path, PathBuf};

use eframe::egui::{self, ScrollArea, TextEdit, Ui};

use super::copies::{browse_field, field, form};
use super::widgets::{Badge, Item};
use super::{App, Dialog, Message, icons, widgets};
use crate::platform::{self, Pick};
use crate::ssh::config::{Document, Edit, FORWARD_AGENT, HOST_NAME, Host, IDENTITY_FILE, PORT, PROXY_JUMP, USER};
use crate::ssh::{self, client};

/// "" is ssh's own default.
const FORWARD: [(&str, &str); 3] = [("", "Default (no)"), ("yes", "Yes"), ("no", "No")];

#[derive(Default)]
pub struct SshPage {
    /// Nothing when the file does not exist.
    hosts: Option<Result<Vec<Host>, String>>,
    includes: Vec<String>,
    search: String,
    /// Its position and names. Both, because names can repeat and positions move.
    selected: Option<(usize, String)>,
    /// The hosts whose connection is being tested.
    testing: Vec<String>,
}

impl SshPage {
    /// What to show while a connection is tested.
    pub fn testing(&self) -> Option<String> {
        self.testing.last().map(|alias| format!("Testing the connection to {alias}..."))
    }

    pub fn hosts(&self) -> &[Host] {
        self.hosts.as_ref().and_then(|hosts| hosts.as_ref().ok()).map_or(&[], Vec::as_slice)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum HostAction {
    Connect,
    Test,
    Copy,
    Edit,
    Duplicate,
    Delete,
}

impl HostAction {
    const ALL: [(HostAction, &'static str, &'static str); 6] = [
        (HostAction::Connect, icons::CONNECT, "Connect"),
        (HostAction::Test, icons::CHECK, "Test Connection"),
        (HostAction::Copy, icons::COPY, "Copy Command"),
        (HostAction::Edit, icons::EDIT, "Edit..."),
        (HostAction::Duplicate, icons::PLUS, "Duplicate..."),
        (HostAction::Delete, icons::TRASH, "Delete..."),
    ];

    fn can(self, host: &Host) -> bool {
        match self {
            HostAction::Connect | HostAction::Test => host.alias().is_some() && client().is_some(),
            HostAction::Copy => host.alias().is_some(),
            // The conditions of a Match block are edited in the file itself.
            HostAction::Edit | HostAction::Duplicate => !host.is_match,
            HostAction::Delete => true,
        }
    }
}

/// What can be done with the config file.
enum FileChoice {
    Edit,
    Other,
    Default,
}

fn menu(ui: &mut Ui, host: &Host, chosen: &mut Option<(HostAction, Host)>) {
    for (action, icon, text) in HostAction::ALL {
        if widgets::menu_item(ui, icon, text, action.can(host)) {
            *chosen = Some((action, host.clone()));
        }
    }
}

/// "dev@10.0.0.1:2222 · key ~/.ssh/work · through bastion"
fn describe(host: &Host) -> String {
    let mut text = match (host.value(USER), host.value(HOST_NAME)) {
        ("", address) => address.to_string(),
        (user, "") => format!("as {user}"),
        (user, address) => format!("{user}@{address}"),
    };
    if !host.value(PORT).is_empty() {
        text += &format!(":{}", host.value(PORT));
    }
    let mut parts = vec![text];
    for (keyword, word) in [(IDENTITY_FILE, "key"), (PROXY_JUMP, "through")] {
        if !host.value(keyword).is_empty() {
            parts.push(format!("{word} {}", host.value(keyword)));
        }
    }
    if !host.other.is_empty() {
        parts.push(format!("{} more option{}", host.other.len(), if host.other.len() == 1 { "" } else { "s" }));
    }
    parts.retain(|part| !part.is_empty());
    parts.join(" · ")
}

impl App {
    fn ssh_config(&self) -> PathBuf {
        self.settings.ssh_config.clone().unwrap_or_else(ssh::default_config)
    }

    /// Reads the file again; it may have been edited elsewhere.
    pub(super) fn load_ssh(&mut self) {
        let path = self.ssh_config();
        let document = path.exists().then(|| ssh::load(&path));
        self.ssh.includes = document.as_ref().and_then(|d| d.as_ref().ok()).map(Document::includes).unwrap_or_default();
        self.ssh.hosts = document.map(|document| document.map(|document| document.hosts()));
    }

    /// Connects to a host of the config file, from the command palette.
    pub(super) fn connect_ssh(&mut self, ctx: &egui::Context, alias: &str) {
        let opened = ssh::connect(alias, &self.ssh_config());
        if opened.is_ok() {
            self.status = format!("Opened an SSH session to {alias} in a new window.");
        }
        self.opened(ctx, "Connect", opened);
    }

    pub(super) fn add_host(&mut self) {
        self.dialog = Some(Dialog::SshHost(Box::new(HostForm::new("Add Host".into(), Target::New, Edit::default()))));
    }

    pub(super) fn ssh_page(&mut self, ui: &mut Ui) {
        let mut file = None;
        if !matches!(self.ssh.hosts, Some(Ok(_))) {
            self.file_menu(ui, &mut file);
            if let Some(file) = file {
                return self.choose_file(ui.ctx(), file);
            }
        }

        let hosts = match &self.ssh.hosts {
            Some(Ok(hosts)) => hosts,
            Some(Err(error)) => {
                return widgets::placeholder(ui, icons::WARNING, "The SSH config file could not be read", error);
            }
            None => {
                let path = self.ssh_config();
                let text = format!("DevPilot looked for {}. Create it, or choose the file you use.", path.display());
                widgets::placeholder(ui, icons::WINDOW, "There is no SSH config file here yet", &text);
                let create = ui.vertical_centered(|ui| {
                    widgets::primary_button(ui, icons::PLUS, "Create File", "", true).clicked()
                });
                if create.inner {
                    let empty = Document::parse("# SSH client configuration. Hosts are added below.\n");
                    match ssh::save(&path, &empty) {
                        Ok(()) => self.status = format!("Created {}.", path.display()),
                        Err(error) => self.error = Some(error),
                    }
                    self.load_ssh();
                }
                return;
            }
        };

        let mut chosen = None;
        let mut add = false;
        let mut search = self.ssh.search.clone();
        widgets::toolbar(
            ui,
            |ui| drop(ui.add(TextEdit::singleline(&mut search).hint_text("Search hosts").desired_width(260.0))),
            |ui| {
                add = widgets::primary_button(ui, icons::PLUS, "Add Host...", "", true).clicked();
                self.file_menu(ui, &mut file);
            },
        );
        if !self.ssh.includes.is_empty() {
            let files = self.ssh.includes.join(", ");
            ui.weak(format!("Your config file also includes {files}. Those hosts work, but are not listed here."));
        }

        let mut select = None;
        if hosts.is_empty() {
            let text =
                "Add a host to connect with a short name, like ssh web, instead of typing addresses and options.";
            widgets::placeholder(ui, icons::WINDOW, "No hosts yet", text);
        } else {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let shown: Vec<_> = hosts.iter().filter(|host| host.matches(&search)).collect();
                if shown.is_empty() {
                    widgets::placeholder(ui, icons::SEARCH, "No host matches your search", "");
                }
                for host in shown {
                    let title = host.title();
                    let is_this = |(block, names): &(usize, String)| *block == host.block && *names == host.patterns;
                    let item = Item {
                        label: &title,
                        selected: self.ssh.selected.as_ref().is_some_and(is_this),
                        badge: Badge::Icon(if host.alias().is_some() { icons::WINDOW } else { icons::GEAR }),
                        title: &title,
                        chips: &[],
                        detail: &describe(host),
                    };
                    let row = widgets::item(ui, &item, |ui| {
                        widgets::more_menu(ui, &format!("More actions for {title}"), |ui| {
                            menu(ui, host, &mut chosen);
                        });
                        if host.alias().is_some() {
                            let enabled = HostAction::Connect.can(host);
                            let name = format!("Connect to {title}");
                            if widgets::primary_button(ui, icons::CONNECT, "Connect", &name, enabled).clicked() {
                                chosen = Some((HostAction::Connect, host.clone()));
                            }
                        }
                    });
                    if row.clicked() || row.secondary_clicked() {
                        select = Some((host.block, host.patterns.clone()));
                    }
                    if row.double_clicked() && HostAction::Connect.can(host) {
                        chosen = Some((HostAction::Connect, host.clone()));
                    }
                    row.context_menu(|ui| menu(ui, host, &mut chosen));
                }
            });
        }

        self.ssh.search = search;
        if select.is_some() {
            self.ssh.selected = select;
        }
        if add {
            self.add_host();
        }
        if let Some(file) = file {
            self.choose_file(ui.ctx(), file);
        }
        if let Some((action, host)) = chosen {
            self.run_host_action(ui.ctx(), action, host);
        }
    }

    /// Which file is shown, and choosing another one.
    fn file_menu(&self, ui: &mut Ui, choice: &mut Option<FileChoice>) {
        let path = self.ssh_config();
        let is_default = self.settings.ssh_config.is_none();
        ui.menu_button("Config File", |ui| {
            ui.weak(format!("{}{}", path.display(), if is_default { "" } else { " (used with ssh -F)" }));
            ui.separator();
            if widgets::menu_item(ui, icons::EDIT, "Open in Editor", path.exists()) {
                *choice = Some(FileChoice::Edit);
            }
            if widgets::menu_item(ui, icons::FOLDER, "Choose File...", true) {
                *choice = Some(FileChoice::Other);
            }
            if !is_default && widgets::menu_item(ui, icons::REFRESH, "Use Default File", true) {
                *choice = Some(FileChoice::Default);
            }
        });
    }

    fn choose_file(&mut self, ctx: &egui::Context, choice: FileChoice) {
        match choice {
            FileChoice::Edit => match platform::edit_file(&self.ssh_config()) {
                Ok(()) => self.status = "Opened in the editor. Click Refresh after saving changes there.".into(),
                Err(error) => self.error = Some(error),
            },
            FileChoice::Other => {
                self.pick(ctx, Pick::Open(platform::ANY_FILE), "Choose your SSH config file", |app, file| {
                    app.use_ssh_config(Some(file));
                });
            }
            FileChoice::Default => self.use_ssh_config(None),
        }
    }

    fn use_ssh_config(&mut self, path: Option<PathBuf>) {
        self.settings.ssh_config = path.filter(|path| *path != ssh::default_config());
        self.save_settings();
        self.load_ssh();
    }

    fn run_host_action(&mut self, ctx: &egui::Context, action: HostAction, host: Host) {
        let path = self.ssh_config();
        let alias = host.alias().unwrap_or_default().to_string();
        match action {
            HostAction::Connect => self.connect_ssh(ctx, &alias),
            HostAction::Copy => {
                let command = ssh::command(&alias, &path);
                self.status = format!("Copied: {command}");
                ctx.copy_text(command);
            }
            HostAction::Test => {
                self.status.clear();
                self.ssh.testing.push(alias.clone());
                self.work(ctx, move |_| {
                    let result = ssh::test(&alias, &path);
                    Message::Then(Box::new(move |app, _| app.show_test(&alias, result)))
                });
            }
            HostAction::Edit => {
                let form =
                    HostForm::new(format!("Edit {}", host.patterns), Target::Change(host.clone()), Edit::of(&host));
                self.dialog = Some(Dialog::SshHost(Box::new(form)));
            }
            HostAction::Duplicate => {
                let name = host.alias().unwrap_or(&host.patterns);
                let copy = Edit { patterns: format!("{name}-copy"), ..Edit::of(&host) };
                let form = HostForm::new(format!("Duplicate {}", host.patterns), Target::CopyOf(host), copy);
                self.dialog = Some(Dialog::SshHost(Box::new(form)));
            }
            HostAction::Delete => {
                let text = "Its options and the comment lines directly above it are removed. The previous version of the \
                            file is kept.";
                let title = format!("Delete {} from the SSH config?", host.title());
                self.ask(&title, text, "Delete Host", move |app, _| {
                    let done = format!("Deleted {}.", host.patterns);
                    let result = app.change_ssh(&done, |document| {
                        document.remove(document.find(&host)?);
                        Ok(())
                    });
                    app.error = result.err();
                });
            }
        }
    }

    fn show_test(&mut self, alias: &str, result: Result<(), String>) {
        if let Some(index) = self.ssh.testing.iter().position(|testing| testing == alias) {
            self.ssh.testing.remove(index);
        }
        let Err(error) = result else {
            self.status = format!("{alias}: connected and logged in.");
            return;
        };
        self.error = Some(format!(
            "Could not log in to {alias} without a prompt:\n\n{error}\n\nThe test only uses your keys and ssh-agent, so \
             hosts that ask for a password, or that you have never connected to, fail here. Use Connect to answer those \
             prompts."
        ));
    }

    /// Changes the file as it is on disk now and shows it again.
    fn change_ssh(
        &mut self,
        done: &str,
        change: impl FnOnce(&mut Document) -> Result<(), String>,
    ) -> Result<(), String> {
        let path = self.ssh_config();
        let result = ssh::load(&path).and_then(|mut document| {
            change(&mut document)?;
            ssh::save(&path, &document)
        });
        self.load_ssh();
        result?;
        let backup = ssh::backup(&path);
        self.status = match backup.file_name().filter(|_| backup.exists()) {
            Some(name) => format!("{done} The previous version is kept as {}.", name.to_string_lossy()),
            None => done.into(),
        };
        Ok(())
    }
}

/// What saving the form does.
enum Target {
    New,
    Change(Host),
    /// Adds a host with the other options of this one too.
    CopyOf(Host),
}

pub struct HostForm {
    title: String,
    target: Target,
    edit: Edit,
    error: String,
}

impl HostForm {
    fn new(title: String, target: Target, edit: Edit) -> Self {
        Self { title, target, edit, error: String::new() }
    }

    pub fn show(mut self: Box<Self>, app: &mut App, ctx: &egui::Context) -> Option<Dialog> {
        let (title, error) = (self.title.clone(), std::mem::take(&mut self.error));
        let answer = form(ctx, &title, "Save", &error, |ui| self.fields(ui, app));
        self.error = error;
        match answer {
            None => return Some(Dialog::SshHost(self)),
            Some(false) => return None,
            Some(true) => {}
        }

        let changed = if let Target::Change(host) = &self.target { Some(host.block) } else { None };
        let others = app.ssh.hosts().iter().filter(|other| !other.is_match && changed != Some(other.block));
        let others: Vec<&str> = others.flat_map(|host| host.patterns.split_whitespace()).collect();
        let saved = self.edit.check(&others).and_then(|()| {
            let name = self.edit.patterns.trim();
            let done = if changed.is_some() { format!("Saved {name}.") } else { format!("Added {name}.") };
            app.change_ssh(&done, |document| {
                match &self.target {
                    Target::Change(host) => document.update(document.find(host)?, &self.edit),
                    Target::CopyOf(host) => document.duplicate(document.find(host)?, &self.edit),
                    Target::New => document.add(&self.edit),
                }
                Ok(())
            })
        });
        match saved {
            Ok(()) => None,
            Err(error) => {
                self.error = error;
                Some(Dialog::SshHost(self))
            }
        }
    }

    fn fields(&mut self, ui: &mut Ui, app: &mut App) {
        let values = &mut self.edit.values;
        field(ui, "Host", &mut self.edit.patterns);
        ui.weak("The name you connect with, as in ssh web-server. Separate several names or patterns with spaces.");
        ui.columns(2, |columns| {
            field(&mut columns[0], "Address (HostName)", &mut values[HOST_NAME]);
            field(&mut columns[1], "Port, usually empty (22)", &mut values[PORT]);
            field(&mut columns[0], "User", &mut values[USER]);
            field(&mut columns[1], "Jump host (ProxyJump)", &mut values[PROXY_JUMP]);
        });
        if browse_field(ui, "Key file (IdentityFile)", &mut values[IDENTITY_FILE]) {
            app.pick(ui.ctx(), Pick::Open(platform::ANY_FILE), "Choose the private key", |app, file| {
                if let Some(Dialog::SshHost(form)) = &mut app.dialog {
                    form.edit.values[IDENTITY_FILE] = short_path(&file);
                }
            });
        }
        ui.weak("Leave empty to use your default keys or ssh-agent.");

        let forward = &mut values[FORWARD_AGENT];
        let shown = FORWARD.iter().find(|(value, _)| value.eq_ignore_ascii_case(forward)).map(|(_, text)| *text);
        ui.horizontal(|ui| {
            let label = ui.label("Forward SSH agent (ForwardAgent)");
            let choice =
                egui::ComboBox::from_id_salt("forward").selected_text(shown.unwrap_or(forward.as_str()).to_string());
            let choice = choice.show_ui(ui, |ui| {
                for (value, text) in FORWARD {
                    ui.selectable_value(forward, value.into(), text);
                }
            });
            choice.response.labelled_by(label.id);
        });
        ui.weak("Only turn this on for servers you trust: they can use your keys while you are connected.");

        let other = match &self.target {
            Target::Change(host) | Target::CopyOf(host) => host.other.as_slice(),
            Target::New => &[],
        };
        if !other.is_empty() {
            ui.label("Other options in this host, kept as they are:");
            ScrollArea::vertical().max_height(90.0).show(ui, |ui| {
                for (keyword, value) in other {
                    ui.monospace(format!("{keyword} {value}"));
                }
            });
        }
    }
}

/// A key in the .ssh folder is written as ~/.ssh/<name>, as ssh-keygen suggests.
fn short_path(file: &Path) -> String {
    match file.strip_prefix(ssh::folder()) {
        Ok(inside) => format!("~/.ssh/{}", inside.to_string_lossy().replace('\\', "/")),
        Err(_) => file.to_string_lossy().into_owned(),
    }
}
