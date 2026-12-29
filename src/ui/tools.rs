//! The Dev Tools page: what is installed on Windows or in a distribution, and changing that.

use eframe::egui::{self, ScrollArea, Ui};

use super::console::Console;
use super::widgets::{Badge, Item};
use super::{App, Message, icons, theme, widgets};
use crate::platform;
use crate::tools::{Change, Status, linux, winget};

fn icon(id: &str) -> &'static str {
    match id {
        "git" | "gh" => icons::CODE,
        "docker" | "node" => icons::CUBE,
        "vscode" => icons::EDIT,
        "terminal" | "pwsh" => icons::TERMINAL,
        _ => icons::WRENCH,
    }
}

#[derive(Default)]
pub struct ToolsPage {
    /// The distribution, or none for Windows.
    target: Option<String>,
    /// Nothing until it is read.
    rows: Option<Result<Vec<Status>, String>>,
    /// How the target installs things.
    hint: String,
    info: Option<linux::Info>,
    loading: bool,
    /// The id of the selected tool.
    selected: Option<&'static str>,
    console: Console,
}

impl ToolsPage {
    pub fn needs_loading(&self) -> bool {
        self.rows.is_none() && !self.console.is_running()
    }

    pub fn is_working(&self) -> bool {
        self.console.is_running()
    }

    /// The tools with a newer version.
    pub fn updates(&self) -> usize {
        let rows = self.rows.iter().flatten().flatten();
        rows.filter(|row| row.update.is_some()).count()
    }
}

fn read(wsl: &crate::wsl::Wsl, target: Option<&str>) -> Result<(String, Option<linux::Info>, Vec<Status>), String> {
    let Some(distro) = target else {
        let hint = "Installs with winget, the Windows Package Manager. Some installers ask for admin rights.";
        return Ok((hint.into(), None, winget::status()?));
    };

    let (info, rows) = linux::status(wsl, distro)?;
    let hint = if info.manager == "none" {
        format!("{} · no supported package manager", info.os)
    } else {
        let systemd = if info.systemd { " · systemd" } else { "" };
        format!("{} · installs with {} as root{systemd}", info.os, info.manager.trim_end_matches("-get"))
    };
    Ok((hint, Some(info), rows))
}

impl App {
    pub(super) fn load_tools(&mut self, ctx: &egui::Context) {
        if self.tools.loading || self.tools.console.is_running() {
            return;
        }

        self.tools.loading = true;
        let target = self.tools.target.clone();
        self.work(ctx, move |wsl| {
            let result = read(wsl, target.as_deref());
            Message::Then(Box::new(move |app, ctx| {
                let page = &mut app.tools;
                page.loading = false;
                if page.target != target {
                    // Another target was chosen meanwhile.
                    return app.load_tools(ctx);
                }
                page.rows = Some(result.map(|(hint, info, rows)| {
                    (page.hint, page.info) = (hint, info);
                    rows
                }));
            }))
        });
    }

    pub(super) fn tools_page(&mut self, ui: &mut Ui) {
        self.tools.console.show(ui);

        let idle = !self.tools.loading && !self.tools.console.is_running();
        let mut target = self.tools.target.clone();
        ui.horizontal_wrapped(|ui| {
            ui.label("Install on");
            let name = |target: &Option<String>| target.clone().unwrap_or("Windows (winget)".into());
            ui.add_enabled_ui(!self.tools.console.is_running(), |ui| {
                egui::ComboBox::from_id_salt("target").width(200.0).selected_text(name(&target)).show_ui(ui, |ui| {
                    for choice in std::iter::once(None).chain(self.own_distros().map(|d| Some(d.name.clone()))) {
                        let text = name(&choice);
                        ui.selectable_value(&mut target, choice, text);
                    }
                });
            });
            ui.weak(&self.tools.hint);
        });
        ui.add_space(4.0);
        if target != self.tools.target {
            self.tools.target = target;
            (self.tools.rows, self.tools.info) = (None, None);
            self.tools.hint.clear();
            self.load_tools(ui.ctx());
        }

        let rows = match &self.tools.rows {
            Some(Ok(rows)) => rows,
            Some(Err(error)) => {
                return widgets::placeholder(ui, icons::WARNING, "The installed tools could not be read", error);
            }
            None => {
                let text = match &self.tools.target {
                    None => "Asking winget...".into(),
                    Some(distro) => format!("Asking {distro}. This starts the distribution."),
                };
                return widgets::placeholder(ui, "", "Checking installed tools...", &text);
            }
        };

        let mut change = None;
        let mut select = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for row in rows {
                let colors = theme::palette(ui);
                let state = match row {
                    Status { supported: false, .. } => (row.text(), colors.muted),
                    Status { update: Some(_), .. } => (row.text(), colors.accent_text),
                    Status { installed: true, .. } => (row.text(), colors.success),
                    _ => ("", colors.muted),
                };
                let mut chips: Vec<_> = Some(state).filter(|(text, _)| !text.is_empty()).into_iter().collect();
                if let Some(version) = &row.version {
                    chips.push((version, colors.muted));
                }
                let selected = self.tools.selected == Some(row.tool.id);
                // The selected one explains itself.
                let note = row.elsewhere.or(row.note.as_deref());
                let note = note.filter(|_| selected || !row.supported || row.elsewhere.is_some());
                let item = Item {
                    label: &format!("{}, {}", row.tool.name, row.text().to_lowercase()),
                    selected,
                    badge: Badge::Icon(icon(row.tool.id)),
                    title: row.tool.name,
                    chips: &chips,
                    detail: note.unwrap_or(row.tool.description),
                };
                let response = widgets::item(ui, &item, |ui| actions(ui, row, idle, &mut change));
                if response.clicked() {
                    select = Some(row.tool.id);
                }
            }
        });

        if select.is_some() {
            self.tools.selected = select;
        }
        if let Some((row, change)) = change {
            self.request_tool(ui.ctx(), row, change);
        }
    }

    /// Changes a tool, after a question when it removes something or is easily a mistake.
    fn request_tool(&mut self, ctx: &egui::Context, row: Status, change: Change) {
        let target = self.tools.target.clone();
        let place = target.as_deref().unwrap_or("Windows");
        let (title, text, button) = match change {
            Change::Uninstall => {
                let text = "This can also remove packages of the distribution that need it.";
                let text = if target.is_some() { text } else { "" };
                (format!("Uninstall {} from {place}?", row.tool.name), text, format!("Uninstall {}", row.tool.name))
            }
            Change::Install if row.tool.id == "docker" && target.is_some() => (
                format!("Install Docker Engine in {place}?"),
                row.tool.linux_note.unwrap_or_default(),
                "Install Docker Engine".into(),
            ),
            _ => return self.change_tool(ctx, row, change),
        };
        self.ask(&title, text, &button, move |app, ctx| app.change_tool(ctx, row, change));
    }

    fn change_tool(&mut self, ctx: &egui::Context, row: Status, change: Change) {
        let (doing, done) = match change {
            Change::Install => ("Installing", "installed"),
            Change::Update => ("Updating", "updated"),
            Change::Uninstall => ("Uninstalling", "uninstalled"),
        };
        let name = row.tool.name;
        let target = self.tools.target.clone();
        let place = target.clone().unwrap_or("Windows".into());
        let title = format!("{doing} {name} on {place}...");
        let info = self.tools.info.clone();
        self.run_job(
            ctx,
            |app| &mut app.tools.console,
            (name, title),
            true,
            move |wsl, job| {
                let on_line = |line| job.line(line);
                let code = match (&target, info) {
                    (Some(distro), Some(info)) => {
                        let script = linux::change_script(row.tool, change, &info.manager)?;
                        script.lines().for_each(|line| job.line(format!("# {line}")));
                        wsl.stream_script(distro, &script, &[&info.user], &on_line, &job.cancel)?
                    }
                    _ => {
                        let args = winget::arguments(&row, change)?;
                        job.line(format!("> winget {}", args.join(" ")));
                        crate::process::stream(&winget::program()?, &args, None, &on_line, &job.cancel)?
                    }
                };
                if code != 0 {
                    return Ok(format!("{name} was not {done} (exit code {code}). See the output below."));
                }
                if row.tool.id == "docker" && target.is_some() && change == Change::Install {
                    job.line(format!("Restart {place} so your user can run docker without sudo."));
                }
                Ok(format!("{name} was {done} on {place}."))
            },
            |app, ctx| {
                app.load_tools(ctx);
                app.list(ctx);
            },
        );
    }
}

/// What can be done with a tool: the likely thing as a button, the rest in a menu.
fn actions(ui: &mut Ui, row: &Status, idle: bool, change: &mut Option<(Status, Change)>) {
    let name = row.tool.name;
    let can = |change| idle && row.can(change);
    let mut choose = |choice| *change = Some((row.clone(), choice));
    widgets::more_menu(ui, &format!("More actions for {name}"), |ui| {
        if row.installed {
            if row.update.is_none() && widgets::menu_item(ui, icons::UPDATE, "Update", can(Change::Update)) {
                choose(Change::Update);
            }
            if widgets::menu_item(ui, icons::TRASH, "Uninstall...", can(Change::Uninstall)) {
                choose(Change::Uninstall);
            }
        }
        if widgets::menu_item(ui, icons::OPEN, "Website", true) {
            // A browser that does not open is plain to see.
            let _ = platform::open(row.tool.website);
        }
    });
    if let Some(version) = &row.update {
        let (text, name) = (format!("Update to {version}"), format!("Update {name} to {version}"));
        if widgets::primary_button(ui, icons::UPDATE, &text, &name, can(Change::Update)).clicked() {
            choose(Change::Update);
        }
    } else if !row.installed && row.supported {
        let name = format!("Install {name}");
        if widgets::icon_button(ui, icons::DOWNLOAD, "Install", &name, can(Change::Install)).clicked() {
            choose(Change::Install);
        }
    }
}
