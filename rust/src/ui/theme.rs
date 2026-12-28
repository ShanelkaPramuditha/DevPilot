//! Colours and fonts. The colours are those of the C# app's `ThemeManager`.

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
}

const LIGHT: Palette = Palette {
    text: rgb(0x0B0B0B),
    secondary: rgb(0x52514E),
    muted: rgb(0x62615D),
    background: rgb(0xF6F6F5),
    card: rgb(0xFCFCFB),
    sidebar: rgb(0xEBEBEA),
    hover: rgb(0xE0E0DF),
    selected: rgb(0xDADAD9),
    stroke: rgb(0xE3E2DE),
    accent: rgb(0x2A78D6),
    accent_button: rgb(0x2570CB),
    accent_text: rgb(0x1F62B3),
    track: rgb(0xDCE8F8),
    warning: rgb(0x8A5A00),
    critical: rgb(0xB00020),
    memory: rgb(0xEB6834),
    success: rgb(0x0B7A33),
};

const DARK: Palette = Palette {
    text: rgb(0xF0EFEC),
    secondary: rgb(0xC3C2B7),
    muted: rgb(0xA09F99),
    background: rgb(0x202020),
    card: rgb(0x2B2B2A),
    sidebar: rgb(0x1A1A1A),
    hover: rgb(0x363635),
    selected: rgb(0x40403E),
    stroke: rgb(0x3A3A38),
    accent: rgb(0x3987E5),
    accent_button: rgb(0x2F74CC),
    accent_text: rgb(0x6CA9F2),
    track: rgb(0x203752),
    warning: rgb(0xFAB219),
    critical: rgb(0xFF8A80),
    memory: rgb(0xD95926),
    success: rgb(0x5FD38A),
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

/// Windows' own icons.
const ICONS: &str = "segmdl2.ttf";

pub fn icon(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Whether the icon font is there; other systems do not have it.
pub fn has_icons() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| font_file(ICONS).exists())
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
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            style.spacing.interact_size.y = 30.0;
            style.spacing.menu_margin = 10.into();
            for (name, size) in [(TextStyle::Body, 14.0), (TextStyle::Button, 14.0), (TextStyle::Small, 12.0)] {
                style.text_styles.insert(name, FontId::proportional(size));
            }
            style.text_styles.insert(TextStyle::Heading, semibold(24.0));
        });
    }
}

/// Windows' own font, read from its fonts folder; egui's fonts fill in what it lacks.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (family, file) in [
        (FontFamily::Proportional, "segoeui.ttf"),
        (FontFamily::Name("semibold".into()), "seguisb.ttf"),
        (FontFamily::Name("icons".into()), ICONS),
    ] {
        let mut names = fallback.clone();
        if let Ok(data) = std::fs::read(font_file(file)) {
            fonts.font_data.insert(file.into(), FontData::from_owned(data).into());
            names.insert(0, file.into());
        }
        fonts.families.insert(family, names);
    }
    fonts
}

fn visuals(theme: Theme, palette: &Palette) -> Visuals {
    let mut visuals = theme.default_visuals();
    visuals.panel_fill = palette.background;
    visuals.window_fill = palette.card;
    visuals.window_stroke = Stroke::new(1.0, palette.stroke);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.extreme_bg_color = palette.card;
    visuals.hyperlink_color = palette.accent_text;
    visuals.weak_text_color = Some(palette.muted);
    visuals.selection.bg_fill = palette.accent.gamma_multiply(0.4);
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
        widget.corner_radius = CornerRadius::same(5);
        widget.expansion = 0.0;
    }
    visuals
}
