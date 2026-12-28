//! The interface. It never waits: work runs on threads that send a `Message` back, and the
//! window is only redrawn when something happens, so an idle DevPilot uses no CPU.

mod actions;
mod available;
mod copies;
mod installed;
mod mounts;
mod palette;
mod settings;
mod theme;
mod usage;
mod widgets;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use eframe::egui::{self, Align, Key, KeyboardShortcut, Layout, Modifiers, RichText, ThemePreference, Ui};

use crate::platform::{self, Pick};
use crate::preferences;
use crate::wsl::catalog::Entry;
use crate::wsl::usage::Snapshot;
use crate::wsl::{Distro, Wsl};
use palette::CommandPalette;
use usage::UsagePage;
use widgets::Sort;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Installed,
    Available,
    Usage,
}

impl Page {
    const ALL: [Page; 3] = [Page::Installed, Page::Available, Page::Usage];

    fn title(self) -> &'static str {
        match self {
            Page::Installed => "Installed",
            Page::Available => "Available",
            Page::Usage => "Usage",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Page::Installed => {
                "Your WSL distributions. Right-click one for every action; double-click it for a terminal."
            }
            Page::Available => "Distributions you can install.",
            Page::Usage => "Live CPU, memory, disk and ports of the running distributions.",
        }
    }

    fn key(self) -> Key {
        match self {
            Page::Installed => Key::Num1,
            Page::Available => Key::Num2,
            Page::Usage => Key::Num3,
        }
    }
}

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
    Settings(Box<settings::SettingsDialog>),
}

pub struct App {
    wsl: Arc<Wsl>,
    sender: Sender<Message>,
    receiver: Receiver<Message>,
    preferences: Option<PathBuf>,
    /// The .wslconfig file.
    shared_config: Option<PathBuf>,
    ready: bool,

    page: Page,
    page_chosen: bool,
    installed: Installed,
    installed_sort: Sort,
    selected: Option<String>,
    listing: bool,
    list_again: bool,

    catalog: Option<Result<Vec<Entry>, String>>,
    catalog_loading: bool,
    search: String,
    focus_search: bool,
    chosen_entry: Option<String>,

    usage: UsagePage,
    palette: Option<CommandPalette>,
    dialog: Option<Dialog>,
    question: Option<Question>,
    error: Option<String>,
    /// What is running now; other actions wait until it is done.
    busy: Option<String>,
    status: String,
}

impl App {
    /// `preferences` is the file the theme is kept in and `shared_config` the .wslconfig file;
    /// without them nothing is saved there.
    pub fn new(wsl: Wsl, preferences: Option<PathBuf>, shared_config: Option<PathBuf>) -> Self {
        let (sender, receiver) = channel();
        Self {
            wsl: Arc::new(wsl),
            sender,
            receiver,
            preferences,
            shared_config,
            ready: false,
            page: Page::Installed,
            page_chosen: false,
            installed: Installed::Loading,
            installed_sort: Sort::default(),
            selected: None,
            listing: false,
            list_again: false,
            catalog: None,
            catalog_loading: false,
            search: String::new(),
            focus_search: false,
            chosen_entry: None,
            usage: UsagePage::default(),
            palette: None,
            dialog: None,
            question: None,
            error: None,
            busy: None,
            status: String::new(),
        }
    }

    /// Draws the whole window and reacts to input.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if !self.ready {
            self.ready = true;
            theme::install(&ctx);
            ctx.set_theme(preferences::load(self.preferences.as_deref()));
            self.refresh(&ctx);
        }

        while let Ok(message) = self.receiver.try_recv() {
            self.receive(&ctx, message);
        }

        self.shortcuts(&ctx);
        self.measure_when_due(&ctx);

        let colors = theme::palette(ui);
        let sidebar = egui::Frame::new().fill(colors.sidebar).inner_margin(12);
        egui::Panel::left("sidebar").resizable(false).exact_size(200.0).frame(sidebar).show(ui, |ui| self.sidebar(ui));
        let page = egui::Frame::new().fill(colors.background).inner_margin(egui::Margin::symmetric(24, 18));
        egui::CentralPanel::default().frame(page).show(ui, |ui| self.page(ui));

        self.show_dialog(&ctx);
        self.show_question(&ctx);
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
    /// stopping has no good outcome, so nothing happens when something else is running.
    fn operate<T: Send + 'static>(
        &mut self,
        ctx: &egui::Context,
        busy: &str,
        task: impl FnOnce(&Wsl) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&mut App, &egui::Context, T) + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }

        self.busy = Some(busy.into());
        self.status.clear();
        self.work(ctx, move |wsl| {
            let result = task(wsl);
            Message::Then(Box::new(move |app, ctx| {
                app.busy = None;
                match result {
                    Ok(value) => done(app, ctx, value),
                    Err(error) => app.error = Some(error),
                }
                app.refresh(ctx);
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
            }
            Message::Usage(result) => self.usage.receive(result),
            Message::Then(then) => then(self, ctx),
            Message::Changed => self.list(ctx),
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
    }

    fn distros(&self) -> &[Distro] {
        match &self.installed {
            Installed::Ready(distros) => distros,
            _ => &[],
        }
    }

    fn selected_distro(&self) -> Option<&Distro> {
        self.distros().iter().find(|d| Some(&d.name) == self.selected.as_ref())
    }

    /// Reads everything the current page shows.
    fn refresh(&mut self, ctx: &egui::Context) {
        self.list(ctx);
        match self.page {
            Page::Installed => {}
            Page::Available if matches!(self.catalog, Some(Ok(_))) => {}
            Page::Available => self.load_catalog(ctx),
            Page::Usage => self.usage.measure_soon(),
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
        match page {
            Page::Installed => {}
            Page::Available if self.catalog.is_none() => self.load_catalog(ctx),
            Page::Available => {}
            Page::Usage => self.usage.measure_soon(),
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let pressed =
            |modifiers, key| ctx.input_mut(|input| input.consume_shortcut(&KeyboardShortcut::new(modifiers, key)));
        let palette = pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::P) || pressed(Modifiers::COMMAND, Key::K);

        // A dialog keeps the keyboard to itself.
        if self.dialog.is_some() || self.question.is_some() || self.error.is_some() {
            return;
        }

        if palette {
            self.palette = if self.palette.is_some() { None } else { Some(CommandPalette::default()) };
        }
        if self.palette.is_some() {
            return;
        }

        if pressed(Modifiers::NONE, Key::F5) {
            self.refresh(ctx);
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

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(4.0);
        ui.label(RichText::new("DevPilot").font(theme::semibold(18.0)));
        ui.add_space(10.0);

        let installed = self.distros().len();
        for page in Page::ALL {
            let badge = match (page, &self.catalog) {
                (Page::Installed, _) if installed > 0 => installed.to_string(),
                (Page::Available, Some(Ok(entries))) => entries.len().to_string(),
                _ => String::new(),
            };
            if widgets::nav_item(ui, page.title(), &badge, self.page == page).clicked() {
                self.open_page(&ui.ctx().clone(), page);
            }
        }

        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let current = ui.ctx().options(|options| options.theme_preference);
            egui::ComboBox::from_label("Theme").width(110.0).selected_text(theme_name(current)).show_ui(ui, |ui| {
                for theme in [ThemePreference::System, ThemePreference::Light, ThemePreference::Dark] {
                    if ui.selectable_label(theme == current, theme_name(theme)).clicked() {
                        self.set_theme(ui.ctx(), theme);
                    }
                }
            });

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
            ui.horizontal(|ui| {
                widgets::dot(ui, color);
                ui.label(RichText::new(text).color(colors.secondary));
            });
        });
    }

    fn set_theme(&mut self, ctx: &egui::Context, theme: ThemePreference) {
        ctx.set_theme(theme);
        if let Err(error) = preferences::save(self.preferences.as_deref(), theme) {
            self.error = Some(format!("The theme could not be saved: {error}"));
        }
    }

    fn page(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.heading(self.page.title());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Refresh").on_hover_text("F5").clicked() {
                    self.refresh(&ui.ctx().clone());
                }
                if ui.button("Commands").on_hover_text("Ctrl+K").clicked() {
                    self.palette = Some(CommandPalette::default());
                }
                if let Some(busy) = &self.busy {
                    ui.label(busy);
                    ui.spinner();
                } else {
                    ui.weak(&self.status);
                }
            });
        });
        ui.weak(self.page.subtitle());
        ui.add_space(8.0);

        match self.page {
            Page::Installed => self.installed_page(ui),
            Page::Available => self.available_page(ui),
            Page::Usage => self.usage_page(ui),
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
            Dialog::Settings(dialog) => dialog.show(self, ctx),
        };
    }

    fn show_question(&mut self, ctx: &egui::Context) {
        let Some(question) = &self.question else {
            return;
        };

        let mut answer = None;
        let modal = egui::Modal::new(egui::Id::unique("question")).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.label(RichText::new(&question.title).font(theme::semibold(18.0)));
            ui.label(&question.text);
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
                if widgets::primary_button(ui, &question.button, true).clicked() {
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
        let Some(error) = &self.error else {
            return;
        };

        let modal = egui::Modal::new(egui::Id::unique("error")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.label(RichText::new("Something went wrong").font(theme::semibold(18.0)));
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| ui.label(error));
            ui.add_space(8.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.button("Close").clicked()).inner
        });
        if modal.inner || modal.should_close() {
            self.error = None;
        }
    }
}

fn theme_name(theme: ThemePreference) -> &'static str {
    match theme {
        ThemePreference::System => "Windows",
        ThemePreference::Light => "Light",
        ThemePreference::Dark => "Dark",
    }
}
