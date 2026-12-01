//! Design tokens transcribed 1:1 from `ucal_full_interactive_prototype_v3.html`.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};
use std::sync::Arc;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// :root palette
pub const BG: Color32 = rgb(0x0b, 0x0f, 0x14);
pub const SIDE_RAIL: Color32 = rgb(0x0e, 0x14, 0x1b);
pub const TOP: Color32 = rgb(0x0d, 0x12, 0x18);
pub const PANEL: Color32 = rgb(0x12, 0x19, 0x22);
pub const PANEL2: Color32 = rgb(0x17, 0x21, 0x2b);
pub const PANEL3: Color32 = rgb(0x1d, 0x29, 0x35);
pub const LINE: Color32 = rgb(0x26, 0x34, 0x42);
pub const TEXT: Color32 = rgb(0xe8, 0xee, 0xf5);
pub const MUTED: Color32 = rgb(0x96, 0xa4, 0xb3);
pub const DIM: Color32 = rgb(0x64, 0x73, 0x83);
pub const GREEN: Color32 = rgb(0x8c, 0xdd, 0xb0);
pub const GREEN_BG: Color32 = rgb(0x19, 0x35, 0x28);
pub const AMBER: Color32 = rgb(0xf2, 0xc4, 0x77);
pub const AMBER_BG: Color32 = rgb(0x3b, 0x30, 0x1d);
pub const RED: Color32 = rgb(0xef, 0x8b, 0x91);
pub const RED_BG: Color32 = rgb(0x3b, 0x22, 0x27);

// Surfaces used by composite components
pub const SESSION_BG: Color32 = rgb(0x15, 0x1e, 0x27);
pub const SESSION_LINE: Color32 = rgb(0x2b, 0x39, 0x47);
pub const SESSION_FOCUS: Color32 = rgb(0x57, 0x90, 0x6e);
pub const BADGE_DONE_BG: Color32 = rgb(0x28, 0x32, 0x3c);
pub const BADGE_DONE_TEXT: Color32 = rgb(0xae, 0xbb, 0xc8);
pub const TRACK: Color32 = rgb(0x2b, 0x39, 0x45);
pub const SMETA_LINE: Color32 = rgb(0x29, 0x36, 0x41);
pub const BRANCH: Color32 = rgb(0x9a, 0xb8, 0xd8);
pub const REPOHEAD: Color32 = rgb(0x14, 0x1d, 0x26);
pub const SUMMARY_TEXT: Color32 = rgb(0xb8, 0xc4, 0xcf);
pub const CODE: Color32 = rgb(0xa7, 0xc9, 0xff);
pub const ACTIVITY_LINE: Color32 = rgb(0x24, 0x30, 0x3a);
pub const ACTIVITY_ICO: Color32 = rgb(0x20, 0x2c, 0x37);
pub const TH_BG: Color32 = rgb(0x14, 0x1c, 0x25);
pub const TD_LINE: Color32 = rgb(0x22, 0x2e, 0x39);
pub const ROW_HOVER: Color32 = rgb(0x17, 0x21, 0x2b);
pub const INPUT_BG: Color32 = rgb(0x0d, 0x14, 0x1b);
pub const NAV_ACTIVE_BG: Color32 = rgb(0x1b, 0x2b, 0x27);
pub const NAV_ACTIVE_TEXT: Color32 = rgb(0xb7, 0xf1, 0xcf);
pub const BRAND_LINE: Color32 = rgb(0x20, 0x2c, 0x37);
pub const FOLDER_BG: Color32 = rgb(0x26, 0x38, 0x4b);
pub const FOLDER_TEXT: Color32 = rgb(0xa8, 0xce, 0xff);
pub const LIVE_CANVAS: Color32 = rgb(0x0d, 0x14, 0x1b);
pub const LIVE_CONTROLS: Color32 = rgb(0x14, 0x1d, 0x26);
pub const LIVE_TILE: Color32 = rgb(0x11, 0x19, 0x22);
pub const LIVE_TILE_LINE: Color32 = rgb(0x34, 0x44, 0x54);
pub const LIVE_TILE_HEAD: Color32 = rgb(0x19, 0x23, 0x2e);
pub const LIVE_ACTIVITY_TEXT: Color32 = rgb(0xaa, 0xb8, 0xc5);
pub const LIVE_ACTIVITY_LINE: Color32 = rgb(0x29, 0x37, 0x44);
pub const LIVE_SELECTED: Color32 = rgb(0x70, 0xb5, 0x8b);
pub const MODAL_BG: Color32 = rgb(0x15, 0x1e, 0x27);
pub const MODAL_LINE: Color32 = rgb(0x3a, 0x4b, 0x5a);
pub const BACKDROP: Color32 = Color32::from_rgba_premultiplied(0x02, 0x06, 0x0a, 0xbf);
pub const TOAST_BG: Color32 = rgb(0x1b, 0x30, 0x27);
pub const TOAST_LINE: Color32 = rgb(0x47, 0x79, 0x5e);
pub const TOAST_TEXT: Color32 = rgb(0xc9, 0xf4, 0xd9);
pub const NOTICE_BG: Color32 = rgb(0x18, 0x2a, 0x27);
pub const NOTICE_LINE: Color32 = rgb(0x31, 0x5a, 0x46);
pub const NOTICE_TEXT: Color32 = rgb(0xb8, 0xe9, 0xca);
pub const SETTING_LINE: Color32 = rgb(0x26, 0x32, 0x3d);
pub const TOGGLE_OFF: Color32 = rgb(0x34, 0x41, 0x4e);
pub const TOGGLE_ON: Color32 = rgb(0x36, 0x76, 0x54);
pub const TOGGLE_KNOB_OFF: Color32 = rgb(0xaa, 0xb6, 0xc2);
pub const TOGGLE_KNOB_ON: Color32 = rgb(0xd5, 0xf8, 0xe3);
pub const CHOICE_BG: Color32 = rgb(0x10, 0x17, 0x20);
pub const CHOICE_SEL_BG: Color32 = rgb(0x1b, 0x2e, 0x26);
pub const CHOICE_SEL_LINE: Color32 = rgb(0x6f, 0xa8, 0x87);
pub const PRIMARY_BG: Color32 = rgb(0xa9, 0xe9, 0xc4);
pub const PRIMARY_HOVER: Color32 = rgb(0xc3, 0xf5, 0xd7);
pub const PRIMARY_TEXT: Color32 = rgb(0x10, 0x25, 0x1a);
pub const HOVER_LINE: Color32 = rgb(0x56, 0x6b, 0x7d);
pub const GHOST_HOVER_LINE: Color32 = rgb(0x59, 0x6d, 0x7d);
pub const MINI_HOVER_LINE: Color32 = rgb(0x63, 0x78, 0x8a);
pub const AVATAR_BG: Color32 = rgb(0x2b, 0x40, 0x50);
pub const AVATAR_TEXT: Color32 = rgb(0xb9, 0xe3, 0xed);

// Agent icon chips: background / foreground
pub const AGENT_CLAUDE: (Color32, Color32) = (rgb(0x49, 0x37, 0x2e), rgb(0xe9, 0xbb, 0x99));
pub const AGENT_CODEX: (Color32, Color32) = (rgb(0x1e, 0x40, 0x3a), rgb(0x8f, 0xe2, 0xbd));
pub const AGENT_GEMINI: (Color32, Color32) = (rgb(0x29, 0x3d, 0x5a), rgb(0xa6, 0xca, 0xff));
pub const AGENT_AIDER: (Color32, Color32) = (rgb(0x42, 0x35, 0x50), rgb(0xd7, 0xb9, 0xff));
pub const AGENT_OPENCODE: (Color32, Color32) = (rgb(0x3d, 0x39, 0x25), rgb(0xe8, 0xd5, 0x8b));
pub const AGENT_PROFILE: (Color32, Color32) = (rgb(0x27, 0x37, 0x48), rgb(0xa9, 0xc9, 0xed));

// Families mirror the CSS font stacks (`DM Sans` weights + `DM Mono` + symbol fallback).
pub const F_SANS: &str = "ucal-sans-400";
pub const F_SEMI: &str = "ucal-sans-600";
pub const F_BOLD: &str = "ucal-sans-700";
pub const F_BLACK: &str = "ucal-sans-800";
pub const F_MONO: &str = "ucal-mono";

pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_SANS.into()))
}

pub fn semi(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_SEMI.into()))
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_BOLD.into()))
}

pub fn black(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_BLACK.into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(F_MONO.into()))
}

/// Corner radius tokens (CSS: 6 / 7 / 8 / 9 / 10 / 12 / 14 / 16 / 20 / 50%).
pub fn cr(px: u8) -> CornerRadius {
    CornerRadius::same(px)
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let faces: [(&str, &[u8]); 7] = [
        ("dm-400", include_bytes!("../assets/DMSans-400.ttf")),
        ("dm-600", include_bytes!("../assets/DMSans-600.ttf")),
        ("dm-700", include_bytes!("../assets/DMSans-700.ttf")),
        ("dm-800", include_bytes!("../assets/DMSans-800.ttf")),
        ("dmm-400", include_bytes!("../assets/DMMono-400.ttf")),
        ("dmm-500", include_bytes!("../assets/DMMono-500.ttf")),
        ("symbols", include_bytes!("../assets/DejaVuSans.ttf")),
    ];
    for (name, bytes) in faces {
        fonts
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    let families = [
        (F_SANS, "dm-400"),
        (F_SEMI, "dm-600"),
        (F_BOLD, "dm-700"),
        (F_BLACK, "dm-800"),
        (F_MONO, "dmm-400"),
    ];
    for (family, primary) in families {
        fonts.families.insert(
            FontFamily::Name(family.into()),
            vec![primary.to_owned(), "symbols".to_owned()],
        );
    }
    // Keep the stock families usable for widgets we do not style ourselves.
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("symbols".to_owned());
    }
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Body, sans(13.0));
    style.text_styles.insert(TextStyle::Button, sans(13.0));
    style.text_styles.insert(TextStyle::Small, sans(10.0));
    style.text_styles.insert(TextStyle::Heading, bold(24.0));
    style.text_styles.insert(TextStyle::Monospace, mono(12.0));

    let visuals = &mut style.visuals;
    *visuals = egui::Visuals::dark();
    visuals.override_text_color = Some(TEXT);
    visuals.panel_fill = BG;
    visuals.window_fill = MODAL_BG;
    visuals.extreme_bg_color = INPUT_BG;
    visuals.faint_bg_color = PANEL2;
    visuals.window_stroke = Stroke::new(1.0_f32, MODAL_LINE);
    visuals.window_corner_radius = cr(14);
    visuals.menu_corner_radius = cr(8);
    visuals.selection.bg_fill = Color32::from_rgb(0x57, 0x90, 0x6e);
    visuals.selection.stroke = Stroke::new(1.0_f32, TEXT);
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE);
    visuals.widgets.noninteractive.corner_radius = cr(8);
    visuals.widgets.inactive.weak_bg_fill = INPUT_BG;
    visuals.widgets.inactive.bg_fill = INPUT_BG;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
    visuals.widgets.inactive.corner_radius = cr(7);
    visuals.widgets.hovered.weak_bg_fill = PANEL2;
    visuals.widgets.hovered.bg_fill = PANEL2;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, HOVER_LINE);
    visuals.widgets.hovered.corner_radius = cr(7);
    visuals.widgets.active.weak_bg_fill = PANEL3;
    visuals.widgets.active.bg_fill = PANEL3;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, MINI_HOVER_LINE);
    visuals.widgets.active.corner_radius = cr(7);
    ctx.set_style(style);
}
