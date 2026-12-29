//! The Installed page: the distributions and what can be done with them.

use eframe::egui::{Key, Modifiers, Popup, ScrollArea, Ui};

use super::actions::Action;
use super::widgets::{Badge, Item};
use super::{App, Installed, Page, icons, theme, turn_off, widgets};
use crate::core::format;
use crate::wsl::Distro;

/// The order of the list.
#[derive(Clone, Copy, Default, PartialEq)]
pub enum Order {
    /// As WSL lists them: the default one first.
    #[default]
    Wsl,
    Name,
    Running,
    Size,
}

const ORDERS: [(Order, &str); 4] = [
    (Order::Wsl, "Default first"),
    (Order::Name, "Name"),
    (Order::Running, "Running first"),
    (Order::Size, "Largest first"),
];

impl App {
    pub(super) fn installed_page(&mut self, ui: &mut Ui) {
        match &self.installed {
            Installed::Loading => return widgets::placeholder(ui, "", "Looking for distributions...", ""),
            Installed::NoWsl => {
                let text = "Windows can install it for you. You choose a Linux distribution afterwards.";
                widgets::placeholder(ui, icons::CUBE, "WSL is not installed", text);
                let idle = self.busy.is_none();
                let install = ui.vertical_centered(|ui| {
                    widgets::primary_button(ui, icons::DOWNLOAD, "Install WSL...", "", idle).clicked()
                });
                if install.inner {
                    self.request(&ui.ctx().clone(), Action::InstallWsl);
                }
                return;
            }
            Installed::Failed(error) => {
                return widgets::placeholder(ui, icons::WARNING, "The distributions could not be read", error);
            }
            Installed::Ready(list) if list.is_empty() => {
                let text = "Add a Linux distribution, or import a backup of one.";
                widgets::placeholder(ui, icons::CUBE, "No distributions yet", text);
                let (mut add, mut import) = (false, false);
                ui.vertical_centered(|ui| {
                    add = widgets::primary_button(ui, icons::PLUS, "Add Distribution", "", true).clicked();
                    import = widgets::icon_button(ui, icons::IMPORT, "Import...", "", true).clicked();
                });
                if add {
                    self.open_page(&ui.ctx().clone(), Page::Available);
                } else if import {
                    self.request(&ui.ctx().clone(), Action::Import);
                }
                return;
            }
            Installed::Ready(_) => {}
        }

        let mut request = None;
        let mut add = false;
        let mut order = self.installed_sort;
        widgets::toolbar(
            ui,
            |ui| {
                widgets::choose_inline(ui, "Sort by", &mut order, &ORDERS);
            },
            |ui| {
                add = widgets::primary_button(ui, icons::PLUS, "Add Distribution", "", true).clicked();
                ui.menu_button("Manage WSL", |ui| self.menu(ui, Action::general().into(), &mut request));
            },
        );

        let managed = self.manages_startup();
        self.startup_option(ui, managed);

        let mut select = None;
        let mut startup = None;
        let scroll = std::mem::take(&mut self.scroll_to_selected);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for distro in self.distros() {
                let row = self.distro_item(ui, distro, &mut request, managed.then_some(&mut startup));
                if scroll && self.selected.as_ref() == Some(&distro.name) {
                    row.scroll_to_me(None);
                }
                if row.clicked() || row.secondary_clicked() {
                    select = Some(distro.name.clone());
                }
                if row.double_clicked() {
                    request = Some(Action::Terminal(distro.name.clone()));
                }
                row.context_menu(|ui| self.menu(ui, Action::all(distro), &mut request));
            }
        });

        if let Some((name, on)) = startup {
            self.keep_running(&ui.ctx().clone(), name, on);
        }
        if add {
            self.open_page(&ui.ctx().clone(), Page::Available);
            return;
        }
        if order != self.installed_sort {
            self.installed_sort = order;
            // The order of WSL is not remembered, so it is read again.
            self.list(&ui.ctx().clone());
            if let Installed::Ready(distros) = &mut self.installed {
                sort(distros, order);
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

    /// Only DevPilot itself can start or turn off a distribution then, so it has to start with Windows.
    fn manages_startup(&mut self) -> bool {
        self.settings.turn_wsl_off && self.starts_with_windows()
    }

    fn startup_option(&mut self, ui: &mut Ui, mut on: bool) {
        let hint = if on {
            "Off: turned off two minutes after you sign in, when another program started it. You get a minute to \
             keep it on."
        } else {
            "DevPilot then starts with Windows, and turns off the ones you do not want."
        };
        let mut changed = false;
        widgets::card(ui, |ui| {
            changed = widgets::switch(ui, &mut on, "Choose which distributions run after I sign in", hint);
        });
        if changed {
            self.settings.turn_wsl_off = on;
            self.save_settings();
            if on && !self.starts_with_windows() {
                self.set_starts_with_windows(true);
            }
        }
    }

    /// `startup` takes the change of the switch for after signing in, which is there when it is given.
    fn distro_item(
        &self,
        ui: &mut Ui,
        distro: &Distro,
        request: &mut Option<Action>,
        startup: Option<&mut Option<(String, bool)>>,
    ) -> eframe::egui::Response {
        let colors = theme::palette(ui);
        let (state, color) = if distro.running { ("Running", colors.success) } else { ("Stopped", colors.muted) };
        let label = format!(
            "{}, {}, WSL {}{}",
            distro.name,
            state.to_lowercase(),
            distro.version,
            if distro.is_default { ", default" } else { "" }
        );
        let mut chips = vec![(state, color)];
        if distro.is_default {
            chips.push(("Default", colors.accent_text));
        }
        let mut detail = vec![format!("WSL {}", distro.version)];
        if distro.disk_bytes.is_some() {
            detail.push(format!("{} on disk", format::size(distro.disk_bytes)));
        }
        detail.extend(distro.location.clone());

        let item = Item {
            label: &label,
            selected: self.selected.as_ref() == Some(&distro.name),
            badge: Badge::Letter(&distro.name, widgets::distro_color(&distro.name)),
            title: &distro.name,
            chips: &chips,
            detail: &detail.join(" · "),
        };
        let wide = ui.available_width() > 760.0;
        let (buttons, more): (Vec<_>, Vec<_>) = Action::all(distro).into_iter().partition(|action| {
            // Without room for these they are in the menu.
            action.has_button() && (wide || !matches!(action, Action::VsCode(_) | Action::Files(_)))
        });
        widgets::item(ui, &item, |ui| {
            widgets::more_menu(ui, &format!("More actions for {}", distro.name), |ui| self.menu(ui, more, request));
            for action in buttons.into_iter().rev() {
                let (icon, enabled) = (action.icon(), self.can_run(&action));
                let clicked = match action {
                    Action::Terminal(_) => {
                        let name = format!("Open Terminal in {}", distro.name);
                        widgets::primary_button(ui, icon, "Terminal", &name, enabled).clicked()
                    }
                    Action::Start(_) | Action::Stop(_) => {
                        let name = format!("{} {}", action.label(), distro.name);
                        widgets::icon_button(ui, icon, action.label(), &name, enabled).clicked()
                    }
                    _ => {
                        let name = format!("{} ({})", action.label(), distro.name);
                        widgets::icon_button(ui, icon, "", &name, enabled).clicked()
                    }
                };
                if clicked {
                    *request = Some(action);
                }
            }
            if let Some(startup) = startup.filter(|_| turn_off::is_managed(&distro.name)) {
                let on = self.settings.keep_running.contains(&distro.name);
                let hint = if on { "Started when you sign in, and kept running" } else { "Off after you sign in" };
                let name = format!("Run {} after I sign in", distro.name);
                if widgets::small_switch(ui, on, "At sign-in", &name, hint) {
                    *startup = Some((distro.name.clone(), !on));
                }
            }
        })
    }

    fn menu(&self, ui: &mut Ui, actions: Vec<Action>, request: &mut Option<Action>) {
        for action in actions {
            if matches!(action, Action::Unregister(_)) {
                ui.separator();
            }
            if widgets::menu_item(ui, action.icon(), action.label(), self.can_run(&action)) {
                *request = Some(action);
            }
        }
    }

    /// Whether an action may start now: those that change WSL wait for each other.
    pub(super) fn can_run(&self, action: &Action) -> bool {
        self.busy.is_none() || matches!(action, Action::Terminal(_) | Action::Files(_))
    }

    /// Enter opens a terminal, unless it belongs to a focused button, a menu or a dialog.
    fn enter_key(&self, ui: &Ui) -> Option<Action> {
        let free =
            !self.dialog_open() && !Popup::is_any_open(ui.ctx()) && ui.memory(|memory| memory.focused().is_none());
        let pressed = free && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        self.selected.clone().filter(|_| pressed).map(Action::Terminal)
    }

    /// Up and Down move the selection.
    fn arrow_keys(&mut self, ui: &Ui) {
        if self.dialog_open() || Popup::is_any_open(ui.ctx()) || ui.memory(|memory| memory.focused().is_some()) {
            return;
        }

        let step =
            ui.input(|input| i32::from(input.key_pressed(Key::ArrowDown)) - i32::from(input.key_pressed(Key::ArrowUp)));
        let distros = self.distros();
        let current = distros.iter().position(|d| Some(&d.name) == self.selected.as_ref());
        if let Some(current) = current.filter(|_| step != 0) {
            let next = current.saturating_add_signed(step as isize).min(distros.len() - 1);
            self.selected = Some(distros[next].name.clone());
            // The list was already drawn, so this is for the next time.
            self.scroll_to_selected = true;
            ui.ctx().request_repaint();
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

/// Puts distributions, which come in the order of WSL, in another one.
pub(super) fn sort(distros: &mut [Distro], order: Order) {
    let name = |d: &Distro| d.name.to_lowercase();
    match order {
        Order::Wsl => {}
        Order::Name => distros.sort_by_key(name),
        Order::Running => distros.sort_by_key(|d| (!d.running, name(d))),
        Order::Size => distros.sort_by_key(|d| (std::cmp::Reverse(d.disk_bytes), name(d))),
    }
}
