//! The Installed page: the distributions and what can be done with them.

use eframe::egui::{Button, Key, Modifiers, RichText, ScrollArea, Ui};

use super::actions::Action;
use super::widgets::Sort;
use super::{App, Installed, theme, widgets};
use crate::core::format;
use crate::wsl::Distro;

const COLUMNS: [(&str, f32); 5] =
    [("Name", 3.0), ("State", 1.4), ("WSL version", 1.2), ("Disk file", 1.2), ("Location", 4.0)];

impl App {
    pub(super) fn installed_page(&mut self, ui: &mut Ui) {
        match &self.installed {
            Installed::Loading => return widgets::placeholder(ui, "Looking for distributions...", ""),
            Installed::NoWsl => {
                let text = "Windows can install it for you. You choose a Linux distribution afterwards.";
                widgets::placeholder(ui, "WSL is not installed", text);
                let idle = self.busy.is_none();
                let install = ui.vertical_centered(|ui| widgets::primary_button(ui, "Install WSL...", idle).clicked());
                if install.inner {
                    self.request(&ui.ctx().clone(), Action::InstallWsl);
                }
                return;
            }
            Installed::Failed(error) => return widgets::placeholder(ui, "The distributions could not be read", error),
            Installed::Ready(list) if list.is_empty() => {
                widgets::placeholder(
                    ui,
                    "No distributions yet",
                    "Choose one on the Available page to install it, or import a backup.",
                );
                let mut request = None;
                ui.vertical_centered(|ui| {
                    if ui.button("Import...").clicked() {
                        request = Some(Action::Import);
                    }
                });
                if let Some(action) = request {
                    self.request(&ui.ctx().clone(), action);
                }
                return;
            }
            Installed::Ready(_) => {}
        }

        let mut request = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(distro) = self.selected_distro() {
                let (buttons, more): (Vec<_>, Vec<_>) = Action::all(distro).into_iter().partition(Action::has_button);
                for action in buttons {
                    let enabled = self.can_run(&action);
                    let clicked = match action {
                        Action::Terminal(_) => widgets::primary_button(ui, action.label(), enabled).clicked(),
                        _ => ui.add_enabled(enabled, Button::new(action.label())).clicked(),
                    };
                    if clicked {
                        request = Some(action);
                    }
                }
                ui.menu_button("More", |ui| self.menu(ui, more, &mut request));
            }
            ui.menu_button("WSL", |ui| self.menu(ui, Action::general().into(), &mut request));
        });

        let mut select = None;
        let mut sort = self.installed_sort;
        widgets::card(ui, |ui| {
            widgets::sort_header(ui, &COLUMNS, &mut sort);
            ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for distro in self.distros() {
                    let colors = theme::palette(ui);
                    let state = if distro.running { "Running" } else { "Stopped" };
                    let label = format!(
                        "{}, {}, WSL {}{}",
                        distro.name,
                        state.to_lowercase(),
                        distro.version,
                        if distro.is_default { ", default" } else { "" }
                    );
                    let selected = self.selected.as_ref() == Some(&distro.name);
                    let row = widgets::table_row(ui, &label, &COLUMNS, selected, |ui, column| match column {
                        0 => {
                            widgets::text(ui, &distro.name);
                            if distro.is_default {
                                widgets::text(ui, RichText::new("default").size(12.0).color(colors.accent_text));
                            }
                        }
                        1 => {
                            let color = if distro.running { colors.success } else { colors.muted };
                            widgets::dot(ui, color);
                            widgets::text(ui, RichText::new(state).color(color));
                        }
                        2 => widgets::text(ui, distro.version.to_string()),
                        3 => widgets::text(ui, format::size(distro.disk_bytes)),
                        _ => widgets::text(
                            ui,
                            RichText::new(distro.location.as_deref().unwrap_or("—")).color(colors.secondary),
                        ),
                    });

                    if row.clicked() || row.secondary_clicked() {
                        select = Some(distro.name.clone());
                    }
                    if row.double_clicked() {
                        request = Some(Action::Terminal(distro.name.clone()));
                    }
                    row.context_menu(|ui| self.menu(ui, Action::all(distro), &mut request));
                }
            });
        });

        if sort != self.installed_sort {
            self.installed_sort = sort;
            if let Installed::Ready(distros) = &mut self.installed {
                super::installed::sort(distros, sort);
            }
        }
        self.arrow_keys(ui);
        if select.is_some() {
            self.selected = select;
        }
        if request.is_none() {
            request = self.enter_key(ui);
        }
        if let Some(action) = request {
            self.request(&ui.ctx().clone(), action);
        }
    }

    fn menu(&self, ui: &mut Ui, actions: Vec<Action>, request: &mut Option<Action>) {
        for action in actions {
            if ui.add_enabled(self.can_run(&action), Button::new(action.label())).clicked() {
                *request = Some(action);
                ui.close();
            }
        }
    }

    /// Whether an action may start now: those that change WSL wait for each other.
    pub(super) fn can_run(&self, action: &Action) -> bool {
        self.busy.is_none() || matches!(action, Action::Terminal(_) | Action::Files(_))
    }

    /// Enter opens a terminal, unless it belongs to a focused button or a dialog.
    fn enter_key(&self, ui: &Ui) -> Option<Action> {
        let free = !self.dialog_open() && ui.memory(|memory| memory.focused().is_none());
        let pressed = free && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        self.selected.clone().filter(|_| pressed).map(Action::Terminal)
    }

    /// Up and Down move the selection.
    fn arrow_keys(&mut self, ui: &Ui) {
        if self.dialog_open() || ui.memory(|memory| memory.focused().is_some()) {
            return;
        }

        let step =
            ui.input(|input| i32::from(input.key_pressed(Key::ArrowDown)) - i32::from(input.key_pressed(Key::ArrowUp)));
        let distros = self.distros();
        let current = distros.iter().position(|d| Some(&d.name) == self.selected.as_ref());
        if let Some(current) = current.filter(|_| step != 0) {
            let next = current.saturating_add_signed(step as isize).min(distros.len() - 1);
            self.selected = Some(distros[next].name.clone());
        }
    }

    pub(super) fn dialog_open(&self) -> bool {
        self.dialog.is_some()
            || self.question.is_some()
            || self.error.is_some()
            || self.notice.is_some()
            || self.palette.is_some()
    }
}

/// Sorts by a column of the table.
pub(super) fn sort(distros: &mut [Distro], sort: Sort) {
    let name = |d: &Distro| d.name.to_lowercase();
    match sort.column {
        None => return,
        Some(0) => distros.sort_by_key(name),
        Some(1) => distros.sort_by_key(|d| (!d.running, name(d))),
        Some(2) => distros.sort_by_key(|d| (d.version, name(d))),
        Some(3) => distros.sort_by_key(|d| (d.disk_bytes, name(d))),
        Some(_) => distros.sort_by_key(|d| (d.location.clone(), name(d))),
    }
    if sort.descending {
        distros.reverse();
    }
}
