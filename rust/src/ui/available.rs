//! The Available page: the distributions WSL can install.

use std::collections::HashMap;
use std::sync::Mutex;

use eframe::egui::{self, ScrollArea, TextEdit, Ui};

use super::actions::Action;
use super::widgets::{Badge, Item};
use super::{App, Message, icons, theme, widgets};
use crate::core::format;
use crate::wsl::catalog::{self, Entry};
use crate::{http, platform};

/// The order of the list.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Order {
    /// As in Microsoft's catalog.
    #[default]
    Catalog,
    Name,
    Size,
    Status,
}

const ORDERS: [(Order, &str); 4] = [
    (Order::Catalog, "Catalog order"),
    (Order::Name, "Name"),
    (Order::Size, "Smallest download"),
    (Order::Status, "Not installed first"),
];

/// How many servers are asked at once.
const SIZE_REQUESTS: usize = 6;

/// The download sizes by address: `None` when the server did not say.
pub type Sizes = HashMap<String, Option<u64>>;

impl App {
    /// Asks wsl.exe what it offers and downloads the descriptions, at the same time.
    pub(super) fn load_catalog(&mut self, ctx: &egui::Context) {
        if self.catalog_loading {
            return;
        }

        self.catalog_loading = true;
        self.work(ctx, |wsl| {
            let (online, details) = std::thread::scope(|scope| {
                let details = scope.spawn(catalog::download);
                (wsl.online(), details.join().unwrap_or_else(|_| Err("The WSL catalog could not be read.".into())))
            });
            let error = online.as_ref().err().or(details.as_ref().err()).cloned().unwrap_or_default();
            let entries = catalog::merge(online.ok(), details.ok());
            Message::Catalog(if entries.is_empty() { Err(error) } else { Ok(entries) })
        });
    }

    /// Asks the servers how large the downloads are, once per image.
    pub(super) fn load_sizes(&mut self, ctx: &egui::Context) {
        let Some(Ok(entries)) = &self.catalog else {
            return;
        };
        let urls = entries.iter().filter_map(|entry| entry.url.clone());
        let urls: Vec<String> = urls.filter(|url| self.sizes.get(url).is_none_or(Option::is_none)).collect();
        if urls.is_empty() {
            return;
        }

        self.work(ctx, move |_| {
            let (queue, sizes) = (Mutex::new(urls), Mutex::new(Sizes::new()));
            std::thread::scope(|scope| {
                for _ in 0..SIZE_REQUESTS {
                    scope.spawn(|| {
                        loop {
                            // Taken in its own statement, so the lock is not held during the request.
                            let next = queue.lock().ok().and_then(|mut queue| queue.pop());
                            let Some(url) = next else {
                                return;
                            };
                            let size = http::size(&url);
                            if let Ok(mut sizes) = sizes.lock() {
                                sizes.insert(url, size);
                            }
                        }
                    });
                }
            });
            let sizes = sizes.into_inner().unwrap_or_default();
            Message::Then(Box::new(move |app, _| app.sizes.extend(sizes)))
        });
    }

    /// The entries in the order the user chose.
    fn sorted<'a>(&self, entries: &'a [Entry]) -> Vec<&'a Entry> {
        let mut sorted: Vec<&Entry> = entries.iter().collect();
        match self.available_sort {
            Order::Catalog => {}
            Order::Name => sorted.sort_by_cached_key(|entry| entry.friendly_name.to_lowercase()),
            // Those without a known size come last.
            Order::Size => sorted.sort_by_key(|entry| self.size_of(entry).unwrap_or(u64::MAX)),
            Order::Status => sorted.sort_by_key(|entry| self.status_of(entry) != "Available"),
        }
        sorted
    }

    fn size_of(&self, entry: &Entry) -> Option<u64> {
        self.sizes.get(entry.url.as_ref()?).copied().flatten()
    }

    pub(super) fn available_page(&mut self, ui: &mut Ui) {
        let mut search = self.search.clone();
        let focus = self.focus_search;
        let entries = match &self.catalog {
            Some(Ok(entries)) => entries,
            Some(Err(error)) if !self.catalog_loading => {
                let text = format!("Check your internet connection and click Refresh.\n\n{error}");
                return widgets::placeholder(ui, icons::WARNING, "The list could not be loaded", &text);
            }
            _ => return widgets::placeholder(ui, "", "Loading available distributions...", ""),
        };

        let mut request = None;
        let mut order = self.available_sort;
        widgets::toolbar(
            ui,
            |ui| {
                let input = ui.add(TextEdit::singleline(&mut search).hint_text("Search (Ctrl+F)").desired_width(260.0));
                if focus {
                    input.request_focus();
                }
            },
            |ui| {
                widgets::choose_inline(ui, "Sort by", &mut order, &ORDERS);
            },
        );

        let mut chosen_entry = None;
        let wanted = search.trim().to_lowercase();
        let idle = self.can_run(&Action::Import);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let mut found = false;
            for entry in self.sorted(entries) {
                let status = self.status_of(entry);
                let mut detail = vec![entry.publisher.clone(), entry.version.clone(), architecture(entry).into()];
                if let Some(size) = self.size_of(entry) {
                    detail.push(format!("{} download", format::size(Some(size))));
                }
                detail.retain(|text| !text.is_empty() && text != "—");
                let detail = detail.join(" · ");
                let texts = [&entry.name, &entry.friendly_name, &detail, entry.support, status];
                if !texts.iter().any(|text| text.to_lowercase().contains(&wanted)) {
                    continue;
                }

                found = true;
                let colors = theme::palette(ui);
                let mut chips = vec![(entry.support, colors.muted)];
                if entry.recommended {
                    chips.insert(0, ("Recommended", colors.accent_text));
                }
                let item = Item {
                    label: &format!("{}, {status}", entry.friendly_name),
                    selected: self.chosen_entry.as_ref() == Some(&entry.name),
                    badge: Badge::Letter(&entry.friendly_name, widgets::distro_color(&entry.friendly_name)),
                    title: &entry.friendly_name,
                    chips: &chips,
                    detail: &detail,
                };
                let row = widgets::item(ui, &item, |ui| match status {
                    "Available" => {
                        let name = format!("Install {}", entry.friendly_name);
                        if widgets::primary_button(ui, icons::DOWNLOAD, "Install", &name, idle).clicked() {
                            request = Some(Action::Install(entry.name.clone()));
                        }
                    }
                    "Not for this PC" => widgets::chip(ui, status, colors.muted),
                    _ => widgets::chip(ui, status, colors.success),
                });
                if row.clicked() {
                    chosen_entry = Some(entry.name.clone());
                }
                if row.double_clicked() && status == "Available" && idle {
                    request = Some(Action::Install(entry.name.clone()));
                }
            }

            if !found {
                widgets::placeholder(ui, icons::SEARCH, "Nothing matches your search", "Try a shorter word.");
            }
        });

        self.search = search;
        self.focus_search = false;
        self.available_sort = order;
        if chosen_entry.is_some() {
            self.chosen_entry = chosen_entry;
        }
        if let Some(action) = request {
            self.request(&ui.ctx().clone(), action);
        }
    }

    fn status_of(&self, entry: &Entry) -> &'static str {
        match self.distros().iter().find(|d| d.name.eq_ignore_ascii_case(&entry.name)) {
            Some(distro) if distro.running => "Running",
            Some(_) => "Installed",
            None if if platform::is_arm64() { entry.arm64 } else { entry.x64 } => "Available",
            None => "Not for this PC",
        }
    }
}

fn architecture(entry: &Entry) -> &'static str {
    match (entry.x64, entry.arm64) {
        (true, true) => "x64 / ARM64",
        (true, false) => "x64",
        (false, true) => "ARM64",
        (false, false) => "—",
    }
}
