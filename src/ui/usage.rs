//! The Usage page: findings, live figures of the virtual machine, and each distribution.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, FontId, Layout, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui, pos2, vec2,
};

use super::actions::Action;
use super::{App, Message, Page, icons, theme, widgets};
use crate::core::format;
use crate::platform;
use crate::wsl::health::{self, Fix, Severity};
use crate::wsl::usage::{Details, Snapshot, VmUsage};

/// How many measurements the charts show: ten minutes at the usual interval.
const HISTORY: usize = 120;

/// The seconds between measurements; zero measures only when asked.
pub const INTERVALS: [(u64, &str); 4] =
    [(2, "Every 2 seconds"), (5, "Every 5 seconds"), (10, "Every 10 seconds"), (0, "When I click Refresh")];

const DISTROS: [(&str, f32); 5] =
    [("Distribution", 2.4), ("Processes", 1.0), ("Memory", 1.0), ("Disk", 2.6), ("Disk file", 1.0)];
const PROCESSES: [(&str, f32); 4] = [("Program", 2.4), ("PID", 1.0), ("Memory", 1.0), ("CPU", 0.8)];
const PORTS: [(&str, f32); 4] = [("Port", 1.0), ("Address", 1.5), ("Program", 1.8), ("", 0.8)];

struct Sample {
    time: Instant,
    cpu: f64,
    memory: u64,
}

#[derive(Default)]
pub struct UsagePage {
    snapshot: Option<Result<Snapshot, String>>,
    history: VecDeque<Sample>,
    /// The distribution whose programs and ports are shown.
    selected: Option<String>,
    measuring: bool,
    /// When to measure next; `None` means now.
    due: Option<Instant>,
}

impl UsagePage {
    pub fn measure_soon(&mut self) {
        self.due = None;
    }

    /// The charts have one interval.
    pub fn interval_changed(&mut self) {
        self.history.clear();
        self.measure_soon();
    }

    pub fn receive(&mut self, result: Result<Snapshot, String>) {
        self.measuring = false;
        match result.as_ref().ok().and_then(|snapshot| snapshot.vm.as_ref()) {
            Some(vm) => {
                self.history.push_back(Sample { time: Instant::now(), cpu: vm.cpu_percent, memory: vm.memory_used() });
                if self.history.len() > HISTORY {
                    self.history.pop_front();
                }
            }
            // The machine was off, so older figures belong to another run.
            None if result.is_ok() => self.history.clear(),
            None => {}
        }

        if let Ok(snapshot) = &result {
            let is_there = |name: &String| snapshot.rows.iter().any(|row| &row.distro.name == name);
            if !self.selected.as_ref().is_some_and(is_there) {
                let first = snapshot.rows.iter().find(|row| row.distro.running);
                self.selected = first.map(|row| row.distro.name.clone());
                if self.selected.is_some() {
                    self.measure_soon();
                }
            }
        }
        self.snapshot = Some(result);
    }

    /// The average CPU use of the last minute, once DevPilot has watched for that long.
    fn busy_cpu(&self, interval: Duration) -> Option<f64> {
        let minute = Duration::from_secs(60);
        let age = |sample: &Sample| sample.time.elapsed();
        self.history.front().filter(|oldest| age(oldest) >= minute.saturating_sub(interval))?;
        let recent: Vec<f64> = self.history.iter().filter(|s| age(s) <= minute).map(|s| s.cpu).collect();
        (recent.len() >= 3).then(|| recent.iter().sum::<f64>() / recent.len() as f64)
    }
}

impl App {
    /// Measures every few seconds, but only while the page can be seen.
    pub(super) fn measure_when_due(&mut self, ctx: &egui::Context) {
        let minimized = ctx.input(|input| input.viewport().minimized == Some(true));
        if self.page != Page::Usage || minimized || self.usage.measuring {
            return;
        }

        let now = Instant::now();
        if let Some(due) = self.usage.due.filter(|&due| due > now) {
            ctx.request_repaint_after(due - now);
            return;
        }

        self.usage.measuring = true;
        // Without an interval, the page asks again when it is opened or refreshed.
        let next = Duration::from_secs(self.settings.usage_interval);
        self.usage.due = Some(now + if next.is_zero() { Duration::from_secs(365 * 24 * 3600) } else { next });
        let details_of = self.usage.selected.clone();
        self.work(ctx, move |wsl| Message::Usage(wsl.usage(details_of.as_deref())));
    }

    pub(super) fn usage_page(&mut self, ui: &mut Ui) {
        let snapshot = match &self.usage.snapshot {
            Some(Ok(snapshot)) => snapshot,
            Some(Err(error)) => return widgets::placeholder(ui, icons::WARNING, "The usage could not be read", error),
            None => return widgets::placeholder(ui, "", "Measuring...", ""),
        };

        let mut fix = None;
        let mut select = None;
        let mut interval = self.settings.usage_interval;
        ui.horizontal(|ui| widgets::choose_inline(ui, "Measure", &mut interval, &INTERVALS));
        ui.add_space(4.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            widgets::card(ui, |ui| {
                for finding in health::check(
                    snapshot.vm.as_ref(),
                    &snapshot.rows,
                    self.usage.busy_cpu(Duration::from_secs(interval)),
                ) {
                    let colors = theme::palette(ui);
                    // A word carries the meaning, never the colour alone.
                    let (color, icon, word) = match finding.severity {
                        Severity::Warning => (colors.warning, icons::WARNING, "Attention"),
                        Severity::Info => (colors.accent_text, icons::TIP, "Tip"),
                        Severity::Good => (colors.success, icons::GOOD, "Healthy"),
                    };
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(icon).font(theme::icon(20.0)).color(color));
                        ui.label(RichText::new(word).font(theme::semibold(14.0)).color(color));
                        let button = match &finding.fix {
                            Some(Fix::BrowseAvailable) => "Browse Available".into(),
                            Some(Fix::Start(name)) => format!("Start {name}"),
                            Some(Fix::FreeCache) => Action::FreeCache.label().into(),
                            Some(Fix::Settings) => Action::SharedSettings.label().into(),
                            None => String::new(),
                        };
                        widgets::right_aligned(ui, |ui| {
                            if !button.is_empty()
                                && ui.add_enabled(self.busy.is_none(), egui::Button::new(button)).clicked()
                            {
                                fix = finding.fix.clone();
                            }
                            // What is left of the line is for the text, which starts at the left again.
                            let layout = Layout::left_to_right(Align::Center).with_main_wrap(true);
                            ui.with_layout(layout, |ui| ui.label(&finding.text));
                        });
                    });
                }
            });

            if let Some(vm) = &snapshot.vm {
                self.virtual_machine(ui, vm);
                widgets::card(ui, |ui| memory(ui, vm, snapshot.windows_memory));
            }

            widgets::card(ui, |ui| {
                widgets::table_header(ui, &DISTROS);
                ui.spacing_mut().item_spacing.y = 2.0;
                for row in &snapshot.rows {
                    let name = &row.distro.name;
                    let selected = self.usage.selected.as_ref() == Some(name);
                    let disk = match (row.disk_used, row.free_space(), &row.host_drive) {
                        (Some(used), free, _) => {
                            format!("{} used · {} free", format::size(Some(used)), format::size(free))
                        }
                        (None, Some(free), Some(drive)) => format!("{} free on {drive}", format::size(Some(free))),
                        _ => "—".into(),
                    };
                    let response = widgets::table_row(ui, name, &DISTROS, selected, |ui, column| {
                        let colors = theme::palette(ui);
                        match column {
                            0 => {
                                widgets::dot(ui, if row.distro.running { colors.success } else { colors.muted });
                                widgets::text(ui, name);
                            }
                            1 => widgets::text(ui, row.processes.map_or("—".into(), |count| count.to_string())),
                            2 => widgets::text(ui, format::size(row.memory)),
                            3 => widgets::text(ui, &disk),
                            _ => widgets::text(ui, format::size(row.distro.disk_bytes)),
                        }
                    });
                    if response.clicked() && !selected {
                        select = Some(name.clone());
                    }
                }
                ui.weak(summary(snapshot));
            });

            self.details(ui, snapshot);
        });

        if interval != self.settings.usage_interval {
            self.settings.usage_interval = interval;
            self.save_settings();
            self.usage.interval_changed();
        }
        if select.is_some() {
            self.usage.selected = select;
            self.usage.measure_soon();
        }
        match fix {
            Some(Fix::BrowseAvailable) => self.open_page(&ui.ctx().clone(), Page::Available),
            Some(Fix::Start(name)) => self.request(&ui.ctx().clone(), Action::Start(name)),
            Some(Fix::FreeCache) => self.request(&ui.ctx().clone(), Action::FreeCache),
            Some(Fix::Settings) => self.request(&ui.ctx().clone(), Action::SharedSettings),
            None => {}
        }
    }

    fn virtual_machine(&self, ui: &mut Ui, vm: &VmUsage) {
        let colors = theme::palette(ui);
        let size = |bytes| format::size(Some(bytes));
        ui.columns(3, |columns| {
            tile(&mut columns[0], "CPU", &format!("{:.0}%", vm.cpu_percent), |ui| {
                widgets::meter(ui, vm.cpu_percent, colors.accent);
                ui.weak(format!("{} cores · load {}", vm.cores, vm.load));
            });
            tile(&mut columns[1], "Memory", &size(vm.memory_used()), |ui| {
                widgets::meter(ui, vm.memory_percent(), colors.memory);
                ui.weak(format!("of {} · {} cache", size(vm.memory_total), size(vm.memory_cache)));
            });
            let swap = if vm.swap_total == 0 {
                "No swap is configured".into()
            } else {
                format!("{:.0}% of {} swap", vm.swap_percent(), size(vm.swap_total))
            };
            tile(&mut columns[2], "Uptime", &format::duration(vm.uptime), |ui| {
                ui.add_space(6.0 + ui.spacing().item_spacing.y);
                ui.weak(swap);
            });
        });

        ui.columns(2, |columns| {
            let history = &self.usage.history;
            let cpu: Vec<f64> = history.iter().map(|s| s.cpu / 100.0).collect();
            let period = match self.settings.usage_interval * HISTORY as u64 / 60 {
                0 => format!("last {HISTORY} measurements"),
                minutes => format!("last {minutes} minutes"),
            };
            chart(&mut columns[0], &format!("CPU, {period}"), "100%", &cpu, colors.accent);
            let total = vm.memory_total.max(1) as f64;
            let memory: Vec<f64> = history.iter().map(|s| s.memory as f64 / total).collect();
            chart(&mut columns[1], &format!("Memory, {period}"), &size(vm.memory_total), &memory, colors.memory);
        });
    }

    fn details(&self, ui: &mut Ui, snapshot: &Snapshot) {
        let Some(name) = &self.usage.selected else {
            return;
        };

        ui.label(RichText::new(format!("Inside {name}")).font(theme::semibold(16.0)));
        let running = snapshot.rows.iter().any(|row| &row.distro.name == name && row.distro.running);
        match snapshot.details.as_ref().filter(|details| &details.distro == name) {
            _ if !running => {
                ui.weak(format!("{name} is stopped. Start it to see its programs and ports."));
            }
            None => {
                let error =
                    snapshot.rows.iter().find(|row| &row.distro.name == name).and_then(|row| row.error.as_ref());
                match error {
                    Some(error) => ui.label(format!("{name} could not be measured: {error}")),
                    None => ui.weak("Measuring..."),
                };
            }
            Some(details) => ui.columns(2, |columns| {
                programs(&mut columns[0], details);
                ports(&mut columns[1], details);
            }),
        }
    }
}

fn programs(ui: &mut Ui, details: &Details) {
    widgets::card(ui, |ui| {
        ui.strong("Top programs by memory");
        if details.processes.is_empty() {
            ui.weak("Not available: ps is not installed.");
            return;
        }

        widgets::table_header(ui, &PROCESSES);
        ui.spacing_mut().item_spacing.y = 0.0;
        for process in &details.processes {
            widgets::table_row(ui, &process.name, &PROCESSES, false, |ui, column| match column {
                0 => widgets::text(ui, &process.name),
                1 => widgets::text(ui, process.pid.to_string()),
                2 => widgets::text(ui, format::size(Some(process.memory))),
                _ => widgets::text(ui, format!("{:.1}%", process.cpu_percent)),
            });
        }
    });
}

fn ports(ui: &mut Ui, details: &Details) {
    widgets::card(ui, |ui| {
        ui.strong("Listening ports");
        if details.ports.is_empty() {
            ui.weak("No program is listening, or ss is not installed.");
            return;
        }

        widgets::table_header(ui, &PORTS);
        ui.spacing_mut().item_spacing.y = 0.0;
        for port in &details.ports {
            let name = format!("{} {}", port.protocol, port.port);
            widgets::table_row(ui, &name, &PORTS, false, |ui, column| match column {
                0 => widgets::text(ui, &name),
                1 => widgets::text(ui, if port.on_all_interfaces() { "All interfaces" } else { &port.address }),
                2 => widgets::text(ui, port.owner()),
                _ if port.opens_in_browser() => {
                    let url = format!("http://localhost:{}", port.port);
                    if ui.link("Open").on_hover_text(&url).clicked() {
                        // A browser that does not open is plain to see.
                        let _ = platform::open(&url);
                    }
                }
                _ => {}
            });
        }
    });
}

/// What the memory of the virtual machine is used for, and what Windows sees of it.
fn memory(ui: &mut Ui, vm: &VmUsage, windows: Option<u64>) {
    let colors = theme::palette(ui);
    let parts = [
        ("Programs", vm.memory_used(), colors.memory),
        ("Cache", vm.memory_cache, colors.memory.gamma_multiply(0.45)),
        ("Free", vm.memory_free, colors.track),
    ];
    ui.strong("Memory of the virtual machine");
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
    let mut left = bar.left();
    for (_, bytes, color) in parts {
        let width = bar.width() * (bytes as f64 / vm.memory_total.max(1) as f64) as f32;
        let part = Rect::from_min_size(pos2(left, bar.top()), vec2(width, bar.height()));
        // A gap keeps the parts apart where their colours are close.
        ui.painter().rect_filled(part.shrink2(vec2(1.0_f32.min(width / 2.0), 0.0)), 2.0, color);
        left += width;
    }
    ui.horizontal_wrapped(|ui| {
        for (name, bytes, color) in parts {
            widgets::dot(ui, color);
            ui.label(format!("{name} {}", format::size(Some(bytes))));
        }
        ui.weak(format!("of {}", format::size(Some(vm.memory_total))));
    });
    let windows = windows.map_or(String::new(), |bytes| {
        format!(" Windows currently sees {} for it (vmmemWSL in Task Manager).", format::size(Some(bytes)))
    });
    ui.weak(format!(
        "Cache is file data Linux keeps to work faster. It is freed when programs need it, but Windows cannot use it \
         meanwhile.{windows}"
    ));
}

/// The distributions together: "2 of 3 running · 41 processes · 12 GB of disk files · 120 GB free on C:"
fn summary(snapshot: &Snapshot) -> String {
    let rows = &snapshot.rows;
    let running = rows.iter().filter(|row| row.distro.running).count();
    let processes: u32 = rows.iter().filter_map(|row| row.processes).sum();
    let mut parts = vec![format!("{running} of {} running", rows.len()), format!("{processes} processes")];
    let files: u64 = rows.iter().filter_map(|row| row.distro.disk_bytes).sum();
    if files > 0 {
        parts.push(format!("{} of disk files", format::size(Some(files))));
    }
    let mut drives: Vec<(&String, u64)> =
        rows.iter().filter_map(|row| Some((row.host_drive.as_ref()?, row.host_free?))).collect();
    drives.sort();
    drives.dedup_by_key(|(drive, _)| *drive);
    parts.extend(drives.iter().map(|(drive, free)| format!("{} free on {drive}", format::size(Some(*free)))));
    parts.join(" · ")
}

pub fn tile(ui: &mut Ui, title: &str, value: &str, add: impl FnOnce(&mut Ui)) {
    widgets::card(ui, |ui| {
        ui.weak(title);
        ui.label(RichText::new(value).font(theme::semibold(22.0)));
        add(ui);
    });
}

/// A line of values from 0 to 1, the newest at the right edge.
fn chart(ui: &mut Ui, title: &str, top: &str, values: &[f64], color: Color32) {
    widgets::card(ui, |ui| {
        ui.weak(title);
        let colors = theme::palette(ui);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 90.0), Sense::hover());
        let painter = ui.painter_at(area);
        for part in [0.0, 0.5, 1.0] {
            let y = egui::lerp(area.bottom() - 0.5..=area.top() + 0.5, part);
            painter.hline(area.x_range(), y, Stroke::new(1.0, colors.stroke));
        }
        painter.text(
            area.left_top() + vec2(2.0, 3.0),
            egui::Align2::LEFT_TOP,
            top,
            FontId::proportional(11.0),
            colors.muted,
        );

        let step = area.width() / (HISTORY - 1) as f32;
        let point = |(age, value): (usize, &f64)| {
            pos2(area.right() - age as f32 * step, egui::lerp(area.bottom()..=area.top(), *value as f32))
        };
        let points: Vec<_> = values.iter().rev().enumerate().map(point).collect();
        for pair in points.windows(2) {
            // The filled area under the line, one strip per step.
            let strip = [pair[1], pair[0], pos2(pair[0].x, area.bottom()), pos2(pair[1].x, area.bottom())];
            painter.add(Shape::convex_polygon(strip.to_vec(), color.gamma_multiply(0.15), Stroke::NONE));
        }
        if let [only] = points[..] {
            painter.rect_filled(Rect::from_center_size(only, vec2(4.0, 4.0)), 2.0, color);
        }
        painter.add(Shape::line(points, Stroke::new(1.5, color)));
    });
}
