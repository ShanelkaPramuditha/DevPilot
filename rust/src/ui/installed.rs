//! The Installed page: the distributions and what can be done with them.

use eframe::egui::{Key, Modifiers, RichText, ScrollArea, Ui};

use super::actions::Action;
use super::{App, Installed, theme, widgets};
use crate::core::format;

const COLUMNS: [(&str, f32); 5] =
    [("Name", 3.0), ("State", 1.4), ("WSL version", 1.2), ("Disk file", 1.2), ("Location", 4.0)];

impl App {
    pub(super) fn installed_page(&mut self, ui: &mut Ui) {
        match &self.installed {
            Installed::Loading => return widgets::placeholder(ui, "Looking for distributions...", ""),
            Installed::NoWsl => {
                return widgets::placeholder(
                    ui,
                    "WSL is not installed",
                    "Run \"wsl --install\" in PowerShell as administrator, restart your PC, and click Refresh.",
                );
            }
            Installed::Failed(error) => return widgets::placeholder(ui, "The distributions could not be read", error),
            Installed::Ready(list) if list.is_empty() => {
                return widgets::placeholder(
                    ui,
                    "No distributions yet",
                    "Choose one on the Available page to install it.",
                );
            }
            Installed::Ready(_) => {}
        }

        let mut request = None;
        if let Some(distro) = self.selected_distro() {
            ui.horizontal_wrapped(|ui| {
                for action in Action::all(&distro.name) {
                    let enabled = action.applies_to(distro) && self.can_run(&action);
                    let clicked = match action {
                        Action::Terminal(_) => widgets::primary_button(ui, action.label(), enabled).clicked(),
                        _ => ui.add_enabled(enabled, eframe::egui::Button::new(action.label())).clicked(),
                    };
                    if clicked {
                        request = Some(action);
                    }
                }
            });
        }

        let mut select = None;
        widgets::card(ui, |ui| {
            widgets::table_header(ui, &COLUMNS);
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
                    row.context_menu(|ui| {
                        for action in Action::all(&distro.name) {
                            let enabled = action.applies_to(distro) && self.can_run(&action);
                            if ui.add_enabled(enabled, eframe::egui::Button::new(action.label())).clicked() {
                                request = Some(action);
                                ui.close();
                            }
                        }
                    });
                }
            });
        });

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
        self.question.is_some() || self.error.is_some() || self.palette.is_some()
    }
}
