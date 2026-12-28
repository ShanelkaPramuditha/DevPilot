//! The SSH page: the hosts in the SSH config file, with connect, test and edit.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Button, RichText, ScrollArea, TextEdit, Ui};

use super::copies::{browse_field, field, form};
use super::{App, Dialog, Message, theme, widgets};
use crate::platform::{self, Pick};
use crate::ssh::config::{Document, Edit, FORWARD_AGENT, HOST_NAME, Host, IDENTITY_FILE, PORT, PROXY_JUMP, USER};
use crate::ssh::{self, client};

const COLUMNS: [(&str, f32); 6] =
    [("Host", 2.4), ("Address", 2.4), ("User", 1.2), ("Port", 0.7), ("Key file", 2.2), ("Jump host", 1.2)];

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
}

impl SshPage {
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
    const ALL: [(HostAction, &str); 6] = [
        (HostAction::Connect, "Connect"),
        (HostAction::Test, "Test Connection"),
        (HostAction::Copy, "Copy Command"),
        (HostAction::Edit, "Edit..."),
        (HostAction::Duplicate, "Duplicate..."),
        (HostAction::Delete, "Delete..."),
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
        self.dialog = Some(Dialog::SshHost(Box::new(HostForm::new("Add Host".into(), None, Edit::default()))));
    }

    pub(super) fn ssh_page(&mut self, ui: &mut Ui) {
        self.config_file(ui);

        let hosts = match &self.ssh.hosts {
            Some(Ok(hosts)) => hosts,
            Some(Err(error)) => return widgets::placeholder(ui, "The SSH config file could not be read", error),
            None => {
                let path = self.ssh_config();
                let text = format!("DevPilot looked for {}. Create it, or choose the file you use.", path.display());
                widgets::placeholder(ui, "There is no SSH config file here yet", &text);
                let create = ui.vertical_centered(|ui| widgets::primary_button(ui, "Create File", true).clicked());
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
        let selected = self.ssh.selected.as_ref().and_then(|(block, names)| {
            let mut same = hosts.iter().filter(|host| host.patterns == *names);
            same.clone().find(|host| host.block == *block).or(same.next())
        });
        let selected = selected.or(hosts.first());
        ui.horizontal_wrapped(|ui| {
            for (action, text) in HostAction::ALL.into_iter().filter(|_| selected.is_some()) {
                let enabled = selected.is_some_and(|host| action.can(host));
                let clicked = match action {
                    HostAction::Connect => widgets::primary_button(ui, text, enabled).clicked(),
                    _ => ui.add_enabled(enabled, Button::new(text)).clicked(),
                };
                if clicked {
                    chosen = selected.map(|host| (action, host.clone()));
                }
            }
            add = ui.button("Add Host...").clicked();
            ui.add(TextEdit::singleline(&mut search).hint_text("Search hosts").desired_width(180.0));
        });

        let mut select = None;
        if hosts.is_empty() {
            let text =
                "Add a host to connect with a short name, like ssh web, instead of typing addresses and options.";
            widgets::placeholder(ui, "No hosts yet", text);
        } else {
            widgets::card(ui, |ui| {
                widgets::table_header(ui, &COLUMNS);
                ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let shown: Vec<_> = hosts.iter().filter(|host| host.matches(&search)).collect();
                    if shown.is_empty() {
                        ui.weak("No host matches your search.");
                    }
                    for host in shown {
                        let is_selected = selected.is_some_and(|selected| selected.block == host.block);
                        let title = host.title();
                        let row = widgets::table_row(ui, &title, &COLUMNS, is_selected, |ui, column| {
                            let keyword = [HOST_NAME, HOST_NAME, USER, PORT, IDENTITY_FILE, PROXY_JUMP][column];
                            let secondary = theme::palette(ui).secondary;
                            match (column, host.value(keyword)) {
                                (0, _) => widgets::text(ui, &title),
                                (_, "") => widgets::text(ui, RichText::new("—").color(secondary)),
                                (_, value) => widgets::text(ui, RichText::new(value).color(secondary)),
                            }
                        });
                        if row.clicked() || row.secondary_clicked() {
                            select = Some((host.block, host.patterns.clone()));
                        }
                        if row.double_clicked() && HostAction::Connect.can(host) {
                            chosen = Some((HostAction::Connect, host.clone()));
                        }
                        row.context_menu(|ui| {
                            for (action, text) in HostAction::ALL {
                                if ui.add_enabled(action.can(host), Button::new(text)).clicked() {
                                    chosen = Some((action, host.clone()));
                                    ui.close();
                                }
                            }
                        });
                    }
                });
            });
        }

        self.ssh.search = search;
        if select.is_some() {
            self.ssh.selected = select;
        }
        if add {
            self.add_host();
        }
        if let Some((action, host)) = chosen {
            self.run_host_action(ui.ctx(), action, host);
        }
    }

    /// Which file is shown, and choosing another one.
    fn config_file(&mut self, ui: &mut Ui) {
        let path = self.ssh_config();
        let is_default = self.settings.ssh_config.is_none();
        ui.horizontal_wrapped(|ui| {
            let mut hint =
                if is_default { path.display().to_string() } else { format!("{} (used with ssh -F)", path.display()) };
            if !self.ssh.includes.is_empty() {
                hint += &format!(" · also includes {} (not listed here)", self.ssh.includes.join(", "));
            }
            ui.weak(hint);
            if ui.add_enabled(path.exists(), Button::new("Open in Editor")).clicked() {
                match platform::edit_file(&path) {
                    Ok(()) => self.status = "Opened in the editor. Click Refresh after saving changes there.".into(),
                    Err(error) => self.error = Some(error),
                }
            }
            if ui.button("Choose File...").clicked() {
                self.pick(ui.ctx(), Pick::Open(platform::ANY_FILE), "Choose your SSH config file", |app, file| {
                    app.use_ssh_config(Some(file));
                });
            }
            if !is_default && ui.button("Use Default File").clicked() {
                self.use_ssh_config(None);
            }
        });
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
                self.status = format!("Testing the connection to {alias}...");
                self.work(ctx, move |_| {
                    let result = ssh::test(&alias, &path);
                    Message::Then(Box::new(move |app, _| app.show_test(&alias, result)))
                });
            }
            HostAction::Edit => {
                let form = HostForm::new(format!("Edit {}", host.patterns), Some(host.clone()), Edit::of(&host));
                self.dialog = Some(Dialog::SshHost(Box::new(form)));
            }
            HostAction::Duplicate => {
                let name = host.alias().unwrap_or(&host.patterns);
                let copy = Edit { patterns: format!("{name}-copy"), ..Edit::of(&host) };
                let form = HostForm::new(format!("Duplicate {}", host.patterns), None, copy);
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
        let Err(error) = result else {
            self.status = format!("{alias}: connected and logged in.");
            return;
        };
        self.status = format!("{alias}: the test failed.");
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

pub struct HostForm {
    title: String,
    /// The host to change; none adds a new one.
    host: Option<Host>,
    edit: Edit,
    error: String,
}

impl HostForm {
    fn new(title: String, host: Option<Host>, edit: Edit) -> Self {
        Self { title, host, edit, error: String::new() }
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

        let others = app
            .ssh
            .hosts()
            .iter()
            .filter(|other| !other.is_match && self.host.as_ref().is_none_or(|host| host.block != other.block));
        let others: Vec<&str> = others.flat_map(|host| host.patterns.split_whitespace()).collect();
        let saved = self.edit.check(&others).and_then(|()| {
            let name = self.edit.patterns.trim();
            let done = if self.host.is_some() { format!("Saved {name}.") } else { format!("Added {name}.") };
            app.change_ssh(&done, |document| {
                match &self.host {
                    Some(host) => document.update(document.find(host)?, &self.edit),
                    None => document.add(&self.edit),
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

        let other = self.host.as_ref().map(|host| host.other.as_slice()).unwrap_or_default();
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
