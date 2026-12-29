//! The interface. It never waits: work runs on threads that send a `Message` back, and the
//! window is only redrawn when something happens, so an idle DevPilot uses no CPU.

mod actions;
mod available;
mod background;
mod cleanup;
mod console;
mod copies;
mod docker;
mod explore;
mod icons;
mod installed;
mod keys;
mod mounts;
mod options;
mod palette;
mod remote;
mod settings;
mod ssh;
mod storage;
mod theme;
mod tools;
mod turn_off;
mod update;
mod usage;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, Key, KeyboardShortcut, Label, Margin, Modifiers, RichText, Sense, Ui, vec2};

use crate::core::format;
use crate::core::progress::Progress;
use crate::platform::{self, InstallKind, Pick, Tray, TrayEvent};
use crate::preferences::Preferences;
use crate::updates::Release;
use crate::wsl::catalog::Entry;
use crate::wsl::usage::Snapshot;
use crate::wsl::{Distro, Wsl};
use palette::CommandPalette;
use usage::UsagePage;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Installed,
    Available,
    Usage,
    Storage,
    Remote,
    Tools,
    Ssh,
    Keys,
    Docker,
    Settings,
}

impl Page {
    /// In the order of the sidebar.
    const ALL: [Page; 10] = [
        Page::Installed,
        Page::Available,
        Page::Usage,
        Page::Storage,
        Page::Remote,
        Page::Tools,
        Page::Ssh,
        Page::Keys,
        Page::Docker,
        Page::Settings,
    ];

    fn title(self) -> &'static str {
        match self {
            Page::Installed => "Installed",
            Page::Available => "Available",
            Page::Usage => "Usage",
            Page::Storage => "Storage",
            Page::Remote => "Remote Access",
            Page::Tools => "Dev Tools",
            Page::Ssh => "SSH",
            Page::Keys => "SSH Keys",
            Page::Docker => "Docker",
            Page::Settings => "Settings",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Page::Installed => "The Linux distributions on this PC.",
            Page::Available => "Distributions you can install.",
            Page::Usage => "Live CPU, memory, disk and ports of the running distributions.",
            Page::Storage => "What takes space on this PC, and how to get it back.",
            Page::Remote => "Reach a distribution from other computers, on your network or from anywhere.",
            Page::Tools => "Install, update and remove developer tools on Windows or inside a distribution.",
            Page::Ssh => "Servers you connect to by name, from your SSH config file.",
            Page::Keys => "They let you sign in to servers and GitHub without a password.",
            Page::Docker => "Containers, logs, images and volumes of Docker in a distribution.",
            Page::Settings => "How DevPilot starts, looks, tells you about things and updates.",
        }
    }

    /// The title of the group that starts with this page.
    fn group(self) -> Option<&'static str> {
        match self {
            Page::Installed => Some("WSL"),
            Page::Tools => Some("Tools"),
            Page::Settings => Some("DevPilot"),
            _ => None,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Page::Installed => icons::CUBE,
            Page::Available => icons::DOWNLOAD,
            Page::Usage => icons::CHART,
            Page::Storage => icons::DISK,
            Page::Remote => icons::GLOBE,
            Page::Tools => icons::WRENCH,
            Page::Ssh => icons::WINDOW,
            Page::Keys => icons::KEY,
            Page::Docker => icons::CONTAINER,
            Page::Settings => icons::GEAR,
        }
    }

    /// The key that opens it, together with Ctrl.
    fn key(self) -> Key {
        match self {
            Page::Installed => Key::Num1,
            Page::Available => Key::Num2,
            Page::Usage => Key::Num3,
            Page::Storage => Key::Num4,
            Page::Remote => Key::Num5,
            Page::Tools => Key::Num6,
            Page::Ssh => Key::Num7,
            Page::Keys => Key::Num8,
            Page::Docker => Key::Num9,
            Page::Settings => Key::Comma,
        }
    }
}

/// Below this width of the window, the sidebar only has room for icons.
const NARROW_WINDOW: f32 = 960.0;

/// Work that took longer than this is worth a notification.
const LONG_TASK: Duration = Duration::from_secs(10);

type Then = Box<dyn FnOnce(&mut App, &egui::Context) + Send>;

/// What a worker thread reports.
enum Message {
    /// The installed distributions, or `None` when WSL itself is missing.
    Installed(Result<Option<Vec<Distro>>, String>),
    /// What can be installed, or why it could not be loaded.
    Catalog(Result<Vec<Entry>, String>),
    Usage(Result<Snapshot, String>),
    /// Something else finished; this uses its result.
    Then(Then),
    /// Something outside DevPilot may have changed the distributions.
    Changed,
    Tray(TrayEvent),
}

/// The distributions as last read.
enum Installed {
    Loading,
    NoWsl,
    Failed(String),
    Ready(Vec<Distro>),
}

/// A question that has to be answered before an action runs.
struct Question {
    title: String,
    text: String,
    button: String,
    yes: Then,
}

/// A window on top of the page.
enum Dialog {
    Clone(copies::CloneForm),
    Import(copies::ImportForm),
    Mounts(mounts::MountsDialog),
    CleanUp(cleanup::CleanUpDialog),
    Logs(docker::LogsDialog),
    Remove(docker::RemoveDialog),
    Details(docker::DetailsDialog),
    Settings(Box<settings::SettingsDialog>),
    SshHost(Box<ssh::HostForm>),
    NewKey(Box<keys::KeyForm>),
    Update(Box<update::UpdateDialog>),
}

pub struct App {
    wsl: Arc<Wsl>,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
    settings: Preferences,
    settings_path: Option<PathBuf>,
    /// The .wslconfig file.
    shared_config: Option<PathBuf>,
    ready: bool,

    page: Page,
    page_chosen: bool,
    installed: Installed,
    installed_sort: installed::Order,
    available_sort: available::Order,
    sizes: available::Sizes,
    selected: Option<String>,
    /// The keyboard selected another one, which may be out of view.
    scroll_to_selected: bool,
    listing: bool,
    list_again: bool,

    catalog: Option<Result<Vec<Entry>, String>>,
    catalog_loading: bool,
    search: String,
    focus_search: bool,
    chosen_entry: Option<String>,

    usage: UsagePage,
    storage: storage::StoragePage,
    remote: remote::RemotePage,
    tools: tools::ToolsPage,
    ssh: ssh::SshPage,
    keys: keys::KeysPage,
    docker: docker::DockerPage,

    tray: Option<Tray>,
    /// The window is only an icon in the notification area.
    hidden: bool,
    minimized: bool,
    /// Windows started DevPilot, and the window was not opened since. What a page has to ask a distribution
    /// waits until then, because that would start it.
    unseen: bool,
    /// Turns watching for remote sessions on and off.
    keep_awake: Option<Sender<bool>>,
    /// Read from Windows when the Settings page needs them.
    starts_with_windows: Option<bool>,
    install_kind: Option<InstallKind>,
    /// A newer DevPilot, and whether the banner says so.
    update: Option<Release>,
    banner: bool,
    wsl_version: Option<String>,
    /// A newer WSL.
    wsl_update: Option<String>,

    palette: Option<CommandPalette>,
    dialog: Option<Dialog>,
    question: Option<Question>,
    error: Option<String>,
    /// WSL is turned off soon, unless the user keeps it on.
    turn_off: Option<turn_off::TurnOff>,
    /// The user opened or started a distribution since DevPilot runs.
    wsl_used: bool,
    /// News that is not an error: a title and a text.
    notice: Option<(String, String)>,
    /// What is running now; other actions wait until it is done.
    busy: Option<String>,
    /// How far it is, and since when it runs.
    progress: Progress,
    busy_since: Instant,
    status: String,
    /// The status that is shown, and since when.
    toast: (String, Instant),
}

impl App {
    /// `settings_path` is the file DevPilot's settings are kept in and `shared_config` the .wslconfig file;
    /// without them nothing is saved there.
    pub fn new(wsl: Wsl, settings_path: Option<PathBuf>, shared_config: Option<PathBuf>) -> Self {
        let (sender, receiver) = channel();
        Self {
            wsl: Arc::new(wsl),
            sender,
            receiver,
            settings: Preferences::load(settings_path.as_deref()),
            settings_path,
            shared_config,
            ready: false,
            page: Page::Installed,
            page_chosen: false,
            installed: Installed::Loading,
            installed_sort: Default::default(),
            available_sort: Default::default(),
            sizes: Default::default(),
            selected: None,
            scroll_to_selected: false,
            listing: false,
            list_again: false,
            catalog: None,
            catalog_loading: false,
            search: String::new(),
            focus_search: false,
            chosen_entry: None,
            usage: UsagePage::default(),
            storage: Default::default(),
            remote: Default::default(),
            tools: Default::default(),
            ssh: Default::default(),
            keys: Default::default(),
            docker: Default::default(),
            tray: None,
            hidden: false,
            minimized: false,
            unseen: false,
            keep_awake: None,
            starts_with_windows: None,
            install_kind: None,
            update: None,
            banner: false,
            wsl_version: None,
            wsl_update: None,
            palette: None,
            dialog: None,
            question: None,
            error: None,
            notice: None,
            turn_off: None,
            wsl_used: false,
            busy: None,
            progress: Progress::default(),
            busy_since: Instant::now(),
            status: String::new(),
            toast: (String::new(), Instant::now()),
        }
    }

    /// Reacts to everything that happened. This also runs while the window is hidden.
    pub fn update(&mut self, ctx: &egui::Context) {
        if !self.ready {
            self.ready = true;
            theme::install(ctx);
            ctx.set_theme(self.settings.theme);
            self.load_ssh();
            let start = self.settings.start_page.as_ref().or(self.settings.last_page.as_ref());
            if let Some(page) = Page::ALL.into_iter().find(|page| start.is_some_and(|start| start == page.title())) {
                if self.unseen {
                    (self.page, self.page_chosen) = (page, true);
                } else {
                    self.open_page(ctx, page);
                }
            }
            if self.unseen {
                self.list(ctx);
            } else {
                self.refresh(ctx);
            }
        }

        self.follow_window(ctx);
        while let Ok(message) = self.receiver.try_recv() {
            self.receive(ctx, message);
        }
    }

    /// Draws the whole window and reacts to input.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.update(&ctx);
        self.shortcuts(&ctx);
        self.measure_when_due(&ctx);
        self.read_docker_when_due(&ctx);

        let colors = theme::palette(ui);
        let narrow = self.settings.narrow_sidebar || ui.available_width() < NARROW_WINDOW;
        let sidebar = egui::Frame::new().fill(colors.sidebar).inner_margin(if narrow { 10 } else { 14 });
        egui::Panel::left("sidebar")
            .resizable(false)
            .exact_size(if narrow { 56.0 } else { 216.0 })
            .frame(sidebar)
            .show(ui, |ui| self.sidebar(ui, narrow));
        let page = egui::Frame::new().fill(colors.background).inner_margin(egui::Margin::symmetric(28, 22));
        egui::CentralPanel::default().frame(page).show(ui, |ui| self.page(ui));

        self.show_toast(&ctx);
        self.show_dialog(&ctx);
        self.show_question(&ctx);
        self.show_turn_off(&ctx);
        self.show_notice(&ctx);
        self.show_error(&ctx);
        self.show_palette(&ctx);
    }

    /// Runs something slow on its own thread and redraws when its answer is there.
    fn work(&self, ctx: &egui::Context, task: impl FnOnce(&Wsl) -> Message + Send + 'static) {
        let (wsl, sender, ctx) = (self.wsl.clone(), self.sender.clone(), ctx.clone());
        thread::spawn(move || {
            // Sending fails only when the window was closed meanwhile.
            let _ = sender.send(task(&wsl));
            ctx.request_repaint();
        });
    }

    /// Runs one change to WSL at a time and hands over its result; an error is shown. Starting while
    /// stopping has no good outcome, so the user is asked to wait when something else is running.
    fn operate<T: Send + 'static>(
        &mut self,
        ctx: &egui::Context,
        busy: &str,
        task: impl FnOnce(&Wsl) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut App, &egui::Context, T) + Send + 'static,
    ) {
        self.operate_showing(ctx, busy, |wsl, _| task(wsl), done);
    }

    /// The same for a task that tells how far it is.
    fn operate_showing<T: Send + 'static>(
        &mut self,
        ctx: &egui::Context,
        busy: &str,
        task: impl FnOnce(&Wsl, &Progress) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut App, &egui::Context, T) + Send + 'static,
    ) {
        if let Some(running) = &self.busy {
            let text = format!("DevPilot is still working on this:\n\n{running}\n\nPlease try again when it is done.");
            return self.inform("One thing at a time", &text);
        }

        self.busy = Some(busy.into());
        self.status.clear();
        let started = Instant::now();
        let progress = Progress::default();
        (self.progress, self.busy_since) = (progress.clone(), started);
        self.work(ctx, move |wsl| {
            let result = task(wsl, &progress);
            Message::Then(Box::new(move |app, ctx| {
                app.busy = None;
                match result {
                    Ok(value) => done(app, ctx, value),
                    Err(error) => app.error = Some(error),
                }
                let news = app.error.as_ref().unwrap_or(&app.status);
                if started.elapsed() >= LONG_TASK && !news.is_empty() {
                    app.notify(ctx, "DevPilot", news);
                }
                app.refresh_after_change(ctx);
            }))
        });
    }

    fn ask(
        &mut self,
        title: &str,
        text: &str,
        button: &str,
        yes: impl FnOnce(&mut App, &egui::Context) + Send + 'static,
    ) {
        self.question =
            Some(Question { title: title.into(), text: text.into(), button: button.into(), yes: Box::new(yes) });
    }

    fn inform(&mut self, title: &str, text: &str) {
        self.notice = Some((title.into(), text.into()));
    }

    /// Lets the user choose a file or folder; nothing happens when they cancel.
    fn pick(
        &mut self,
        ctx: &egui::Context,
        pick: Pick,
        title: &str,
        done: impl FnOnce(&mut App, PathBuf) + Send + 'static,
    ) {
        let title = title.to_string();
        self.work(ctx, move |_| {
            let chosen = platform::pick(pick, &title);
            Message::Then(Box::new(move |app, _| {
                if let Some(chosen) = chosen {
                    done(app, chosen);
                }
            }))
        });
    }

    fn receive(&mut self, ctx: &egui::Context, message: Message) {
        match message {
            Message::Installed(result) => {
                self.listing = false;
                self.installed = match result {
                    Ok(Some(mut distros)) => {
                        installed::sort(&mut distros, self.installed_sort);
                        Installed::Ready(distros)
                    }
                    Ok(None) => Installed::NoWsl,
                    Err(error) => Installed::Failed(error),
                };
                self.after_listing(ctx);
                if std::mem::take(&mut self.list_again) {
                    self.list(ctx);
                }
            }
            Message::Catalog(result) => {
                self.catalog_loading = false;
                self.catalog = Some(result);
                self.load_sizes(ctx);
            }
            Message::Usage(result) => self.usage.receive(result),
            Message::Then(then) => then(self, ctx),
            Message::Changed => self.list(ctx),
            Message::Tray(event) => self.tray_event(ctx, event),
        }
    }

    fn after_listing(&mut self, ctx: &egui::Context) {
        let distros = self.distros();
        let nothing_installed = matches!(&self.installed, Installed::Ready(list) if list.is_empty());
        let still_there = self.selected.as_ref().is_some_and(|name| distros.iter().any(|d| &d.name == name));
        if !still_there {
            self.selected = distros.iter().find(|d| d.is_default).or(distros.first()).map(|d| d.name.clone());
        }

        // Start on "Available" when there is nothing to show on "Installed".
        if !self.page_chosen && nothing_installed {
            self.open_page(ctx, Page::Available);
        }
        if self.page == Page::Remote && self.remote.needs_loading() && !self.unseen {
            self.load_remote(ctx);
        }
    }

    fn distros(&self) -> &[Distro] {
        match &self.installed {
            Installed::Ready(distros) => distros,
            _ => &[],
        }
    }

    /// Reads what may have changed. Remote Access and Dev Tools look inside a distribution, which would
    /// start one that was just stopped, so they are only read when the user asks.
    fn refresh_after_change(&mut self, ctx: &egui::Context) {
        match self.page {
            Page::Remote | Page::Tools => self.list(ctx),
            _ => self.refresh(ctx),
        }
    }

    /// Whether anything runs that must not be cut off.
    fn is_working(&self) -> bool {
        self.busy.is_some() || self.tools.is_working() || self.remote.is_working()
    }

    /// The distributions of the user. Docker Desktop's own are not meant to be changed.
    fn own_distros(&self) -> impl Iterator<Item = &Distro> {
        self.distros().iter().filter(|d| !d.name.starts_with("docker-desktop"))
    }

    /// Reads everything again because the user asked, also what rarely changes.
    fn refresh_all(&mut self, ctx: &egui::Context) {
        if self.page == Page::Available {
            self.load_catalog(ctx);
        }
        self.refresh(ctx);
    }

    /// Reads everything the current page shows.
    fn refresh(&mut self, ctx: &egui::Context) {
        self.list(ctx);
        match self.page {
            Page::Installed => {}
            Page::Available if matches!(self.catalog, Some(Ok(_))) => {}
            Page::Available => self.load_catalog(ctx),
            Page::Usage => self.usage.measure_soon(),
            Page::Storage => self.load_disks(ctx),
            Page::Remote => self.load_remote(ctx),
            Page::Tools => self.load_tools(ctx),
            Page::Ssh => self.load_ssh(),
            Page::Keys => self.load_keys(ctx),
            Page::Docker => self.docker.read_soon(),
            Page::Settings => {}
        }
    }

    fn list(&mut self, ctx: &egui::Context) {
        if self.listing {
            // The answer on its way may be from before the change.
            self.list_again = true;
            return;
        }

        self.listing = true;
        self.work(ctx, |wsl| {
            Message::Installed(match wsl.list() {
                // An empty list can also mean that WSL is missing.
                Ok(distros) if distros.is_empty() && !wsl.is_installed() => Ok(None),
                Ok(distros) => Ok(Some(distros)),
                Err(_) if !wsl.is_installed() => Ok(None),
                Err(error) => Err(error),
            })
        });
    }

    fn open_page(&mut self, ctx: &egui::Context, page: Page) {
        self.page = page;
        self.page_chosen = true;
        self.status.clear();
        self.focus_search = false;
        if page != Page::Settings {
            // Written to the file when the window closes.
            self.settings.last_page = Some(page.title().into());
        }
        match page {
            Page::Installed => {}
            Page::Available if self.catalog.is_none() => self.load_catalog(ctx),
            Page::Available => {}
            Page::Usage => self.usage.measure_soon(),
            Page::Storage => self.load_disks(ctx),
            Page::Remote => self.load_remote(ctx),
            Page::Tools if self.tools.needs_loading() => self.load_tools(ctx),
            Page::Tools => {}
            Page::Ssh => self.load_ssh(),
            Page::Keys => self.load_keys(ctx),
            Page::Docker => self.docker.read_soon(),
            Page::Settings => {}
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let pressed =
            |modifiers, key| ctx.input_mut(|input| input.consume_shortcut(&KeyboardShortcut::new(modifiers, key)));
        let palette = pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::P) || pressed(Modifiers::COMMAND, Key::K);

        // A dialog keeps the keyboard to itself.
        if self.dialog_open() && self.palette.is_none() {
            return;
        }

        if palette {
            self.palette = if self.palette.is_some() { None } else { Some(CommandPalette::default()) };
        }
        if self.palette.is_some() {
            return;
        }

        if pressed(Modifiers::NONE, Key::F5) {
            self.refresh_all(ctx);
        }
        for page in Page::ALL {
            if pressed(Modifiers::COMMAND, page.key()) {
                self.open_page(ctx, page);
            }
        }
        if pressed(Modifiers::COMMAND, Key::F) {
            self.open_page(ctx, Page::Available);
            self.focus_search = true;
        }
    }

    /// The number beside a page: what it lists, or what waits there.
    fn badge(&self, page: Page) -> usize {
        match (page, &self.catalog) {
            (Page::Installed, _) => self.distros().len(),
            (Page::Available, Some(Ok(entries))) => entries.len(),
            (Page::Tools, _) => self.tools.updates(),
            (Page::Ssh, _) => self.ssh.hosts().len(),
            (Page::Keys, _) => self.keys.count(),
            (Page::Settings, _) => usize::from(self.banner),
            _ => 0,
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, narrow: bool) {
        // First, so that it keeps its place when the window is low.
        egui::Panel::bottom("wsl").show_separator_line(false).frame(egui::Frame::new()).show(ui, |ui| {
            self.wsl_status(ui, narrow);
        });

        ui.add_space(4.0);
        let colors = theme::palette(ui);
        ui.horizontal(|ui| {
            let (logo, _) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::hover());
            ui.painter().rect_filled(logo, 10.0, colors.accent_button);
            ui.painter().text(logo.center(), Align2::CENTER_CENTER, icons::TERMINAL, theme::icon(20.0), Color32::WHITE);
            if !narrow {
                ui.label(RichText::new("DevPilot").font(theme::semibold(18.0)));
            }
        });
        ui.add_space(6.0);

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for page in Page::ALL {
                match page.group() {
                    Some(group) if !narrow => {
                        ui.add_space(8.0);
                        ui.label(RichText::new(group).size(12.0).color(colors.muted));
                        ui.add_space(2.0);
                    }
                    Some(_) => ui.add_space(10.0),
                    None => {}
                }
                let badge = Some(self.badge(page)).filter(|&count| count > 0 && !narrow);
                let badge = badge.map_or(String::new(), |count| count.to_string());
                let mut item = widgets::nav_item(ui, page.icon(), page.title(), &badge, self.page == page, narrow);
                if narrow {
                    item = item.on_hover_text(page.title());
                }
                if item.clicked() {
                    self.open_page(&ui.ctx().clone(), page);
                }
            }
        });
    }

    /// Whether WSL runs, and its version.
    fn wsl_status(&mut self, ui: &mut Ui, narrow: bool) {
        let colors = theme::palette(ui);
        let running = self.distros().iter().filter(|d| d.running).count();
        let (color, text) = match &self.installed {
            Installed::Loading => (colors.muted, "Looking for WSL...".into()),
            Installed::NoWsl => (colors.muted, "WSL is not installed".into()),
            Installed::Failed(_) => (colors.critical, "WSL does not answer".into()),
            Installed::Ready(list) if list.is_empty() => (colors.muted, "No distributions yet".into()),
            Installed::Ready(_) if running == 0 => (colors.muted, "WSL is idle".into()),
            Installed::Ready(list) => (colors.success, format!("{running} of {} running", list.len())),
        };
        if narrow {
            let dot = ui.horizontal(|ui| {
                ui.add_space(12.0);
                widgets::dot(ui, color);
            });
            dot.response.on_hover_text(text);
            return;
        }

        let frame = egui::Frame::new().fill(colors.background).corner_radius(10).inner_margin(12);
        frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                widgets::dot(ui, color);
                ui.label(text);
            });
            if let Some(version) = &self.wsl_version {
                ui.label(RichText::new(format!("WSL {version}")).size(12.0).color(colors.muted));
            }
            if let Some(newer) = &self.wsl_update {
                let text = format!("Update to {newer}");
                let name = format!("Update WSL to {newer}");
                if widgets::icon_button(ui, icons::UPDATE, &text, &name, self.busy.is_none()).clicked() {
                    self.request(&ui.ctx().clone(), actions::Action::UpdateWsl);
                }
            }
        });
    }

    /// The task that runs, what it does now, how far it is and how long it takes already.
    fn show_work(&self, ui: &mut Ui) {
        let step = self.progress.step();
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(18.0).color(theme::palette(ui).accent));
            ui.vertical(|ui| {
                ui.add(Label::new(self.busy.as_deref().unwrap_or_default()).wrap());
                if let Some(done) = step.done {
                    ui.scope(|ui| {
                        ui.set_max_width(360.0);
                        widgets::meter(ui, f64::from(done) * 100.0, theme::palette(ui).accent);
                    });
                }
                let elapsed = self.busy_since.elapsed();
                let percent = step.done.map(|done| format!("{}%", (done * 100.0) as u32));
                let time = (elapsed >= Duration::from_secs(3)).then(|| format::elapsed(elapsed));
                let parts = [Some(step.text).filter(|text| !text.is_empty()), percent, time];
                let details = parts.into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
                if !details.is_empty() {
                    ui.weak(details);
                }
            });
        });
        ui.ctx().request_repaint_after(Duration::from_millis(250));
    }

    /// What is running now or was just done, over the lower edge of the window.
    fn show_toast(&mut self, ctx: &egui::Context) {
        if self.toast.0 != self.status {
            self.toast = (self.status.clone(), Instant::now());
        }
        // News is shown for its few seconds, and then what is still running again.
        if !self.status.is_empty() && self.toast.1.elapsed() >= reading_time(&self.status) {
            self.status.clear();
        }
        let testing = self.ssh.testing();
        // The Clean Up dialog shows by itself how far it is.
        let in_dialog = matches!(self.dialog, Some(Dialog::CleanUp(_)));
        let working = self.busy.as_ref().filter(|_| !in_dialog).or(testing.as_ref()).filter(|_| self.status.is_empty());
        let text = match working {
            Some(working) => working,
            None if self.status.is_empty() => return,
            None => {
                ctx.request_repaint_after(reading_time(&self.status).saturating_sub(self.toast.1.elapsed()));
                &self.status
            }
        };

        let area = egui::Area::new(egui::Id::unique("toast")).order(egui::Order::Foreground).interactable(false);
        area.anchor(Align2::CENTER_BOTTOM, vec2(0.0, -20.0)).show(ctx, |ui| {
            let colors = theme::palette(ui);
            egui::Frame::popup(ui.style()).corner_radius(12).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_max_width(560.0);
                if self.busy.is_some() && working == self.busy.as_ref() {
                    return self.show_work(ui);
                }
                ui.horizontal(|ui| {
                    if working.is_some() {
                        ui.add(egui::Spinner::new().size(18.0).color(colors.accent));
                    } else {
                        ui.label(RichText::new(icons::GOOD).font(theme::icon(20.0)).color(colors.success));
                    }
                    ui.add(Label::new(text).wrap());
                });
            });
        });
    }

    fn page(&mut self, ui: &mut Ui) {
        self.update_banner(ui);
        ui.horizontal(|ui| {
            ui.heading(self.page.title());
            if self.page == Page::Docker {
                self.choose_docker_distro(ui);
            }
            widgets::right_aligned(ui, |ui| {
                if widgets::icon_button(ui, icons::REFRESH, "", "Refresh", true).clicked() {
                    self.refresh_all(&ui.ctx().clone());
                }
                let search = widgets::icon_button(ui, icons::SEARCH, "Find anything", "", true);
                if search.on_hover_text("Ctrl+K").clicked() {
                    self.palette = Some(CommandPalette::default());
                }
                if self.page == Page::Docker {
                    self.choose_docker_interval(ui);
                }
            });
        });
        // The Docker page has its choices beside the title, and says enough by itself.
        if self.page != Page::Docker {
            ui.add(Label::new(RichText::new(self.page.subtitle()).color(theme::palette(ui).secondary)));
        }
        ui.add_space(12.0);

        match self.page {
            Page::Installed => self.installed_page(ui),
            Page::Available => self.available_page(ui),
            Page::Usage => self.usage_page(ui),
            Page::Storage => self.storage_page(ui),
            Page::Remote => self.remote_page(ui),
            Page::Tools => self.tools_page(ui),
            Page::Ssh => self.ssh_page(ui),
            Page::Keys => self.keys_page(ui),
            Page::Docker => self.docker_page(ui),
            Page::Settings => self.settings_page(ui),
        }
    }

    fn show_dialog(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog.take() else {
            return;
        };
        self.dialog = match dialog {
            Dialog::Clone(form) => form.show(self, ctx),
            Dialog::Import(form) => form.show(self, ctx),
            Dialog::Mounts(dialog) => dialog.show(self, ctx),
            Dialog::CleanUp(dialog) => dialog.show(self, ctx),
            Dialog::Logs(dialog) => dialog.show(self, ctx),
            Dialog::Remove(dialog) => dialog.show(self, ctx),
            Dialog::Details(dialog) => dialog.show(self, ctx),
            Dialog::Settings(dialog) => dialog.show(self, ctx),
            Dialog::SshHost(form) => form.show(self, ctx),
            Dialog::NewKey(form) => form.show(self, ctx),
            Dialog::Update(dialog) => dialog.show(self, ctx),
        };
    }

    fn show_question(&mut self, ctx: &egui::Context) {
        let Some(question) = &self.question else {
            return;
        };

        let mut answer = None;
        let modal = widgets::dialog(ctx, egui::Id::unique("question")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(&question.title).font(theme::semibold(18.0)));
            // The buttons stay in view in a low window.
            let height = (ctx.content_rect().height() - 200.0).max(120.0);
            egui::ScrollArea::vertical().max_height(height).show(ui, |ui| ui.label(&question.text));
            ui.add_space(8.0);
            widgets::right_aligned(ui, |ui| {
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
                if widgets::primary_button(ui, "", &question.button, "", true).clicked() {
                    answer = Some(true);
                }
            });
        });
        if modal.should_close() {
            answer = answer.or(Some(false));
        }

        if let Some(yes) = answer
            && let Some(question) = self.question.take()
            && yes
        {
            (question.yes)(self, ctx);
        }
    }

    fn show_error(&mut self, ctx: &egui::Context) {
        if self.error.as_ref().is_some_and(|error| message(ctx, "Something went wrong", error)) {
            self.error = None;
        }
    }

    fn show_notice(&mut self, ctx: &egui::Context) {
        if self.notice.as_ref().is_some_and(|(title, text)| message(ctx, title, text)) {
            self.notice = None;
        }
    }
}

/// How long a message stays: long texts take longer to read.
fn reading_time(text: &str) -> Duration {
    Duration::from_millis(4000 + 60 * text.chars().count() as u64)
}

/// Shows a text that only has to be read. Returns true when it is closed.
fn message(ctx: &egui::Context, title: &str, text: &str) -> bool {
    let modal = widgets::dialog(ctx, egui::Id::unique("message")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.label(RichText::new(title).font(theme::semibold(18.0)));
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| ui.label(text));
        ui.add_space(8.0);
        widgets::right_aligned(ui, |ui| ui.button("Close").clicked()).inner
    });
    modal.inner || modal.should_close()
}
