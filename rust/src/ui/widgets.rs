//! Small pieces the pages share.

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Label, Layout, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};

use super::theme;

const ROW_HEIGHT: f32 = 38.0;

/// A row that starts at the right edge. Only as high as a button: the layout alone would take all
/// of the free height.
pub fn right_aligned<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), add)
}

/// A page in the sidebar, or a command in the palette. The icon and the count can be empty;
/// `narrow` leaves only the icon.
pub fn nav_item(ui: &mut Ui, icon: &str, text: &str, badge: &str, selected: bool, narrow: bool) -> Response {
    let colors = theme::palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(accesskit_role(), true, selected, text));
    fill_row(ui, rect, &response, selected);
    if selected {
        let bar = Rect::from_center_size(rect.left_center() + vec2(2.0, 0.0), vec2(3.0, 16.0));
        ui.painter().rect_filled(bar, 2.0, colors.accent);
    }

    let painter = ui.painter();
    let icon = if theme::has_icons() { icon } else { "" };
    let mut left = rect.left_center() + vec2(14.0, 0.0);
    if narrow {
        // Without the icon font, the first letters have to do.
        let (text, font) =
            if icon.is_empty() { (&text[..2], FontId::proportional(14.0)) } else { (icon, theme::icon(16.0)) };
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, font, colors.text);
        return response;
    }
    if !icon.is_empty() {
        painter.text(left, egui::Align2::LEFT_CENTER, icon, theme::icon(15.0), colors.secondary);
        left.x += 26.0;
    }
    painter.text(left, egui::Align2::LEFT_CENTER, text, FontId::proportional(14.0), colors.text);
    let right = rect.right_center() - vec2(10.0, 0.0);
    painter.text(right, egui::Align2::RIGHT_CENTER, badge, FontId::proportional(12.0), colors.muted);
    response
}

fn accesskit_role() -> egui::accesskit::Role {
    egui::accesskit::Role::ListItem
}

/// The column titles of a table.
pub fn table_header(ui: &mut Ui, columns: &[(&str, f32)]) {
    let color = theme::palette(ui).muted;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    for ((title, _), cell) in columns.iter().zip(cells(rect, columns)) {
        let text = RichText::new(*title).size(12.0).color(color);
        cell_ui(ui, cell, |ui| ui.add(Label::new(text).truncate().selectable(false)));
    }
}

/// The column a table is sorted by; none keeps the order it came in.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Sort {
    pub column: Option<usize>,
    pub descending: bool,
}

/// `table_header` whose titles sort the table; a second click turns the order around.
pub fn sort_header(ui: &mut Ui, columns: &[(&str, f32)], sort: &mut Sort) {
    let color = theme::palette(ui).muted;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    for (index, ((title, _), cell)) in columns.iter().zip(cells(rect, columns)).enumerate() {
        let sorted = sort.column == Some(index);
        let mark = match (sorted, sort.descending) {
            (false, _) => "",
            (true, false) => " \u{23F6}",
            (true, true) => " \u{23F7}",
        };
        let text = RichText::new(format!("{title}{mark}")).size(12.0).color(color);
        let clicked = cell_ui(ui, cell, |ui| {
            let label = ui.add(Label::new(text).truncate().selectable(false).sense(Sense::click()));
            label.on_hover_text(format!("Sort by {}", title.to_lowercase())).clicked()
        });
        if clicked {
            *sort = Sort { column: Some(index), descending: sorted && !sort.descending };
        }
    }
}

/// A row that can be clicked and selected as a whole. `label` is what a screen reader says.
pub fn table_row(
    ui: &mut Ui,
    label: &str,
    columns: &[(&str, f32)],
    selected: bool,
    mut cell: impl FnMut(&mut Ui, usize),
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::selected(accesskit_role(), true, selected, label));
    if ui.is_rect_visible(rect) {
        fill_row(ui, rect, &response, selected);
        for (index, area) in cells(rect, columns).enumerate() {
            cell_ui(ui, area, |ui| cell(ui, index));
        }
    }
    response
}

/// Text in a table cell: one line, shortened when it does not fit.
pub fn text(ui: &mut Ui, text: impl Into<RichText>) {
    ui.add(Label::new(text.into()).truncate().selectable(false));
}

fn fill_row(ui: &Ui, rect: Rect, response: &Response, selected: bool) {
    let colors = theme::palette(ui);
    let fill = match (selected, response.hovered()) {
        (true, _) => colors.selected,
        (false, true) => colors.hover,
        (false, false) => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, CornerRadius::same(5), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.0, colors.accent), StrokeKind::Inside);
    }
}

/// Splits a row by the columns' shares of the width.
fn cells<'a>(row: Rect, columns: &'a [(&str, f32)]) -> impl Iterator<Item = Rect> + 'a {
    let total: f32 = columns.iter().map(|(_, share)| share).sum();
    let row = row.shrink2(vec2(10.0, 0.0));
    let mut left = row.left();
    columns.iter().map(move |(_, share)| {
        let width = row.width() * share / total;
        let cell = Rect::from_min_size(pos2(left, row.top()), vec2(width - 8.0, row.height()));
        left += width;
        cell
    })
}

fn cell_ui<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut cell = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    cell.set_clip_rect(rect.intersect(ui.clip_rect()));
    add(&mut cell)
}

/// A bordered area that groups related things.
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let colors = theme::palette(ui);
    egui::Frame::new()
        .fill(colors.card)
        .stroke(Stroke::new(1.0, colors.stroke))
        .corner_radius(8)
        .inner_margin(12)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The button most people want: white on the accent colour.
pub fn primary_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    let colors = theme::palette(ui);
    let label = if enabled { RichText::new(text).color(Color32::WHITE) } else { RichText::new(text) };
    let button = egui::Button::new(label);
    ui.add_enabled(enabled, if enabled { button.fill(colors.accent_button) } else { button })
}

pub fn dot(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
}

/// A bar filled up to `percent`.
pub fn meter(ui: &mut Ui, percent: f64, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, 3.0, theme::palette(ui).track);
    let filled = Rect::from_min_size(rect.min, vec2(rect.width() * (percent / 100.0) as f32, rect.height()));
    ui.painter().rect_filled(filled, 3.0, color);
}

/// A message in place of a page's content.
pub fn placeholder(ui: &mut Ui, title: &str, text: &str) {
    ui.add_space(60.0);
    ui.vertical_centered(|ui| {
        ui.label(RichText::new(title).font(theme::semibold(18.0)));
        ui.weak(text);
    });
}
