//! The output of long work, such as installing a tool, shown below a page while the rest of
//! DevPilot stays usable.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use eframe::egui::{self, Align, FontId, Label, Layout, RichText, ScrollArea, Ui};

use super::{App, Message, widgets};
use crate::platform::NOT_ALLOWED;
use crate::process::CANCELLED;
use crate::wsl::Wsl;

/// Older lines are dropped.
const MAX_LINES: usize = 2000;

#[derive(Default)]
pub struct Console {
    title: String,
    job: Job,
    running: bool,
    visible: bool,
    can_cancel: bool,
}

/// What the work writes to and is stopped by.
#[derive(Clone, Default)]
pub struct Job {
    lines: Arc<Mutex<VecDeque<String>>>,
    pub cancel: Arc<AtomicBool>,
}

impl Job {
    pub fn line(&self, line: String) {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() == MAX_LINES {
            lines.pop_front();
        }
        lines.push_back(line);
    }
}

impl Console {
    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if !self.visible {
            return;
        }
        if self.running {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }

        egui::Panel::bottom("console").resizable(true).default_size(220.0).min_size(120.0).show(ui, |ui| {
            ui.add_space(4.0);
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if !self.running {
                    self.visible = !ui.button("Hide").clicked();
                } else if self.can_cancel && ui.button("Cancel").clicked() {
                    self.job.cancel.store(true, Ordering::Relaxed);
                }
                let lines = self.job.lines.lock().unwrap_or_else(PoisonError::into_inner);
                if !lines.is_empty() && ui.button("Copy").on_hover_text("Copy the output").clicked() {
                    ui.ctx().copy_text(lines.iter().map(|line| format!("{line}\n")).collect());
                }
                drop(lines);
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    if self.running {
                        ui.spinner();
                    }
                    ui.add(Label::new(RichText::new(&self.title).strong()).wrap());
                });
            });

            let font = FontId::monospace(12.0);
            let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
            widgets::card(ui, |ui| {
                let lines = self.job.lines.lock().unwrap_or_else(PoisonError::into_inner);
                ui.spacing_mut().item_spacing.y = 2.0;
                ScrollArea::both().stick_to_bottom(true).auto_shrink(false).show_rows(
                    ui,
                    height,
                    lines.len(),
                    |ui, rows| {
                        for line in lines.range(rows) {
                            ui.add(Label::new(RichText::new(line).font(font.clone())).extend());
                        }
                    },
                );
            });
        });
    }
}

impl App {
    /// Runs one step with its output in a console. The task returns the text that replaces the
    /// title; `done` runs after it, however it ended.
    pub(super) fn run_job(
        &mut self,
        ctx: &egui::Context,
        console: fn(&mut App) -> &mut Console,
        (name, title): (&str, String),
        can_cancel: bool,
        task: impl FnOnce(&Wsl, &Job) -> Result<String, String> + Send + 'static,
        done: impl FnOnce(&mut App, &egui::Context) + Send + 'static,
    ) {
        let panel = console(self);
        if panel.running {
            return;
        }

        let job = Job::default();
        *panel = Console { title, job: job.clone(), running: true, visible: true, can_cancel };
        let name = name.to_string();
        self.work(ctx, move |wsl| {
            let title = task(wsl, &job).unwrap_or_else(|error| {
                if error == CANCELLED || error == NOT_ALLOWED {
                    return error;
                }
                job.line(error.clone());
                format!("Failed: {error}")
            });
            Message::Then(Box::new(move |app, ctx| {
                app.notify(ctx, &name, &title);
                let panel = console(app);
                panel.running = false;
                panel.title = title;
                done(app, ctx);
            }))
        });
    }
}
