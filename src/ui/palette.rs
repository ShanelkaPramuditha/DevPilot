//! The command palette (Ctrl+K): type part of a name to find a page or an action.

use eframe::egui::{self, Align, Align2, Key, Modifiers, ScrollArea, TextEdit, ThemePreference, vec2};

use super::actions::Action;
use super::{App, Page, widgets};
use crate::core::fuzzy;

#[derive(Default)]
pub struct CommandPalette {
    query: String,
    selected: usize,
}

enum Command {
    Open(Page),
    Refresh,
    Run(Action),
    Connect(String),
    AddHost,
    GenerateKey,
    CheckForUpdates,
    Theme(ThemePreference),
    Sidebar,
}

impl App {
    fn commands(&self) -> Vec<(String, Command)> {
        let mut commands: Vec<_> =
            Page::ALL.map(|page| (format!("Go to {}", page.title()), Command::Open(page))).into_iter().collect();
        commands.push(("Refresh".into(), Command::Refresh));
        for distro in self.distros() {
            for action in Action::all(distro) {
                if self.can_run(&action) {
                    commands.push((format!("{}: {}", action.label(), distro.name), Command::Run(action)));
                }
            }
        }
        let general = Action::general().into_iter().filter(|action| self.can_run(action));
        commands.extend(general.map(|action| (action.label().to_string(), Command::Run(action))));
        let hosts = self.ssh.hosts().iter().filter_map(|host| host.alias());
        commands.extend(hosts.map(|alias| (format!("Connect with SSH: {alias}"), Command::Connect(alias.into()))));
        let others = [
            ("Add SSH Host", Command::AddHost),
            ("Generate SSH Key", Command::GenerateKey),
            ("Check for Updates", Command::CheckForUpdates),
            ("Theme: Light", Command::Theme(ThemePreference::Light)),
            ("Theme: Dark", Command::Theme(ThemePreference::Dark)),
            ("Theme: Use the Windows Setting", Command::Theme(ThemePreference::System)),
            ("Show or Hide Sidebar Labels", Command::Sidebar),
        ];
        commands.extend(others.map(|(name, command)| (name.to_string(), command)));
        commands
    }

    pub(super) fn show_palette(&mut self, ctx: &egui::Context) {
        let Some(mut palette) = self.palette.take() else {
            return;
        };

        let mut matches: Vec<_> = self
            .commands()
            .into_iter()
            .filter_map(|(name, command)| Some((fuzzy::score(&palette.query, &name)?, name, command)))
            .collect();
        matches.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));

        // Taken before the text box sees them.
        let pressed = |key| ctx.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let moved = pressed(Key::ArrowDown) as isize - pressed(Key::ArrowUp) as isize;
        let run = pressed(Key::Enter);
        palette.selected = palette.selected.saturating_add_signed(moved).min(matches.len().saturating_sub(1));

        let mut chosen = run.then_some(palette.selected);
        let area = egui::Modal::default_area(egui::Id::unique("palette")).anchor(Align2::CENTER_TOP, vec2(0.0, 80.0));
        let modal = egui::Modal::new(egui::Id::unique("palette")).area(area).show(ctx, |ui| {
            ui.set_width(520.0);
            let input = TextEdit::singleline(&mut palette.query)
                .hint_text("Search pages, actions, distributions and SSH hosts")
                .desired_width(f32::INFINITY);
            let input = ui.add(input);
            input.request_focus();
            if input.changed() {
                palette.selected = 0;
            }

            ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (index, (_, name, _)) in matches.iter().enumerate() {
                    let row = widgets::nav_item(ui, "", name, "", index == palette.selected, false);
                    if row.clicked() {
                        chosen = Some(index);
                    }
                    if moved != 0 && index == palette.selected {
                        row.scroll_to_me(Some(Align::Center));
                    }
                }
                if matches.is_empty() {
                    ui.weak("No command matches.");
                }
            });
        });

        match chosen.filter(|&index| index < matches.len()) {
            Some(index) => match matches.swap_remove(index).2 {
                Command::Open(page) => self.open_page(ctx, page),
                Command::Refresh => self.refresh_all(ctx),
                Command::Run(action) => self.request(ctx, action),
                Command::Connect(alias) => self.connect_ssh(ctx, &alias),
                Command::AddHost => {
                    self.open_page(ctx, Page::Ssh);
                    self.add_host();
                }
                Command::GenerateKey => {
                    self.open_page(ctx, Page::Keys);
                    self.generate_key();
                }
                Command::CheckForUpdates => self.check_for_updates(ctx),
                Command::Theme(theme) => {
                    self.settings.theme = theme;
                    ctx.set_theme(theme);
                    self.save_settings();
                }
                Command::Sidebar => {
                    self.settings.narrow_sidebar = !self.settings.narrow_sidebar;
                    self.save_settings();
                }
            },
            None if modal.should_close() => {}
            None => self.palette = Some(palette),
        }
    }
}
