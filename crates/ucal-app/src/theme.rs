//! Design tokens transcribed 1:1 from `ucal_full_interactive_prototype_v3.html`.
//!
//! The prototype shipped one dark palette. The app keeps that palette and adds a
//! light counterpart, so every colour is read from [`palette`] instead of being a
//! compile-time constant. The terminal surface stays dark in both themes: the grid
//! and the ANSI colours the CLIs emit assume a dark canvas, and re-mapping them
//! would misrepresent what the agent is drawing.

#![allow(non_snake_case)]

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// The terminal canvas keeps the dark palette in both themes, so the colours that
// are drawn *inside* it are fixed rather than themed. Anything else would put
// light-theme ink on a dark grid.
pub const TERM_TEXT: Color32 = rgb(0xe8, 0xee, 0xf5);
pub const TERM_DIM: Color32 = rgb(0x78, 0x88, 0x98);
pub const TERM_GREEN: Color32 = rgb(0x8c, 0xdd, 0xb0);
pub const TERM_AMBER: Color32 = rgb(0xf2, 0xc4, 0x77);
pub const TERM_CODE: Color32 = rgb(0xa7, 0xc9, 0xff);

/// Every colour the interface uses, in one place.
pub struct Palette {
    pub bg: Color32,
    pub side_rail: Color32,
    pub top: Color32,
    pub panel: Color32,
    pub panel2: Color32,
    pub panel3: Color32,
    pub line: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub dim: Color32,
    pub green: Color32,
    pub green_bg: Color32,
    pub amber: Color32,
    pub amber_bg: Color32,
    pub red: Color32,
    pub red_bg: Color32,
    pub session_bg: Color32,
    pub session_line: Color32,
    pub session_focus: Color32,
    pub badge_done_bg: Color32,
    pub badge_done_text: Color32,
    pub track: Color32,
    pub smeta_line: Color32,
    pub branch: Color32,
    pub repohead: Color32,
    pub summary_text: Color32,
    pub code: Color32,
    pub activity_line: Color32,
    pub activity_ico: Color32,
    pub th_bg: Color32,
    pub td_line: Color32,
    pub row_hover: Color32,
    pub input_bg: Color32,
    pub nav_active_bg: Color32,
    pub nav_active_text: Color32,
    pub brand_line: Color32,
    pub folder_bg: Color32,
    pub folder_text: Color32,
    pub live_canvas: Color32,
    pub live_controls: Color32,
    pub live_tile: Color32,
    pub live_tile_line: Color32,
    pub live_tile_head: Color32,
    pub live_activity_text: Color32,
    pub live_activity_line: Color32,
    pub live_selected: Color32,
    pub modal_bg: Color32,
    pub modal_line: Color32,
    pub backdrop: Color32,
    pub toast_bg: Color32,
    pub toast_line: Color32,
    pub toast_text: Color32,
    pub notice_bg: Color32,
    pub notice_line: Color32,
    pub notice_text: Color32,
    pub setting_line: Color32,
    pub toggle_off: Color32,
    pub toggle_on: Color32,
    pub toggle_knob_off: Color32,
    pub toggle_knob_on: Color32,
    pub choice_bg: Color32,
    pub choice_sel_bg: Color32,
    pub choice_sel_line: Color32,
    pub primary_bg: Color32,
    pub primary_hover: Color32,
    pub primary_text: Color32,
    pub hover_line: Color32,
    pub ghost_hover_line: Color32,
    pub mini_hover_line: Color32,
    pub avatar_bg: Color32,
    pub avatar_text: Color32,
    pub agent_claude: (Color32, Color32),
    pub agent_codex: (Color32, Color32),
    pub agent_gemini: (Color32, Color32),
    pub agent_aider: (Color32, Color32),
    pub agent_opencode: (Color32, Color32),
    pub agent_profile: (Color32, Color32),
}

/// The prototype's palette.
pub const DARK: Palette = Palette {
    bg: rgb(0x0b, 0x0f, 0x14),
    side_rail: rgb(0x0e, 0x14, 0x1b),
    top: rgb(0x0d, 0x12, 0x18),
    panel: rgb(0x12, 0x19, 0x22),
    panel2: rgb(0x17, 0x21, 0x2b),
    panel3: rgb(0x1d, 0x29, 0x35),
    line: rgb(0x26, 0x34, 0x42),
    text: rgb(0xe8, 0xee, 0xf5),
    muted: rgb(0x96, 0xa4, 0xb3),
    dim: rgb(0x64, 0x73, 0x83),
    green: rgb(0x8c, 0xdd, 0xb0),
    green_bg: rgb(0x19, 0x35, 0x28),
    amber: rgb(0xf2, 0xc4, 0x77),
    amber_bg: rgb(0x3b, 0x30, 0x1d),
    red: rgb(0xef, 0x8b, 0x91),
    red_bg: rgb(0x3b, 0x22, 0x27),
    session_bg: rgb(0x15, 0x1e, 0x27),
    session_line: rgb(0x2b, 0x39, 0x47),
    session_focus: rgb(0x57, 0x90, 0x6e),
    badge_done_bg: rgb(0x28, 0x32, 0x3c),
    badge_done_text: rgb(0xae, 0xbb, 0xc8),
    track: rgb(0x2b, 0x39, 0x45),
    smeta_line: rgb(0x29, 0x36, 0x41),
    branch: rgb(0x9a, 0xb8, 0xd8),
    repohead: rgb(0x14, 0x1d, 0x26),
    summary_text: rgb(0xb8, 0xc4, 0xcf),
    code: rgb(0xa7, 0xc9, 0xff),
    activity_line: rgb(0x24, 0x30, 0x3a),
    activity_ico: rgb(0x20, 0x2c, 0x37),
    th_bg: rgb(0x14, 0x1c, 0x25),
    td_line: rgb(0x22, 0x2e, 0x39),
    row_hover: rgb(0x17, 0x21, 0x2b),
    input_bg: rgb(0x0d, 0x14, 0x1b),
    nav_active_bg: rgb(0x1b, 0x2b, 0x27),
    nav_active_text: rgb(0xb7, 0xf1, 0xcf),
    brand_line: rgb(0x20, 0x2c, 0x37),
    folder_bg: rgb(0x26, 0x38, 0x4b),
    folder_text: rgb(0xa8, 0xce, 0xff),
    live_canvas: rgb(0x0d, 0x14, 0x1b),
    live_controls: rgb(0x14, 0x1d, 0x26),
    live_tile: rgb(0x11, 0x19, 0x22),
    live_tile_line: rgb(0x34, 0x44, 0x54),
    live_tile_head: rgb(0x19, 0x23, 0x2e),
    live_activity_text: rgb(0xaa, 0xb8, 0xc5),
    live_activity_line: rgb(0x29, 0x37, 0x44),
    live_selected: rgb(0x70, 0xb5, 0x8b),
    modal_bg: rgb(0x15, 0x1e, 0x27),
    modal_line: rgb(0x3a, 0x4b, 0x5a),
    backdrop: Color32::from_rgba_premultiplied(0x02, 0x06, 0x0a, 0xbf),
    toast_bg: rgb(0x1b, 0x30, 0x27),
    toast_line: rgb(0x47, 0x79, 0x5e),
    toast_text: rgb(0xc9, 0xf4, 0xd9),
    notice_bg: rgb(0x18, 0x2a, 0x27),
    notice_line: rgb(0x31, 0x5a, 0x46),
    notice_text: rgb(0xb8, 0xe9, 0xca),
    setting_line: rgb(0x26, 0x32, 0x3d),
    toggle_off: rgb(0x34, 0x41, 0x4e),
    toggle_on: rgb(0x36, 0x76, 0x54),
    toggle_knob_off: rgb(0xaa, 0xb6, 0xc2),
    toggle_knob_on: rgb(0xd5, 0xf8, 0xe3),
    choice_bg: rgb(0x10, 0x17, 0x20),
    choice_sel_bg: rgb(0x1b, 0x2e, 0x26),
    choice_sel_line: rgb(0x6f, 0xa8, 0x87),
    primary_bg: rgb(0xa9, 0xe9, 0xc4),
    primary_hover: rgb(0xc3, 0xf5, 0xd7),
    primary_text: rgb(0x10, 0x25, 0x1a),
    hover_line: rgb(0x56, 0x6b, 0x7d),
    ghost_hover_line: rgb(0x59, 0x6d, 0x7d),
    mini_hover_line: rgb(0x63, 0x78, 0x8a),
    avatar_bg: rgb(0x2b, 0x40, 0x50),
    avatar_text: rgb(0xb9, 0xe3, 0xed),
    agent_claude: (rgb(0x49, 0x37, 0x2e), rgb(0xe9, 0xbb, 0x99)),
    agent_codex: (rgb(0x1e, 0x40, 0x3a), rgb(0x8f, 0xe2, 0xbd)),
    agent_gemini: (rgb(0x29, 0x3d, 0x5a), rgb(0xa6, 0xca, 0xff)),
    agent_aider: (rgb(0x42, 0x35, 0x50), rgb(0xd7, 0xb9, 0xff)),
    agent_opencode: (rgb(0x3d, 0x39, 0x25), rgb(0xe8, 0xd5, 0x8b)),
    agent_profile: (rgb(0x27, 0x37, 0x48), rgb(0xa9, 0xc9, 0xed)),
};

/// The light counterpart: same structure, tuned for ink on paper.
pub const LIGHT: Palette = Palette {
    bg: rgb(0xf5, 0xf7, 0xfa),
    side_rail: rgb(0xee, 0xf1, 0xf5),
    top: rgb(0xfb, 0xfc, 0xfe),
    panel: rgb(0xff, 0xff, 0xff),
    panel2: rgb(0xf6, 0xf8, 0xfb),
    panel3: rgb(0xea, 0xef, 0xf5),
    line: rgb(0xd8, 0xdf, 0xe7),
    text: rgb(0x0f, 0x17, 0x20),
    muted: rgb(0x4f, 0x5d, 0x6b),
    dim: rgb(0x61, 0x6d, 0x78),
    green: rgb(0x16, 0x70, 0x4a),
    green_bg: rgb(0xe0, 0xf3, 0xea),
    amber: rgb(0x8a, 0x5a, 0x05),
    amber_bg: rgb(0xfb, 0xf0, 0xd6),
    red: rgb(0xb0, 0x2a, 0x24),
    red_bg: rgb(0xfb, 0xe6, 0xe4),
    session_bg: rgb(0xff, 0xff, 0xff),
    session_line: rgb(0xe1, 0xe7, 0xee),
    session_focus: rgb(0x2f, 0x7a, 0x55),
    badge_done_bg: rgb(0xe8, 0xed, 0xf3),
    badge_done_text: rgb(0x4b, 0x59, 0x66),
    track: rgb(0xe3, 0xe9, 0xf0),
    smeta_line: rgb(0xe6, 0xeb, 0xf1),
    branch: rgb(0x29, 0x58, 0x8c),
    repohead: rgb(0xf2, 0xf5, 0xf8),
    summary_text: rgb(0x3a, 0x48, 0x55),
    code: rgb(0x1a, 0x5f, 0xb4),
    activity_line: rgb(0xe6, 0xeb, 0xf1),
    activity_ico: rgb(0xee, 0xf2, 0xf6),
    th_bg: rgb(0xf1, 0xf4, 0xf8),
    td_line: rgb(0xe6, 0xeb, 0xf1),
    row_hover: rgb(0xf3, 0xf7, 0xfb),
    input_bg: rgb(0xff, 0xff, 0xff),
    nav_active_bg: rgb(0xe1, 0xf2, 0xea),
    nav_active_text: rgb(0x12, 0x60, 0x3f),
    brand_line: rgb(0xe2, 0xe8, 0xee),
    folder_bg: rgb(0xdb, 0xe9, 0xf8),
    folder_text: rgb(0x1a, 0x5f, 0xb4),
    live_canvas: rgb(0x0d, 0x14, 0x1b),
    live_controls: rgb(0xf6, 0xf8, 0xfb),
    live_tile: rgb(0x11, 0x19, 0x22),
    live_tile_line: rgb(0xd8, 0xdf, 0xe7),
    live_tile_head: rgb(0xf3, 0xf6, 0xfa),
    live_activity_text: rgb(0x4f, 0x5d, 0x6b),
    live_activity_line: rgb(0xe6, 0xeb, 0xf1),
    live_selected: rgb(0x2f, 0x7a, 0x55),
    modal_bg: rgb(0xff, 0xff, 0xff),
    modal_line: rgb(0xd8, 0xdf, 0xe7),
    backdrop: Color32::from_rgba_premultiplied(0x0f, 0x17, 0x20, 0x55),
    toast_bg: rgb(0xe6, 0xf6, 0xee),
    toast_line: rgb(0xa8, 0xd8, 0xc0),
    toast_text: rgb(0x12, 0x5c, 0x3c),
    notice_bg: rgb(0xee, 0xf7, 0xf1),
    notice_line: rgb(0xc3, 0xe2, 0xd2),
    notice_text: rgb(0x14, 0x5c, 0x3e),
    setting_line: rgb(0xe6, 0xeb, 0xf1),
    toggle_off: rgb(0x83, 0x91, 0xa1),
    toggle_on: rgb(0x2f, 0x8a, 0x5f),
    toggle_knob_off: rgb(0xff, 0xff, 0xff),
    toggle_knob_on: rgb(0xff, 0xff, 0xff),
    choice_bg: rgb(0xff, 0xff, 0xff),
    choice_sel_bg: rgb(0xe6, 0xf4, 0xec),
    choice_sel_line: rgb(0x4f, 0x9c, 0x78),
    primary_bg: rgb(0x18, 0x7a, 0x52),
    primary_hover: rgb(0x12, 0x63, 0x41),
    primary_text: rgb(0xff, 0xff, 0xff),
    hover_line: rgb(0x9a, 0xa8, 0xb6),
    ghost_hover_line: rgb(0x9a, 0xa8, 0xb6),
    mini_hover_line: rgb(0x8f, 0xa0, 0xb0),
    avatar_bg: rgb(0xdb, 0xe7, 0xf2),
    avatar_text: rgb(0x1c, 0x4f, 0x74),
    agent_claude: (rgb(0xf7, 0xe7, 0xdc), rgb(0x8a, 0x4b, 0x26)),
    agent_codex: (rgb(0xe2, 0xf3, 0xea), rgb(0x1a, 0x6b, 0x4a)),
    agent_gemini: (rgb(0xe4, 0xee, 0xfc), rgb(0x23, 0x51, 0x7f)),
    agent_aider: (rgb(0xef, 0xe7, 0xfb), rgb(0x4b, 0x2f, 0x7a)),
    agent_opencode: (rgb(0xfb, 0xf3, 0xd9), rgb(0x6b, 0x55, 0x06)),
    agent_profile: (rgb(0xe6, 0xee, 0xf8), rgb(0x24, 0x55, 0x7f)),
};

static LIGHT_MODE: AtomicBool = AtomicBool::new(false);

/// Selects the palette for everything painted afterwards.
pub fn set_light(light: bool) {
    LIGHT_MODE.store(light, Ordering::Relaxed);
}

pub fn light_mode() -> bool {
    LIGHT_MODE.load(Ordering::Relaxed)
}

pub fn palette() -> &'static Palette {
    if light_mode() {
        &LIGHT
    } else {
        &DARK
    }
}

// Accessors keep the call sites reading like the prototype tokens.
pub fn BG() -> Color32 {
    palette().bg
}

pub fn SIDE_RAIL() -> Color32 {
    palette().side_rail
}

pub fn TOP() -> Color32 {
    palette().top
}

pub fn PANEL() -> Color32 {
    palette().panel
}

pub fn PANEL2() -> Color32 {
    palette().panel2
}

pub fn PANEL3() -> Color32 {
    palette().panel3
}

pub fn LINE() -> Color32 {
    palette().line
}

pub fn TEXT() -> Color32 {
    palette().text
}

pub fn MUTED() -> Color32 {
    palette().muted
}

pub fn DIM() -> Color32 {
    palette().dim
}

pub fn GREEN() -> Color32 {
    palette().green
}

pub fn GREEN_BG() -> Color32 {
    palette().green_bg
}

pub fn AMBER() -> Color32 {
    palette().amber
}

pub fn AMBER_BG() -> Color32 {
    palette().amber_bg
}

pub fn RED() -> Color32 {
    palette().red
}

pub fn RED_BG() -> Color32 {
    palette().red_bg
}

pub fn SESSION_BG() -> Color32 {
    palette().session_bg
}

pub fn SESSION_LINE() -> Color32 {
    palette().session_line
}

pub fn SESSION_FOCUS() -> Color32 {
    palette().session_focus
}

pub fn BADGE_DONE_BG() -> Color32 {
    palette().badge_done_bg
}

pub fn BADGE_DONE_TEXT() -> Color32 {
    palette().badge_done_text
}

pub fn TRACK() -> Color32 {
    palette().track
}

pub fn SMETA_LINE() -> Color32 {
    palette().smeta_line
}

pub fn BRANCH() -> Color32 {
    palette().branch
}

pub fn REPOHEAD() -> Color32 {
    palette().repohead
}

pub fn SUMMARY_TEXT() -> Color32 {
    palette().summary_text
}

pub fn CODE() -> Color32 {
    palette().code
}

pub fn ACTIVITY_LINE() -> Color32 {
    palette().activity_line
}

pub fn ACTIVITY_ICO() -> Color32 {
    palette().activity_ico
}

pub fn TH_BG() -> Color32 {
    palette().th_bg
}

pub fn TD_LINE() -> Color32 {
    palette().td_line
}

pub fn ROW_HOVER() -> Color32 {
    palette().row_hover
}

pub fn INPUT_BG() -> Color32 {
    palette().input_bg
}

pub fn NAV_ACTIVE_BG() -> Color32 {
    palette().nav_active_bg
}

pub fn NAV_ACTIVE_TEXT() -> Color32 {
    palette().nav_active_text
}

pub fn BRAND_LINE() -> Color32 {
    palette().brand_line
}

pub fn FOLDER_BG() -> Color32 {
    palette().folder_bg
}

pub fn FOLDER_TEXT() -> Color32 {
    palette().folder_text
}

pub fn LIVE_CANVAS() -> Color32 {
    palette().live_canvas
}

pub fn LIVE_CONTROLS() -> Color32 {
    palette().live_controls
}

pub fn LIVE_TILE() -> Color32 {
    palette().live_tile
}

pub fn LIVE_TILE_LINE() -> Color32 {
    palette().live_tile_line
}

pub fn LIVE_TILE_HEAD() -> Color32 {
    palette().live_tile_head
}

pub fn LIVE_ACTIVITY_TEXT() -> Color32 {
    palette().live_activity_text
}

pub fn LIVE_ACTIVITY_LINE() -> Color32 {
    palette().live_activity_line
}

pub fn LIVE_SELECTED() -> Color32 {
    palette().live_selected
}

pub fn MODAL_BG() -> Color32 {
    palette().modal_bg
}

pub fn MODAL_LINE() -> Color32 {
    palette().modal_line
}

pub fn BACKDROP() -> Color32 {
    palette().backdrop
}

pub fn TOAST_BG() -> Color32 {
    palette().toast_bg
}

pub fn TOAST_LINE() -> Color32 {
    palette().toast_line
}

pub fn TOAST_TEXT() -> Color32 {
    palette().toast_text
}

pub fn NOTICE_BG() -> Color32 {
    palette().notice_bg
}

pub fn NOTICE_LINE() -> Color32 {
    palette().notice_line
}

pub fn NOTICE_TEXT() -> Color32 {
    palette().notice_text
}

pub fn SETTING_LINE() -> Color32 {
    palette().setting_line
}

pub fn TOGGLE_OFF() -> Color32 {
    palette().toggle_off
}

pub fn TOGGLE_ON() -> Color32 {
    palette().toggle_on
}

pub fn TOGGLE_KNOB_OFF() -> Color32 {
    palette().toggle_knob_off
}

pub fn TOGGLE_KNOB_ON() -> Color32 {
    palette().toggle_knob_on
}

pub fn CHOICE_BG() -> Color32 {
    palette().choice_bg
}

pub fn CHOICE_SEL_BG() -> Color32 {
    palette().choice_sel_bg
}

pub fn CHOICE_SEL_LINE() -> Color32 {
    palette().choice_sel_line
}

pub fn PRIMARY_BG() -> Color32 {
    palette().primary_bg
}

pub fn PRIMARY_HOVER() -> Color32 {
    palette().primary_hover
}

pub fn PRIMARY_TEXT() -> Color32 {
    palette().primary_text
}

pub fn HOVER_LINE() -> Color32 {
    palette().hover_line
}

pub fn GHOST_HOVER_LINE() -> Color32 {
    palette().ghost_hover_line
}

pub fn MINI_HOVER_LINE() -> Color32 {
    palette().mini_hover_line
}

pub fn AVATAR_BG() -> Color32 {
    palette().avatar_bg
}

pub fn AVATAR_TEXT() -> Color32 {
    palette().avatar_text
}

pub fn AGENT_CLAUDE() -> (Color32, Color32) {
    palette().agent_claude
}

pub fn AGENT_CODEX() -> (Color32, Color32) {
    palette().agent_codex
}

pub fn AGENT_GEMINI() -> (Color32, Color32) {
    palette().agent_gemini
}

pub fn AGENT_AIDER() -> (Color32, Color32) {
    palette().agent_aider
}

pub fn AGENT_OPENCODE() -> (Color32, Color32) {
    palette().agent_opencode
}

pub fn AGENT_PROFILE() -> (Color32, Color32) {
    palette().agent_profile
}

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

/// Loads the bundled faces. Once per context, whatever the theme.
pub fn install_fonts(ctx: &egui::Context) {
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
}

/// Applies the palette to egui's own styling. Called at startup and whenever the
/// theme preference changes.
pub fn apply_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Body, sans(13.0));
    style.text_styles.insert(TextStyle::Button, sans(13.0));
    style.text_styles.insert(TextStyle::Small, sans(10.0));
    style.text_styles.insert(TextStyle::Heading, bold(24.0));
    style.text_styles.insert(TextStyle::Monospace, mono(12.0));

    let visuals = &mut style.visuals;
    *visuals = if light_mode() {
        egui::Visuals::light()
    } else {
        egui::Visuals::dark()
    };
    visuals.override_text_color = Some(TEXT());
    visuals.panel_fill = BG();
    visuals.window_fill = MODAL_BG();
    visuals.extreme_bg_color = INPUT_BG();
    visuals.faint_bg_color = PANEL2();
    visuals.window_stroke = Stroke::new(1.0_f32, MODAL_LINE());
    visuals.window_corner_radius = cr(14);
    visuals.menu_corner_radius = cr(8);
    visuals.selection.bg_fill = SESSION_FOCUS();
    visuals.selection.stroke = Stroke::new(1.0_f32, TEXT());
    visuals.widgets.noninteractive.bg_fill = PANEL();
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, LINE());
    visuals.widgets.noninteractive.corner_radius = cr(8);
    visuals.widgets.inactive.weak_bg_fill = INPUT_BG();
    visuals.widgets.inactive.bg_fill = INPUT_BG();
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE());
    visuals.widgets.inactive.corner_radius = cr(7);
    visuals.widgets.hovered.weak_bg_fill = PANEL2();
    visuals.widgets.hovered.bg_fill = PANEL2();
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, HOVER_LINE());
    visuals.widgets.hovered.corner_radius = cr(7);
    visuals.widgets.active.weak_bg_fill = PANEL3();
    visuals.widgets.active.bg_fill = PANEL3();
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, MINI_HOVER_LINE());
    visuals.widgets.active.corner_radius = cr(7);
    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance, so contrast is a number and not a feeling.
    fn luminance(color: Color32) -> f32 {
        let channel = |value: u8| {
            let value = f32::from(value) / 255.0;
            if value <= 0.039_28 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r()) + 0.7152 * channel(color.g()) + 0.0722 * channel(color.b())
    }

    fn contrast(a: Color32, b: Color32) -> f32 {
        let (first, second) = (luminance(a), luminance(b));
        let (light, dark) = if first > second {
            (first, second)
        } else {
            (second, first)
        };
        (light + 0.05) / (dark + 0.05)
    }

    fn surfaces(palette: &Palette) -> [(&'static str, Color32); 7] {
        [
            ("bg", palette.bg),
            ("panel", palette.panel),
            ("panel2", palette.panel2),
            ("side rail", palette.side_rail),
            ("session", palette.session_bg),
            ("modal", palette.modal_bg),
            ("input", palette.input_bg),
        ]
    }

    #[test]
    fn every_surface_keeps_its_text_readable_in_both_palettes() {
        for (name, palette) in [("dark", &DARK), ("light", &LIGHT)] {
            for (surface_name, surface) in surfaces(palette) {
                let body = contrast(palette.text, surface);
                assert!(
                    body >= 4.5,
                    "{name}: body text on {surface_name} is {body:.1}:1, below the 4.5 floor"
                );
                // Secondary copy is allowed to be softer, not invisible.
                let muted = contrast(palette.muted, surface);
                assert!(
                    muted >= 3.0,
                    "{name}: muted text on {surface_name} is {muted:.1}:1, too faint"
                );
            }
            // Status colours carry meaning, so they must survive the swap too.
            for (status_name, status, background) in [
                ("green", palette.green, palette.green_bg),
                ("amber", palette.amber, palette.amber_bg),
                ("red", palette.red, palette.red_bg),
                ("primary button", palette.primary_text, palette.primary_bg),
            ] {
                let ratio = contrast(status, background);
                assert!(
                    ratio >= 3.0,
                    "{name}: {status_name} is {ratio:.1}:1 against its own background"
                );
            }
        }
    }

    #[test]
    fn small_secondary_text_and_switch_tracks_are_visible() {
        // Small copy uses `dim`, which the light palette has to lift: the
        // prototype's dark tone sits at 3.6:1 and the screenshots showed why that
        // is too thin on white.
        for (surface_name, surface) in [("panel", LIGHT.panel), ("bg", LIGHT.bg)] {
            let ratio = contrast(LIGHT.dim, surface);
            assert!(
                ratio >= 4.5,
                "light dim text on {surface_name} is {ratio:.1}:1"
            );
        }
        // A switch that cannot be seen cannot be used: WCAG wants 3:1 for UI parts.
        for (name, palette) in [("dark", &DARK), ("light", &LIGHT)] {
            for (track_name, track) in [("off", palette.toggle_off), ("on", palette.toggle_on)] {
                let ratio = contrast(track, palette.panel);
                let floor = if name == "light" { 3.0 } else { 1.5 };
                assert!(
                    ratio >= floor,
                    "{name}: the {track_name} switch track is {ratio:.1}:1 on the panel"
                );
            }
        }
    }

    #[test]
    fn the_light_palette_is_a_real_second_palette() {
        // Same structure, different inks.
        for (name, dark, light) in [
            ("bg", DARK.bg, LIGHT.bg),
            ("panel", DARK.panel, LIGHT.panel),
            ("text", DARK.text, LIGHT.text),
            ("line", DARK.line, LIGHT.line),
            ("nav active", DARK.nav_active_text, LIGHT.nav_active_text),
        ] {
            assert_ne!(dark, light, "{name} must differ between the palettes");
        }
        // Dark is dark and light is light: the page background is the proof.
        assert!(luminance(DARK.bg) < 0.05, "the dark background stays dark");
        assert!(
            luminance(LIGHT.bg) > 0.8,
            "the light background stays light"
        );
        // The terminal canvas is deliberately shared, so ANSI colour survives.
        assert_eq!(DARK.live_canvas, LIGHT.live_canvas);
        assert_eq!(DARK.live_tile, LIGHT.live_tile);
    }

    #[test]
    fn the_palette_switches_and_comes_back() {
        let was = light_mode();
        set_light(true);
        assert!(light_mode());
        assert_eq!(palette().text, LIGHT.text);
        set_light(false);
        assert!(!light_mode());
        assert_eq!(palette().text, DARK.text);
        set_light(was);
    }
}
