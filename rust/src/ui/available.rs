//! The Available page: the distributions WSL can install.

use eframe::egui::{self, RichText, ScrollArea, TextEdit, Ui};

use super::actions::Action;
use super::{App, Message, theme, widgets};
use crate::platform;
use crate::wsl::catalog::{self, Entry};

const COLUMNS: [(&str, f32); 6] = [
    ("Distribution", 3.4),
    ("Version", 1.2),
    ("Publisher", 2.2),
    ("Architecture", 1.5),
    ("Support", 1.5),
    ("Status", 1.6),
];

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
        let wanted = search.trim().to_lowercase();
        widgets::card(ui, |ui| {
            widgets::table_header(ui, &COLUMNS);
            ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let mut found = false;
                for entry in entries {
                    let status = self.status_of(entry);
                    let texts = [
                        entry.friendly_name.as_str(),
                        &entry.version,
                        &entry.publisher,
                        architecture(entry),
                        entry.support,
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
                            (5, "Running" | "Installed") => colors.success,
                            (5, "Available") => colors.accent_text,
                            (5, _) => colors.muted,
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
