//! The Available page: the distributions WSL can install.

use std::collections::HashMap;
use std::sync::Mutex;

use eframe::egui::{self, RichText, ScrollArea, TextEdit, Ui};

use super::actions::Action;
use super::widgets::Sort;
use super::{App, Message, theme, widgets};
use crate::core::format;
use crate::wsl::catalog::{self, Entry};
use crate::{http, platform};

const COLUMNS: [(&str, f32); 7] = [
    ("Distribution", 3.4),
    ("Version", 1.2),
    ("Publisher", 2.2),
    ("Architecture", 1.5),
    ("Support", 1.5),
    ("Download", 1.2),
    ("Status", 1.6),
];

const SIZE: usize = 5;
const STATUS: usize = 6;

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
        let Some(column) = self.available_sort.column else {
            return sorted;
        };
        match column {
            // By number, so that 9 comes before 10.
            1 => sorted.sort_by_cached_key(|entry| {
                let numbers = entry.version.split(|c: char| !c.is_ascii_digit());
                (numbers.filter_map(|number| number.parse().ok()).collect::<Vec<u64>>(), entry.version.clone())
            }),
            SIZE => sorted.sort_by_key(|entry| self.size_of(entry)),
            _ => sorted.sort_by_cached_key(|entry| match column {
                0 => entry.friendly_name.to_lowercase(),
                2 => entry.publisher.to_lowercase(),
                3 => architecture(entry).into(),
                4 => entry.support.into(),
                _ => self.status_of(entry).into(),
            }),
        }
        if self.available_sort.descending {
            sorted.reverse();
        }
        sorted
    }

    fn size_of(&self, entry: &Entry) -> Option<u64> {
        self.sizes.get(entry.url.as_ref()?).copied().flatten()
    }

    pub(super) fn available_page(&mut self, ui: &mut Ui) {
        let mut search = self.search.clone();
        let focus = std::mem::take(&mut self.focus_search);
        let entries = match &self.catalog {
            Some(Ok(entries)) => entries,
            Some(Err(error)) if !self.catalog_loading => {
                let text = format!("Check your internet connection and click Refresh.\n\n{error}");
                return widgets::placeholder(ui, "The list could not be loaded", &text);
            }
            _ => return widgets::placeholder(ui, "Loading available distributions...", ""),
        };

        let mut request = None;
        ui.horizontal(|ui| {
            let input = ui.add(TextEdit::singleline(&mut search).hint_text("Search (Ctrl+F)").desired_width(280.0));
            if focus {
                input.request_focus();
            }

            let chosen = entries.iter().find(|entry| Some(&entry.name) == self.chosen_entry.as_ref());
            let ready = chosen.is_some_and(|entry| self.status_of(entry) == "Available");
            if widgets::primary_button(ui, "Install", ready).clicked() {
                request = chosen.map(|entry| Action::Install(entry.name.clone()));
            }
        });

        let mut chosen_entry = None;
        let mut sort: Sort = self.available_sort;
        let wanted = search.trim().to_lowercase();
        widgets::card(ui, |ui| {
            widgets::sort_header(ui, &COLUMNS, &mut sort);
            ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let mut found = false;
                for entry in self.sorted(entries) {
                    let status = self.status_of(entry);
                    let size = format::size(self.size_of(entry));
                    let texts = [
                        entry.friendly_name.as_str(),
                        &entry.version,
                        &entry.publisher,
                        architecture(entry),
                        entry.support,
                        &size,
                        status,
                    ];
                    let matches = |text: &str| text.to_lowercase().contains(&wanted);
                    if !matches(&entry.name) && !texts.iter().any(|text| matches(text)) {
                        continue;
                    }

                    found = true;
                    let selected = self.chosen_entry.as_ref() == Some(&entry.name);
                    let label = format!("{}, {status}", entry.friendly_name);
                    let row = widgets::table_row(ui, &label, &COLUMNS, selected, |ui, column| {
                        let colors = theme::palette(ui);
                        let color = match (column, status) {
                            (0, _) => colors.text,
                            (STATUS, "Running" | "Installed") => colors.success,
                            (STATUS, "Available") => colors.accent_text,
                            (STATUS, _) => colors.muted,
                            _ => colors.secondary,
                        };
                        widgets::text(ui, RichText::new(texts[column]).color(color));
                        if column == 0 && entry.recommended {
                            widgets::text(ui, RichText::new("recommended").size(12.0).color(colors.accent_text));
                        }
                    });
                    if row.clicked() {
                        chosen_entry = Some(entry.name.clone());
                    }
                    if row.double_clicked() && status == "Available" {
                        request = Some(Action::Install(entry.name.clone()));
                    }
                }

                if !found {
                    ui.weak("Nothing matches your search.");
                }
            });
        });

        self.search = search;
        self.available_sort = sort;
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
