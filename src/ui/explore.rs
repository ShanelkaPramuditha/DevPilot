//! The explorer of the Storage page: what fills a drive, a folder or a distribution.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eframe::egui::{
    self, Align2, Color32, FontId, Rect, RichText, Role, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui,
    WidgetInfo, pos2, vec2,
};

use super::widgets::{self, Badge, Item};
use super::{App, Message, icons, theme};
use crate::core::{format, treemap};
use crate::explore::{self, Kind, Node, Progress, Scan, Way, linux};
use crate::platform::{self, Drive, Pick};
use crate::wsl::storage::docker_disk;

const FOLDERS: [(&str, f32); 4] = [("Name", 4.0), ("Size", 1.0), ("Share", 0.8), ("", 1.6)];
const FILES: [(&str, f32); 3] = [("Name", 2.2), ("Size", 0.8), ("Folder", 3.0)];

/// How many of the largest files are listed.
const LARGEST: usize = 200;

struct Running {
    place: String,
    progress: Arc<Progress>,
}

#[derive(Default)]
pub struct Explorer {
    /// Nothing until they were read.
    drives: Option<Vec<Drive>>,
    /// The folder typed by the user.
    folder: String,
    running: Option<Running>,
    scan: Option<Scan>,
    /// The ways to the largest files.
    largest: Vec<Way>,
    show_largest: bool,
    /// The folder that is open.
    open: Way,
    selected: Option<Way>,
}

/// What to scan.
#[derive(Clone)]
enum Target {
    Folder(PathBuf),
    Distro(String),
}

/// What was clicked.
enum Click {
    Scan(Target),
    Browse,
    Stop,
    Leave,
    Open(Way),
    Select(Way),
    ShowLargest(bool),
    Show(PathBuf),
    Delete(Way),
}

impl App {
    pub(super) fn load_drives(&self, ctx: &egui::Context) {
        self.work(ctx, |_| {
            let drives = platform::drives();
            Message::Then(Box::new(|app, _| app.storage.explorer.drives = Some(drives)))
        });
    }

    pub(super) fn explore_page(&mut self, ui: &mut Ui) {
        let idle = self.busy.is_none();
        let running: Vec<String> = self.own_distros().filter(|d| d.running).map(|d| d.name.clone()).collect();
        let explorer = &mut self.storage.explorer;
        let click = if let Some(running) = &explorer.running {
            scanning(ui, running)
        } else if let Some(scan) = &explorer.scan {
            explorer.result(ui, scan, idle)
        } else {
            explorer.start_page(ui, &running)
        };

        let ctx = ui.ctx().clone();
        let explorer = &mut self.storage.explorer;
        match click {
            None => {}
            Some(Click::Scan(target)) => self.scan(&ctx, target),
            Some(Click::Browse) => self.pick(&ctx, Pick::Folder, "Choose a folder to explore", |app, folder| {
                app.storage.explorer.folder = folder.to_string_lossy().into_owned();
            }),
            Some(Click::Stop) => {
                if let Some(running) = explorer.running.take() {
                    running.progress.cancel.store(true, Ordering::Relaxed);
                }
            }
            Some(Click::Leave) => explorer.scan = None,
            Some(Click::Open(way)) => {
                (explorer.open, explorer.selected, explorer.show_largest) = (way, None, false);
            }
            Some(Click::Select(way)) => explorer.selected = Some(way),
            Some(Click::ShowLargest(on)) => (explorer.show_largest, explorer.selected) = (on, None),
            Some(Click::Show(path)) => {
                if let Err(error) = platform::show_file(&path) {
                    self.error = Some(error);
                }
            }
            Some(Click::Delete(way)) => self.delete(way),
        }
    }

    fn scan(&mut self, ctx: &egui::Context, target: Target) {
        let place = match &target {
            Target::Folder(folder) => folder.display().to_string(),
            Target::Distro(name) => name.clone(),
        };
        let progress = Arc::new(Progress::default());
        let explorer = &mut self.storage.explorer;
        explorer.running = Some(Running { place, progress: progress.clone() });
        explorer.scan = None;
        self.work(ctx, move |wsl| {
            let result = match &target {
                Target::Folder(folder) => explore::scan(folder, &progress),
                Target::Distro(name) => linux::scan(wsl, name, &progress),
            };
            Message::Then(Box::new(move |app, _| app.scanned(&progress, result)))
        });
    }

    /// Takes the result, unless that scan was stopped meanwhile.
    fn scanned(&mut self, progress: &Arc<Progress>, result: Result<Option<Scan>, String>) {
        let explorer = &mut self.storage.explorer;
        if !explorer.running.as_ref().is_some_and(|running| Arc::ptr_eq(&running.progress, progress)) {
            return;
        }
        explorer.running = None;
        match result {
            Ok(scan) => {
                (explorer.open, explorer.selected, explorer.show_largest) = (Way::new(), None, false);
                explorer.largest = scan.as_ref().map(|scan| scan.tree.largest(LARGEST)).unwrap_or_default();
                explorer.scan = scan;
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn delete(&mut self, way: Way) {
        let Some(scan) = &self.storage.explorer.scan else { return };
        let Some((path, node)) = scan.path(&way).zip(scan.tree.at(&way)) else { return };
        // Not from the list on the Installed page, which is empty when WSL does not answer.
        let mut wsl_files = platform::distro_folders();
        wsl_files.extend(docker_disk(&platform::local_data()).map(|(file, _)| ("Docker Desktop".into(), file)));
        let home = std::env::home_dir().into_iter().collect::<Vec<_>>();
        if let Some(reason) = explore::why_keep(&path, &wsl_files, &platform::system_folders(), &home) {
            return self.inform("This is better kept", &format!("{}\n\n{reason}", path.display()));
        }

        let (name, size) = (node.name.to_string(), format::size(Some(node.bytes)));
        let everything = if node.kind == Kind::Folder { " with everything in it" } else { "" };
        let text = format!(
            "{}{everything} is moved to the Recycle Bin. The space is free once you empty it. What is too large for \
             the Recycle Bin is deleted for good.",
            path.display()
        );
        self.ask(&format!("Delete {name} ({size})?"), &text, "Move to Recycle Bin", move |app, ctx| {
            let target = path.clone();
            let busy = format!("Moving {name} to the Recycle Bin...");
            app.operate(
                ctx,
                &busy,
                move |_| platform::recycle(&target),
                move |app, _, ()| {
                    app.status = format!("Moved {name} to the Recycle Bin.");
                    app.storage.explorer.forget(&path, &way);
                },
            );
        });
    }
}

impl Explorer {
    /// Takes something that was deleted out of the result.
    fn forget(&mut self, path: &Path, way: &Way) {
        let Some(scan) = &mut self.scan else { return };
        // There can be another result by now.
        if scan.path(way).as_deref() != Some(path) {
            return;
        }
        let open = scan.path(&self.open);
        scan.tree.remove(way);
        self.largest = scan.tree.largest(LARGEST);
        self.selected = None;
        // The order may have changed, so the open folder is looked up again.
        if scan.path(&self.open) != open {
            self.open = way[..way.len() - 1].to_vec();
            if scan.path(&self.open) != path.parent().map(PathBuf::from) {
                self.open.clear();
            }
        }
    }

    fn start_page(&mut self, ui: &mut Ui, distros: &[String]) -> Option<Click> {
        let mut click = None;
        widgets::card(ui, |ui| {
            ui.label(
                "Choose a drive, a folder or a running distribution to see what fills it. A whole drive can take a few \
                 minutes.",
            );
            ui.add_space(6.0);
            widgets::right_aligned(ui, |ui| {
                let folder = PathBuf::from(self.folder.trim());
                let ready = folder.is_absolute();
                if widgets::primary_button(ui, icons::SEARCH, "Scan", "Scan the folder", ready).clicked() {
                    click = Some(Click::Scan(Target::Folder(folder.clone())));
                }
                if ui.button("Browse...").clicked() {
                    click = Some(Click::Browse);
                }
                let field = TextEdit::singleline(&mut self.folder).hint_text("A folder").desired_width(f32::INFINITY);
                let field = ui.add(field);
                if field.lost_focus() && ready && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    click = Some(Click::Scan(Target::Folder(folder)));
                }
            });
        });
        ui.add_space(4.0);
        // Otherwise the distributions would move when the drives appear, just as they are clicked.
        let Some(drives) = &self.drives else {
            ui.spinner();
            return click;
        };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for drive in drives {
                let used = drive.total.saturating_sub(drive.free);
                let detail = format!("{} used, {} free", format::size(Some(used)), format::size(Some(drive.free)));
                let name = drive.root.trim_end_matches('\\');
                let item = Item {
                    label: &format!("Drive {name}, {detail}"),
                    selected: false,
                    badge: Badge::Icon(icons::DISK),
                    title: name,
                    chips: &[],
                    detail: &detail,
                };
                widgets::item(ui, &item, |ui| {
                    if widgets::icon_button(ui, icons::SEARCH, "Scan", &format!("Scan {name}"), true).clicked() {
                        click = Some(Click::Scan(Target::Folder(PathBuf::from(&drive.root))));
                    }
                    ui.scope(|ui| {
                        ui.set_max_width(160.0);
                        let percent = 100.0 * used as f64 / drive.total.max(1) as f64;
                        let colors = theme::palette(ui);
                        widgets::meter(ui, percent, if percent > 90.0 { colors.warning } else { colors.accent });
                    });
                });
            }
            for name in distros {
                let item = Item {
                    label: &format!("The files of {name}"),
                    selected: false,
                    badge: Badge::Letter(name, widgets::distro_color(name)),
                    title: name,
                    chips: &[],
                    detail: "The files in this distribution",
                };
                widgets::item(ui, &item, |ui| {
                    if widgets::icon_button(ui, icons::SEARCH, "Scan", &format!("Scan {name}"), true).clicked() {
                        click = Some(Click::Scan(Target::Distro(name.clone())));
                    }
                });
            }
        });
        click
    }

    fn result(&self, ui: &mut Ui, scan: &Scan, idle: bool) -> Option<Click> {
        let mut click = None;
        let Some(open) = scan.tree.at(&self.open) else { return Some(Click::Leave) };
        let selected = self.selected.as_ref().and_then(|way| Some((way, scan.tree.at(way)?, scan.path(way)?)));

        ui.horizontal(|ui| {
            for (on, title) in [(false, "Folders"), (true, "Largest Files")] {
                if ui.selectable_label(self.show_largest == on, title).clicked() {
                    click = Some(Click::ShowLargest(on));
                }
            }
            widgets::right_aligned(ui, |ui| {
                if widgets::icon_button(ui, icons::SEARCH, "New Scan", "", true).clicked() {
                    click = Some(Click::Leave);
                }
                if widgets::icon_button(ui, icons::REFRESH, "Scan Again", "", true).clicked() {
                    let folder = || Target::Folder(scan.root.clone());
                    click = Some(Click::Scan(scan.distro.clone().map_or_else(folder, Target::Distro)));
                }
            });
        });
        if !self.show_largest {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for depth in 0..=self.open.len() {
                    let way = &self.open[..depth];
                    let name = scan.tree.at(way).map(|node| &*node.name).unwrap_or_default();
                    if depth == self.open.len() {
                        ui.strong(name);
                    } else {
                        if ui.link(name).clicked() {
                            click = Some(Click::Open(way.to_vec()));
                        }
                        ui.weak("›");
                    }
                }
                ui.weak(format!("· {}", format::size(Some(open.bytes))));
            });
        }
        if scan.unreadable > 0 {
            let count = scan.unreadable;
            let text = if count == 1 { "One folder".into() } else { format!("{count} folders") };
            ui.weak(format!("{text} could not be read, so more space is in use than shown here."));
        }

        if scan.distro.is_none() && scan.root.parent().is_none() {
            ui.weak("Windows keeps some of its files in several folders at once. They are counted in each of them.");
        }

        ui.horizontal(|ui| {
            let is_folder = selected.as_ref().is_some_and(|(_, node, _)| node.kind == Kind::Folder);
            if widgets::icon_button(ui, icons::FOLDER, "Open", "Open the selected folder", is_folder).clicked()
                && let Some((way, ..)) = &selected
            {
                click = Some(Click::Open(way.to_vec()));
            }
            if widgets::icon_button(ui, icons::OPEN, "Show in File Explorer", "", selected.is_some()).clicked()
                && let Some((.., path)) = &selected
            {
                click = Some(Click::Show(path.clone()));
            }
            // Nothing in Linux could be brought back.
            if scan.distro.is_none()
                && widgets::icon_button(ui, icons::TRASH, "Delete...", "", idle && selected.is_some()).clicked()
                && let Some((way, ..)) = &selected
            {
                click = Some(Click::Delete(way.to_vec()));
            }
            if let Some((_, node, _)) = &selected {
                widgets::text(ui, format!("{} · {}", node.name, format::size(Some(node.bytes))));
            }
        });
        ui.add_space(4.0);

        let picked = if self.show_largest { self.files(ui, scan) } else { self.folders(ui, open) };
        click.or(picked)
    }

    fn folders(&self, ui: &mut Ui, open: &Node) -> Option<Click> {
        let mut click = None;
        if open.children.is_empty() {
            widgets::placeholder(ui, icons::FOLDER, "Nothing is in this folder", "");
            return None;
        }
        // Without much room, the list is worth more than the map.
        let height = (ui.available_height() * 0.5).floor();
        if height >= 130.0 {
            click = self.map(ui, open, height);
            ui.add_space(6.0);
        }
        widgets::table_header(ui, &FOLDERS);
        rows(ui, open.children.len(), |ui, index| {
            let node = &open.children[index];
            let way: Way = self.open.iter().copied().chain([index]).collect();
            let percent = 100.0 * node.bytes as f64 / open.bytes.max(1) as f64;
            let size = format::size(Some(node.bytes));
            let what = if node.kind == Kind::Folder { "folder, " } else { "" };
            let label = format!("{}, {what}{size}", node.name);
            let row = widgets::table_row(ui, &label, &FOLDERS, self.selected.as_ref() == Some(&way), |ui, column| {
                let colors = theme::palette(ui);
                match column {
                    0 => {
                        let icon = if node.kind == Kind::Folder { icons::FOLDER } else { "" };
                        let place = egui::vec2(20.0, 20.0);
                        ui.add_sized(
                            place,
                            egui::Label::new(RichText::new(icon).font(theme::icon(17.0)).color(colors.accent_text)),
                        );
                        widgets::text(ui, &*node.name);
                    }
                    1 => widgets::text(ui, &size),
                    2 => widgets::text(ui, format!("{percent:.0}%")),
                    _ => widgets::meter(ui, percent, colors.accent),
                }
            });
            match node.kind {
                Kind::Folder if row.double_clicked() => click = Some(Click::Open(way)),
                Kind::Rest => {}
                _ if row.clicked() => click = Some(Click::Select(way)),
                _ => {}
            }
        });
        click
    }

    /// Draws the open folder as blocks, with what is in its folders as blocks in them.
    fn map(&self, ui: &mut Ui, open: &Node, height: f32) -> Option<Click> {
        let (area, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let label = "Map of the folder. The list below shows the same.";
        response.widget_info(|| WidgetInfo::labeled(Role::Canvas, true, label));
        let mut blocks = Vec::new();
        place(open, area, &mut self.open.clone(), &mut blocks);

        let painter = ui.painter_at(area);
        for block in &blocks {
            let color = match block.kind {
                Kind::Rest => MAP_REST,
                // What is deeper is a little lighter, so its edges can be seen.
                _ => MAP[block.way[self.open.len()] % MAP.len()]
                    .lerp_to_gamma(Color32::WHITE, 0.06 * block.depth.min(3) as f32),
            };
            painter.rect(block.rect, 2.0, color, Stroke::new(1.0, theme::palette(ui).card), StrokeKind::Inside);
            if block.rect.width() > 46.0 && block.rect.height() > 18.0 {
                let place = block.rect.min + vec2(5.0, 3.0);
                let text = painter.with_clip_rect(block.rect.shrink(3.0).intersect(area));
                text.text(place, Align2::LEFT_TOP, &block.name, FontId::proportional(12.0), Color32::WHITE);
            }
        }
        if let Some(block) = blocks.iter().find(|block| self.selected.as_ref() == Some(&block.way)) {
            painter.rect_stroke(block.rect, 2.0, Stroke::new(3.0, Color32::WHITE), StrokeKind::Inside);
        }

        // The last one that contains the pointer is the deepest.
        let pointer = response.interact_pointer_pos().or(response.hover_pos())?;
        let block = blocks.into_iter().rfind(|block| block.rect.contains(pointer))?;
        let response = response.on_hover_text(format!("{} · {}", block.name, format::size(Some(block.bytes))));
        match block.kind {
            Kind::Folder if response.double_clicked() => Some(Click::Open(block.way)),
            Kind::Rest => None,
            _ if response.double_clicked() => Some(Click::Open(block.way[..block.way.len() - 1].to_vec())),
            _ if response.clicked() => Some(Click::Select(block.way)),
            _ => None,
        }
    }

    fn files(&self, ui: &mut Ui, scan: &Scan) -> Option<Click> {
        let mut click = None;
        if self.largest.is_empty() {
            widgets::placeholder(ui, icons::GOOD, "There are no large files", "");
            return None;
        }
        widgets::table_header(ui, &FILES);
        rows(ui, self.largest.len(), |ui, index| {
            let way = &self.largest[index];
            let Some((node, path)) = scan.tree.at(way).zip(scan.path(way)) else { return };
            let size = format::size(Some(node.bytes));
            let folder = path.parent().map(|folder| folder.display().to_string()).unwrap_or_default();
            let label = format!("{}, {size}, in {folder}", node.name);
            let row = widgets::table_row(ui, &label, &FILES, self.selected.as_ref() == Some(way), |ui, column| {
                widgets::text(ui, [&*node.name, &size, &folder][column]);
            });
            if row.double_clicked() {
                click = Some(Click::Open(way[..way.len() - 1].to_vec()));
            } else if row.clicked() {
                click = Some(Click::Select(way.clone()));
            }
        });
        click
    }
}

/// Colours that white text can be read on.
const MAP: [Color32; 8] = [
    Color32::from_rgb(0x3F, 0x51, 0xB5),
    Color32::from_rgb(0x00, 0x6E, 0x64),
    Color32::from_rgb(0xA0, 0x3A, 0x1E),
    Color32::from_rgb(0x7B, 0x2F, 0x8E),
    Color32::from_rgb(0x2E, 0x6B, 0x2F),
    Color32::from_rgb(0x8A, 0x55, 0x00),
    Color32::from_rgb(0x1C, 0x62, 0x91),
    Color32::from_rgb(0xA0, 0x2A, 0x55),
];
const MAP_REST: Color32 = Color32::from_rgb(0x5A, 0x62, 0x70);

struct Block {
    rect: Rect,
    way: Way,
    kind: Kind,
    name: String,
    bytes: u64,
    /// How many folders below the open one.
    depth: usize,
}

/// Places the children of a folder in an area, and theirs in them while there is room.
fn place(folder: &Node, area: Rect, way: &mut Way, blocks: &mut Vec<Block>) {
    fn place_in(folder: &Node, area: Rect, way: &mut Way, depth: usize, blocks: &mut Vec<Block>) {
        let sizes: Vec<u64> = folder.children.iter().map(|child| child.bytes).collect();
        let areas = treemap::layout(&sizes, [area.left(), area.top(), area.width(), area.height()]);
        for (index, (child, [left, top, width, height])) in folder.children.iter().zip(areas).enumerate() {
            // Too small to see or to click.
            if width < 4.0 || height < 4.0 {
                continue;
            }
            let rect = Rect::from_min_size(pos2(left, top), vec2(width, height));
            way.push(index);
            let (name, kind, bytes) = (child.name.to_string(), child.kind, child.bytes);
            blocks.push(Block { rect, way: way.clone(), kind, name, bytes, depth });
            // The name of the folder stays above what is in it.
            let inside = Rect::from_min_max(rect.min + vec2(3.0, 20.0), rect.max - vec2(3.0, 3.0));
            if inside.width() > 24.0 && inside.height() > 16.0 {
                place_in(child, inside, way, depth + 1, blocks);
            }
            way.pop();
        }
    }
    place_in(folder, area, way, 0, blocks);
}

/// A list that only draws the rows in view.
fn rows(ui: &mut Ui, count: usize, mut row: impl FnMut(&mut Ui, usize)) {
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::vertical().auto_shrink(false).show_rows(ui, widgets::ROW_HEIGHT, count, |ui, range| {
        range.for_each(|index| row(ui, index));
    });
}

fn scanning(ui: &mut Ui, running: &Running) -> Option<Click> {
    let files = running.progress.files.load(Ordering::Relaxed);
    let bytes = running.progress.bytes.load(Ordering::Relaxed);
    // A distribution only answers at the end.
    let text = match files {
        0 => "This can take a few minutes.".into(),
        _ => format!("{files} files, {} so far", format::size(Some(bytes))),
    };
    widgets::placeholder(ui, "", &format!("Scanning {}...", running.place), &text);
    ui.add_space(10.0);
    let stop =
        ui.vertical_centered(|ui| widgets::icon_button(ui, icons::STOP, "Stop", "Stop the scan", true).clicked());
    ui.ctx().request_repaint_after(Duration::from_millis(200));
    stop.inner.then_some(Click::Stop)
}
