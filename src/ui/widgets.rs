//! Small pieces the pages share.

use eframe::egui::{
    self, Align, Align2, Button, Color32, ComboBox, FontId, Label, Layout, Rect, Response, RichText, Role, ScrollArea,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};

use super::{icons, theme};

pub const ROW_HEIGHT: f32 = 38.0;
const RADIUS: f32 = 8.0;
const CARD_RADIUS: f32 = 12.0;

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
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(accesskit_role(), true, selected, text));
    let fill = match (selected, response.hovered()) {
        (true, _) => colors.accent.gamma_multiply(0.14),
        (false, true) => colors.hover,
        (false, false) => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, RADIUS, fill);
    focus_ring(ui, rect, &response);

    let painter = ui.painter();
    let color = if selected { colors.accent_text } else { colors.secondary };
    if narrow {
        painter.text(rect.center(), Align2::CENTER_CENTER, icon, theme::icon(20.0), color);
        return response;
    }
    let mut left = rect.left_center() + vec2(12.0, 0.0);
    if !icon.is_empty() {
        painter.text(left, Align2::LEFT_CENTER, icon, theme::icon(18.0), color);
        left.x += 28.0;
    }
    let (font, color) =
        if selected { (theme::semibold(14.0), color) } else { (FontId::proportional(14.0), colors.text) };
    painter.text(left, Align2::LEFT_CENTER, text, font, color);
    let right = rect.right_center() - vec2(12.0, 0.0);
    painter.text(right, Align2::RIGHT_CENTER, badge, FontId::proportional(12.0), colors.muted);
    response
}

/// The picture at the start of an `Item`.
pub enum Badge<'a> {
    /// The first letter of a name, on the colour of what it belongs to.
    Letter(&'a str, Color32),
    Icon(&'a str),
}

/// One thing in a list, with what can be done with it at the right.
pub struct Item<'a> {
    /// What a screen reader says.
    pub label: &'a str,
    pub selected: bool,
    pub badge: Badge<'a>,
    pub title: &'a str,
    /// Short words beside the title, each in its colour.
    pub chips: &'a [(&'a str, Color32)],
    pub detail: &'a str,
}

/// Draws an item as a card. `actions` come from the right edge inwards.
pub fn item(ui: &mut Ui, item: &Item, actions: impl FnOnce(&mut Ui)) -> Response {
    let colors = theme::palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 68.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(accesskit_role(), true, item.selected, item.label));
    if !ui.is_rect_visible(rect) {
        return response;
    }

    // Also while the pointer is over one of the actions.
    let hovered = response.enabled() && ui.rect_contains_pointer(rect);
    let border = if item.selected { colors.accent } else { colors.stroke };
    ui.painter().rect_filled(rect, CARD_RADIUS, if hovered { colors.hover } else { colors.card });
    ui.painter().rect_stroke(rect, CARD_RADIUS, Stroke::new(1.0, border), StrokeKind::Inside);
    focus_ring(ui, rect, &response);

    let inner = rect.shrink2(vec2(14.0, 10.0));
    let badge = Rect::from_center_size(pos2(inner.left() + 20.0, inner.center().y), vec2(40.0, 40.0));
    draw_badge(ui, badge, &item.badge);

    let layout = Layout::right_to_left(Align::Center);
    let mut right = ui.new_child(UiBuilder::new().id_salt(response.id).max_rect(inner).layout(layout));
    actions(&mut right);
    let end = right.min_rect().left() - 12.0;

    let text = Rect::from_min_max(pos2(badge.right() + 14.0, inner.top() + 1.0), pos2(end, inner.bottom() - 1.0));
    let (title, detail) = text.split_top_bottom_at_fraction(0.54);
    cell_ui(ui, title, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let chips: f32 = item.chips.iter().map(|(text, _)| 24.0 + 6.5 * text.chars().count() as f32).sum();
        ui.scope(|ui| {
            ui.set_max_width((ui.available_width() - chips).max(60.0));
            let title = RichText::new(item.title).font(theme::semibold(15.0)).color(colors.text);
            ui.add(Label::new(title).truncate().selectable(false));
        });
        for (text, color) in item.chips {
            chip(ui, text, *color);
        }
    });
    cell_ui(ui, detail, |ui| self::text(ui, RichText::new(item.detail).size(13.0).color(colors.secondary)));
    response
}

fn draw_badge(ui: &Ui, rect: Rect, badge: &Badge) {
    let colors = theme::palette(ui);
    let (fill, text, font, color) = match badge {
        Badge::Letter(name, color) => {
            (*color, name.chars().take(1).collect::<String>().to_uppercase(), theme::semibold(19.0), Color32::WHITE)
        }
        Badge::Icon(icon) => {
            (colors.accent.gamma_multiply(0.14), icon.to_string(), theme::icon(21.0), colors.accent_text)
        }
    };
    ui.painter().rect_filled(rect, CARD_RADIUS, fill);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, text, font, color);
}

/// A window over the page, which has to be answered first.
pub fn dialog(ctx: &egui::Context, id: egui::Id) -> egui::Modal {
    let style = ctx.global_style();
    egui::Modal::new(id).frame(egui::Frame::popup(&style).corner_radius(14).inner_margin(22))
}

/// A word on a light patch of its colour.
pub fn chip(ui: &mut Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.into(), FontId::proportional(12.0), color);
    let (rect, response) = ui.allocate_exact_size(vec2(galley.size().x + 16.0, 20.0), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().rect_filled(rect, 10.0, color.gamma_multiply(0.13));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, color);
}

/// A button with a picture. `name` is what a screen reader says, when the text needs its surroundings
/// to be understood; empty for the text itself.
pub fn icon_button(ui: &mut Ui, icon: &str, text: &str, name: &str, enabled: bool) -> Response {
    labelled_button(ui, icon, text, name, enabled, false)
}

/// The button most people want: white on the accent colour.
pub fn primary_button(ui: &mut Ui, icon: &str, text: &str, name: &str, enabled: bool) -> Response {
    labelled_button(ui, icon, text, name, enabled, true)
}

fn labelled_button(ui: &mut Ui, icon: &str, text: &str, name: &str, enabled: bool, primary: bool) -> Response {
    let primary = primary && enabled;
    let paint = |text: RichText| if primary { text.color(Color32::WHITE) } else { text };
    let icon_text = paint(RichText::new(icon).font(theme::icon(16.0)));
    let words = paint(RichText::new(text));
    let button = match (icon.is_empty(), text.is_empty()) {
        (true, _) => Button::new(words),
        (_, true) => Button::new(icon_text),
        _ => Button::new((icon_text, words)),
    };
    let fill = theme::palette(ui).accent_button;
    let response = ui.add_enabled(enabled, if primary { button.fill(fill).stroke(Stroke::NONE) } else { button });
    let name = if name.is_empty() { text } else { name };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    // Also while it cannot be used, as the picture alone does not say what it is.
    if text.is_empty() { response.on_hover_text(name).on_disabled_hover_text(name) } else { response }
}

/// A button with three dots that opens a menu.
pub fn more_menu(ui: &mut Ui, name: &str, add: impl FnOnce(&mut Ui)) {
    let button = ui.menu_button(RichText::new(icons::MORE).font(theme::icon(18.0)), add).response;
    button.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    button.on_hover_text(name);
}

/// An entry of a menu. Returns true when it is chosen, and closes the menu.
pub fn menu_item(ui: &mut Ui, icon: &str, text: &str, enabled: bool) -> bool {
    // An empty picture keeps the texts of a menu in line.
    let icon = RichText::new(if icon.is_empty() { " " } else { icon }).font(theme::icon(16.0));
    let response = ui.add_enabled(enabled, Button::new((icon, text)).frame_when_inactive(false));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, text));
    if response.clicked() {
        ui.close();
    }
    response.clicked()
}

/// An option that is on or off: what it does at the left, a switch at the right. The whole row can be
/// clicked. Returns true when it changed.
pub fn switch(ui: &mut Ui, on: &mut bool, title: &str, hint: &str) -> bool {
    const SIZE: egui::Vec2 = vec2(40.0, 22.0);
    let row = ui.vertical(|ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(if hint.is_empty() { 6.0 } else { 4.0 });
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width() - SIZE.x - 24.0);
            ui.add(Label::new(title).selectable(false));
            if !hint.is_empty() {
                ui.add(Label::new(RichText::new(hint).size(13.0).weak()).selectable(false));
            }
        });
        ui.add_space(4.0);
    });
    let rect = row.response.rect;
    let mut response = ui.interact(rect, ui.make_persistent_id(("switch", title)), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let area = Rect::from_center_size(pos2(rect.right() - SIZE.x / 2.0, rect.center().y), SIZE);
    draw_switch(ui, area, *on, title, &response);
    focus_ring(ui, rect.expand(4.0), &response);
    response.changed()
}

/// A switch in a row of buttons, with a short text before it. `name` is what it is for screen readers.
pub fn small_switch(ui: &mut Ui, on: bool, text: &str, name: &str, hint: &str) -> bool {
    let (area, response) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    draw_switch(ui, area, on, name, &response);
    focus_ring(ui, area.expand(3.0), &response);
    let clicked = response.on_hover_text(hint).clicked();
    ui.add(Label::new(RichText::new(text).size(13.0).weak()).selectable(false));
    clicked
}

fn draw_switch(ui: &Ui, area: Rect, on: bool, name: &str, response: &Response) {
    let (colors, enabled) = (theme::palette(ui), ui.is_enabled());
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, enabled, on, name));
    let position = ui.ctx().animate_bool(response.id, on);
    let (fill, knob) = if on { (colors.accent_button, Color32::WHITE) } else { (colors.card, colors.muted) };
    let border = if on { colors.accent_button } else { colors.muted };
    ui.painter().rect(area, area.height() / 2.0, fill, Stroke::new(1.0, border), StrokeKind::Inside);
    let center = pos2(egui::lerp(area.left() + 11.0..=area.right() - 11.0, position), area.center().y);
    ui.painter().circle_filled(center, 7.0, knob);
}

/// A choice from a list, with its title at the left. Returns true when it changed.
pub fn choose<T: PartialEq + Clone>(ui: &mut Ui, title: &str, value: &mut T, choices: &[(T, &str)]) -> bool {
    let before = value.clone();
    ui.horizontal(|ui| {
        let label = ui.label(title);
        right_aligned(ui, |ui| choices_box(ui, title, 260.0, value, choices).labelled_by(label.id));
    });
    *value != before
}

/// `choose` in a line with other things, which may also run from the right.
pub fn choose_inline<T: PartialEq + Clone>(ui: &mut Ui, title: &str, value: &mut T, choices: &[(T, &str)]) -> bool {
    let before = value.clone();
    if ui.layout().prefer_right_to_left() {
        let list = choices_box(ui, title, 170.0, value, choices);
        let label = ui.weak(title);
        list.labelled_by(label.id);
    } else {
        let label = ui.weak(title);
        choices_box(ui, title, 170.0, value, choices).labelled_by(label.id);
    }
    *value != before
}

/// A choice without a title in view; `name` is what a screen reader says.
pub fn choose_named<T: PartialEq + Clone>(
    ui: &mut Ui,
    name: &str,
    width: f32,
    value: &mut T,
    choices: &[(T, &str)],
) -> bool {
    let before = value.clone();
    let list = choices_box(ui, name, width, value, choices);
    list.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
    list.on_hover_text(name);
    *value != before
}

/// One of several views of a page, with how many things it has.
pub fn tab(ui: &mut Ui, text: &str, count: &str, selected: bool) -> Response {
    let colors = theme::palette(ui);
    let color = if selected { colors.text } else { colors.secondary };
    let title = ui.painter().layout_no_wrap(text.into(), theme::semibold(15.0), color);
    let count = ui.painter().layout_no_wrap(count.into(), FontId::proportional(12.0), colors.muted);
    let gap = if count.size().x > 0.0 { 8.0 } else { 0.0 };
    let size = vec2(title.size().x + gap + count.size().x + 28.0, 38.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, selected, text));
    let fill = match (selected, response.hovered()) {
        (true, _) => colors.selected,
        (false, true) => colors.hover,
        (false, false) => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, RADIUS, fill);
    focus_ring(ui, rect, &response);
    let (left, middle) = (rect.left() + 14.0, rect.center().y);
    let after = left + title.size().x + gap;
    ui.painter().galley(pos2(left, middle - title.size().y / 2.0), title, color);
    ui.painter().galley(pos2(after, middle - count.size().y / 2.0), count, colors.muted);
    response
}

/// A choice of a few short words, all in view.
pub fn segments<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, choices: &[(T, &str)]) {
    let colors = theme::palette(ui);
    let frame = egui::Frame::new()
        .fill(colors.background)
        .stroke(Stroke::new(1.0, colors.stroke))
        .corner_radius(RADIUS)
        .inner_margin(2);
    frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (choice, text) in choices {
            let selected = value == choice;
            let color = if selected { colors.text } else { colors.secondary };
            let words = ui.painter().layout_no_wrap((*text).into(), FontId::proportional(14.0), color);
            let (rect, response) = ui.allocate_exact_size(vec2(words.size().x + 24.0, 28.0), Sense::click());
            response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, *text));
            if selected || response.hovered() {
                ui.painter().rect_filled(rect, 6.0, if selected { colors.selected } else { colors.hover });
            }
            focus_ring(ui, rect, &response);
            ui.painter().galley(rect.center() - words.size() / 2.0, words, color);
            if response.clicked() {
                *value = choice.clone();
            }
        }
    });
}

/// A field to search in what is shown, with a button to empty it. `name` is what a screen reader says.
pub fn search_field(ui: &mut Ui, name: &str, hint: &str, width: f32, text: &mut String) {
    let colors = theme::palette(ui);
    let frame = egui::Frame::new()
        .fill(colors.background)
        .stroke(Stroke::new(1.0, colors.stroke))
        .corner_radius(RADIUS)
        .inner_margin(egui::Margin::symmetric(10, 0));
    frame.show(ui, |ui| {
        ui.set_width(width);
        ui.set_height(32.0);
        ui.label(RichText::new(icons::SEARCH).font(theme::icon(16.0)).color(colors.muted));
        let clear = if text.is_empty() { 0.0 } else { 56.0 };
        let room = (ui.available_width() - clear).max(40.0);
        let field = egui::TextEdit::singleline(text)
            .hint_text(hint)
            .frame(egui::Frame::NONE)
            .desired_width(room)
            .min_size(vec2(0.0, 32.0))
            .align(Align2::LEFT_CENTER);
        let response = ui.add(field);
        response.widget_info(|| {
            let mut info = WidgetInfo::text_edit(true, "", text.as_str(), hint);
            info.label = Some(name.into());
            info
        });
        if !text.is_empty() {
            let button = ui.add(Button::new("Clear").small().frame_when_inactive(false));
            button
                .widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Clear the {}", name.to_lowercase())));
            if button.clicked() {
                text.clear();
            }
        }
    });
}

/// A picture that only looks like a button under the pointer, for a row of a table.
pub fn quiet_button(ui: &mut Ui, icon: &str, name: &str, enabled: bool) -> bool {
    let button = Button::new(RichText::new(icon).font(theme::icon(17.0))).frame_when_inactive(false);
    let response = ui.add_enabled(enabled, button);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    response.on_hover_text(name).on_disabled_hover_text(name).clicked()
}

/// A bar of parts that together fill it, each with its share and colour. `label` is what a screen reader says.
pub fn parts_bar(ui: &mut Ui, label: &str, parts: &[(f64, Color32)]) {
    const GAP: f32 = 3.0;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, label));
    let parts: Vec<_> = parts.iter().filter(|(share, _)| *share > 0.0).collect();
    let total: f64 = parts.iter().map(|(share, _)| share).sum();
    if parts.is_empty() {
        ui.painter().rect_filled(rect, 5.0, theme::palette(ui).track);
        return;
    }
    // Also a small part can be seen.
    let room = rect.width() - GAP * (parts.len() - 1) as f32;
    let widths: Vec<f32> = parts.iter().map(|(share, _)| (room * (share / total) as f32).max(4.0)).collect();
    let scale = room / widths.iter().sum::<f32>();
    let mut left = rect.left();
    for (width, (_, color)) in widths.iter().zip(parts) {
        let part = Rect::from_min_size(pos2(left, rect.top()), vec2(width * scale, rect.height()));
        ui.painter().rect_filled(part, 3.0, *color);
        left = part.right() + GAP;
    }
}

fn choices_box<T: PartialEq + Clone>(
    ui: &mut Ui,
    title: &str,
    width: f32,
    value: &mut T,
    choices: &[(T, &str)],
) -> Response {
    let shown = choices.iter().find(|(choice, _)| choice == value).map_or("", |(_, text)| text);
    let list = ComboBox::from_id_salt(title).width(width).selected_text(shown).show_ui(ui, |ui| {
        for (choice, text) in choices {
            ui.selectable_value(value, choice.clone(), *text);
        }
    });
    list.response
}

/// The colour people know a distribution by.
pub fn distro_color(name: &str) -> Color32 {
    const KNOWN: [(&str, u32); 14] = [
        ("ubuntu", 0xD9480F),
        ("debian", 0xA80030),
        ("fedora", 0x3C6EB4),
        ("suse", 0x4B7F1E),
        ("sles", 0x4B7F1E),
        ("arch", 0x0F7CB0),
        ("kali", 0x2B62C9),
        ("alpine", 0x0D597F),
        ("oracle", 0xB23A26),
        ("alma", 0x1C5FA8),
        ("rocky", 0x0B7A55),
        ("centos", 0x7A2E7E),
        ("redhat", 0xC40000),
        ("docker", 0x1C6FD1),
    ];
    let name = name.to_lowercase();
    let known = KNOWN.iter().find(|(word, _)| name.contains(word));
    let [_, r, g, b] = known.map_or(0x5B6478, |(_, color)| *color).to_be_bytes();
    Color32::from_rgb(r, g, b)
}

/// A page's own controls: some at the left, others at the right.
pub fn toolbar(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        left(ui);
        right_aligned(ui, right);
    });
    ui.add_space(4.0);
}

fn focus_ring(ui: &Ui, rect: Rect, response: &Response) {
    if response.has_focus() {
        let ring = Stroke::new(2.0, theme::palette(ui).accent);
        ui.painter().rect_stroke(rect, CARD_RADIUS, ring, StrokeKind::Inside);
    }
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

/// A row that can be clicked and selected as a whole. `label` is what a screen reader says.
pub fn table_row(
    ui: &mut Ui,
    label: &str,
    columns: &[(&str, f32)],
    selected: bool,
    cell: impl FnMut(&mut Ui, usize),
) -> Response {
    high_row(ui, label, columns, selected, ROW_HEIGHT, cell)
}

/// `table_row` with more air, and a line above it.
pub fn lined_row(
    ui: &mut Ui,
    label: &str,
    columns: &[(&str, f32)],
    selected: bool,
    cell: impl FnMut(&mut Ui, usize),
) -> Response {
    let line = Stroke::new(1.0, theme::palette(ui).stroke);
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
    ui.painter().hline(area.x_range(), area.center().y, line);
    high_row(ui, label, columns, selected, 40.0, cell)
}

fn high_row(
    ui: &mut Ui,
    label: &str,
    columns: &[(&str, f32)],
    selected: bool,
    height: f32,
    mut cell: impl FnMut(&mut Ui, usize),
) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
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
    ui.painter().rect_filled(rect, RADIUS, fill);
    focus_ring(ui, rect, response);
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
        .corner_radius(CARD_RADIUS)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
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

/// Lines a program wrote, the newest in view until the user scrolls up.
pub fn output<'a>(ui: &mut Ui, count: usize, line: impl Fn(usize) -> &'a str) {
    let font = FontId::monospace(12.0);
    let height = ui.fonts_mut(|fonts| fonts.row_height(&font));
    ui.spacing_mut().item_spacing.y = 2.0;
    ScrollArea::both().stick_to_bottom(true).auto_shrink(false).show_rows(ui, height, count, |ui, rows| {
        for index in rows {
            ui.add(Label::new(RichText::new(line(index)).font(font.clone())).extend());
        }
    });
}

/// A message in place of a page's content. Without an icon it is work in progress.
pub fn placeholder(ui: &mut Ui, icon: &str, title: &str, text: &str) {
    let colors = theme::palette(ui);
    ui.add_space(70.0);
    ui.vertical_centered(|ui| {
        if icon.is_empty() {
            ui.add(egui::Spinner::new().size(32.0).color(colors.accent));
        } else {
            let (circle, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
            ui.painter().circle_filled(circle.center(), 36.0, colors.accent.gamma_multiply(0.14));
            ui.painter().text(circle.center(), Align2::CENTER_CENTER, icon, theme::icon(34.0), colors.accent_text);
        }
        ui.add_space(8.0);
        ui.label(RichText::new(title).font(theme::semibold(18.0)));
        if !text.is_empty() {
            ui.scope(|ui| {
                ui.set_max_width(ui.available_width().min(520.0));
                ui.weak(text);
            });
        }
        ui.add_space(8.0);
    });
}
