//! Colours and fonts.

use std::path::PathBuf;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle, Theme, Visuals,
};

use crate::platform;

/// The app's own colours, for one theme.
pub struct Palette {
    pub text: Color32,
    pub secondary: Color32,
    pub muted: Color32,
    pub background: Color32,
    pub card: Color32,
    pub sidebar: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub stroke: Color32,
    pub accent: Color32,
    /// Behind white text (a contrast of at least 4.5:1).
    pub accent_button: Color32,
    pub accent_text: Color32,
    pub track: Color32,
    pub warning: Color32,
    pub critical: Color32,
    pub memory: Color32,
    pub success: Color32,
    /// Beside the accent colour in a bar of several parts.
    pub part_light: Color32,
    pub part_dim: Color32,
}

const LIGHT: Palette = Palette {
    text: rgb(0x141A26),
    secondary: rgb(0x465066),
    muted: rgb(0x5D6780),
    background: rgb(0xF4F6FB),
    card: rgb(0xFFFFFF),
    sidebar: rgb(0xFFFFFF),
    hover: rgb(0xEEF1F8),
    selected: rgb(0xE3E8F5),
    stroke: rgb(0xDFE4EF),
    accent: rgb(0x4F5BE8),
    accent_button: rgb(0x4A55E0),
    accent_text: rgb(0x3F49C9),
    track: rgb(0xE4E8F4),
    warning: rgb(0x8F5400),
    critical: rgb(0xB4132B),
    memory: rgb(0xC2410C),
    success: rgb(0x0B7443),
    part_light: rgb(0xA9B0F5),
    part_dim: rgb(0x5D6780),
};

const DARK: Palette = Palette {
    text: rgb(0xEDF0F7),
    secondary: rgb(0xB9C1D3),
    muted: rgb(0x929CB3),
    background: rgb(0x10141D),
    card: rgb(0x1A202D),
    sidebar: rgb(0x151A25),
    hover: rgb(0x252D3E),
    selected: rgb(0x2D374C),
    stroke: rgb(0x2A3346),
    accent: rgb(0x7C86FF),
    accent_button: rgb(0x5560EA),
    accent_text: rgb(0xA5ACFF),
    track: rgb(0x2B3449),
    warning: rgb(0xF5B84B),
    critical: rgb(0xFF8F93),
    memory: rgb(0xF58A5B),
    success: rgb(0x5ED69A),
    part_light: rgb(0xC9CDFF),
    part_dim: rgb(0x5F6B94),
};

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The colours of the theme shown now.
pub fn palette(ui: &egui::Ui) -> &'static Palette {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

/// The font of titles.
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

/// The pictures of `icons`.
pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

fn font_file(name: &str) -> PathBuf {
    platform::windows_folder().join("Fonts").join(name)
}

/// Sets up fonts and both themes; egui picks one, following Windows when asked to.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    for (theme, palette) in [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)] {
        ctx.set_visuals_of(theme, visuals(theme, palette));
        ctx.style_mut_of(theme, |style| {
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.button_padding = egui::vec2(12.0, 7.0);
            style.spacing.interact_size.y = 32.0;
            style.spacing.menu_margin = 10.into();
            // Beside what scrolls, not over it.
            style.spacing.scroll.floating_allocated_width = 10.0;
            for (name, size) in [(TextStyle::Body, 14.0), (TextStyle::Button, 14.0), (TextStyle::Small, 12.0)] {
                style.text_styles.insert(name, FontId::proportional(size));
            }
            style.text_styles.insert(TextStyle::Heading, semibold(26.0));
        });
    }
}

/// Windows' own font, read from its fonts folder; egui's fonts fill in what it lacks.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (family, file) in
        [(FontFamily::Proportional, "segoeui.ttf"), (FontFamily::Name("semibold".into()), "seguisb.ttf")]
    {
        let mut names = fallback.clone();
        if let Ok(data) = std::fs::read(font_file(file)) {
            fonts.font_data.insert(file.into(), FontData::from_owned(data).into());
            names.insert(0, file.into());
        }
        fonts.families.insert(family, names);
    }
    let icons = FontData::from_static(include_bytes!("../../assets/icons.ttf"));
    fonts.font_data.insert("icons".into(), icons.into());
    fonts.families.insert(FontFamily::Name("icons".into()), vec!["icons".into()]);
    fonts
}

fn visuals(theme: Theme, palette: &Palette) -> Visuals {
    let mut visuals = theme.default_visuals();
    visuals.panel_fill = palette.background;
    visuals.window_fill = palette.card;
    visuals.window_stroke = Stroke::new(1.0, palette.stroke);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.menu_corner_radius = CornerRadius::same(10);
    visuals.extreme_bg_color = palette.card;
    visuals.hyperlink_color = palette.accent_text;
    visuals.weak_text_color = Some(palette.muted);
    visuals.selection.bg_fill = palette.accent.gamma_multiply(0.22);
    visuals.selection.stroke = Stroke::new(1.0, palette.text);

    let widgets = &mut visuals.widgets;
    for (widget, fill, border) in [
        (&mut widgets.noninteractive, palette.card, palette.stroke),
        (&mut widgets.inactive, palette.card, palette.stroke),
        (&mut widgets.hovered, palette.hover, palette.muted),
        (&mut widgets.active, palette.selected, palette.muted),
        (&mut widgets.open, palette.hover, palette.stroke),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0, border);
        widget.fg_stroke = Stroke::new(1.0, palette.text);
        widget.corner_radius = CornerRadius::same(8);
        widget.expansion = 0.0;
    }
    visuals
}
