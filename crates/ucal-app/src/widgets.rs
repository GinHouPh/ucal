//! Styled primitives matching the prototype's CSS components.

use crate::theme::*;
use eframe::egui::{
    self, Align, Color32, FontId, Frame, Layout, Margin, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BtnKind {
    Primary,
    Ghost,
    Icon,
    Mini,
    Small,
}

pub fn button(ui: &mut Ui, label: &str, kind: BtnKind) -> Response {
    let (font, base_text, base_bg, base_line, pad, hover_text, hover_bg, hover_line) = match kind {
        BtnKind::Primary => (
            bold(13.0),
            PRIMARY_TEXT(),
            Some(PRIMARY_BG()),
            None,
            Vec2::new(13.0, 9.0),
            PRIMARY_TEXT(),
            Some(PRIMARY_HOVER()),
            None,
        ),
        BtnKind::Ghost => (
            sans(13.0),
            TEXT(),
            Some(PANEL2()),
            Some(LINE()),
            Vec2::new(12.0, 9.0),
            TEXT(),
            Some(PANEL2()),
            Some(GHOST_HOVER_LINE()),
        ),
        BtnKind::Icon => (
            sans(11.0),
            MUTED(),
            Some(PANEL()),
            Some(LINE()),
            // A generous hit target: icon buttons are small glyphs and were
            // easy to miss (the sidebar chevron especially).
            Vec2::new(12.0, 9.0),
            TEXT(),
            Some(PANEL()),
            Some(HOVER_LINE()),
        ),
        BtnKind::Mini => (
            sans(9.0),
            MUTED(),
            Some(PANEL2()),
            Some(LINE()),
            Vec2::new(7.0, 5.0),
            TEXT(),
            Some(PANEL2()),
            Some(MINI_HOVER_LINE()),
        ),
        BtnKind::Small => (
            sans(10.0),
            MUTED(),
            None,
            None,
            Vec2::new(5.0, 5.0),
            GREEN(),
            None,
            None,
        ),
    };

    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), base_text);
    let size = galley.size() + pad * 2.0;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();
    let (text_color, bg, line) = if hovered {
        (hover_text, hover_bg, hover_line)
    } else {
        (base_text, base_bg, base_line)
    };
    let galley = if text_color == base_text {
        galley
    } else {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font, text_color)
    };
    if let Some(bg) = bg {
        let stroke = line.map_or(Stroke::NONE, |color| Stroke::new(1.0_f32, color));
        ui.painter().rect(
            rect,
            cr(match kind {
                BtnKind::Mini => 6,
                _ => 8,
            }),
            bg,
            stroke,
            StrokeKind::Inside,
        );
    }
    centered_galley(ui, rect.center(), galley, text_color);
    // Checklist G2: the button is hand-painted, so the accessibility tree
    // only knows it through this widget info.
    response.widget_info(|| {
        eframe::egui::WidgetInfo::labeled(eframe::egui::WidgetType::Button, true, label.to_owned())
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn centered_galley(
    ui: &Ui,
    center: egui::Pos2,
    galley: std::sync::Arc<egui::Galley>,
    color: Color32,
) {
    let position = center - galley.size() / 2.0;
    ui.painter().galley(position, galley, color);
}

/// Same visuals as [`button`] but stretched to `width` (`.agentactions button{flex:1}`).
pub fn button_fill(ui: &mut Ui, label: &str, kind: BtnKind, width: f32) -> Response {
    let (font, base_text, pad) = match kind {
        BtnKind::Primary => (bold(13.0), PRIMARY_TEXT(), Vec2::new(13.0, 9.0)),
        BtnKind::Ghost => (sans(13.0), TEXT(), Vec2::new(12.0, 9.0)),
        BtnKind::Icon => (sans(11.0), MUTED(), Vec2::new(7.0, 4.0)),
        BtnKind::Mini => (sans(9.0), MUTED(), Vec2::new(7.0, 5.0)),
        BtnKind::Small => (sans(10.0), MUTED(), Vec2::new(5.0, 5.0)),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), base_text);
    let height = galley.size().y + pad.y * 2.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = response.hovered();
    let (bg, line, text_color) = match kind {
        BtnKind::Primary => (
            Some(if hovered {
                PRIMARY_HOVER()
            } else {
                PRIMARY_BG()
            }),
            None,
            PRIMARY_TEXT(),
        ),
        BtnKind::Ghost => (
            Some(PANEL2()),
            Some(if hovered { GHOST_HOVER_LINE() } else { LINE() }),
            TEXT(),
        ),
        BtnKind::Mini => (
            Some(PANEL2()),
            Some(if hovered { MINI_HOVER_LINE() } else { LINE() }),
            if hovered { TEXT() } else { MUTED() },
        ),
        _ => (
            Some(PANEL()),
            Some(if hovered { HOVER_LINE() } else { LINE() }),
            if hovered { TEXT() } else { MUTED() },
        ),
    };
    let galley = if text_color == base_text {
        galley
    } else {
        ui.painter()
            .layout_no_wrap(label.to_owned(), font, text_color)
    };
    if let Some(bg) = bg {
        let stroke = line.map_or(Stroke::NONE, |color| Stroke::new(1.0_f32, color));
        ui.painter().rect(
            rect,
            cr(match kind {
                BtnKind::Mini => 6,
                _ => 8,
            }),
            bg,
            stroke,
            StrokeKind::Inside,
        );
    }
    centered_galley(ui, rect.center(), galley, text_color);
    // Checklist G2: the button is hand-painted, so the accessibility tree
    // only knows it through this widget info.
    response.widget_info(|| {
        eframe::egui::WidgetInfo::labeled(eframe::egui::WidgetType::Button, true, label.to_owned())
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn text(ui: &mut Ui, value: impl Into<String>, font: FontId, color: Color32) -> Response {
    ui.add(egui::Label::new(RichText::new(value).font(font).color(color)).selectable(false))
}

pub fn wrapped(ui: &mut Ui, value: impl Into<String>, font: FontId, color: Color32) -> Response {
    ui.add(
        egui::Label::new(RichText::new(value).font(font).color(color))
            .wrap()
            .selectable(false),
    )
}

pub fn hline(ui: &mut Ui, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, color);
}

/// Padded container (CSS padding).
pub fn pad<R>(ui: &mut Ui, x: i8, y: i8, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .inner_margin(Margin::symmetric(x, y))
        .show(ui, |ui| add(ui))
        .inner
}

/// `.panel` surface: #121922, 1px #263442, radius 12.
pub fn panel<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width();
    Frame::new()
        .fill(PANEL())
        .stroke(Stroke::new(1.0_f32, LINE()))
        .corner_radius(cr(12))
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            add(ui)
        })
        .inner
}

/// `.panelhead`: title 12px/700 + 9px mono subscript, right-aligned tools.
pub fn panel_head<R>(ui: &mut Ui, title: &str, sub: &str, right: impl FnOnce(&mut Ui) -> R) -> R {
    let result = pad(ui, 15, 13, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            text(ui, title, bold(12.0), TEXT());
            if !sub.is_empty() {
                text(ui, sub, mono(9.0), DIM());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| right(ui))
                .inner
        })
        .inner
    });
    hline(ui, LINE());
    result
}

/// `.stats` card: label + glyph, 24px value, 9px footnote pieces.
pub fn stat_card(
    ui: &mut Ui,
    label: &str,
    glyph: &str,
    value: &str,
    value_color: Color32,
    foot: &[(&str, Color32)],
) {
    panel(ui, |ui| {
        pad(ui, 15, 13, |ui| {
            ui.horizontal(|ui| {
                text(ui, label, sans(10.0), MUTED());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    text(ui, glyph, sans(10.0), MUTED());
                });
            });
            ui.add_space(4.0);
            text(ui, value, bold(24.0), value_color);
            ui.add_space(1.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (index, (piece, color)) in foot.iter().enumerate() {
                    if index > 0 {
                        text(ui, "·", sans(9.0), DIM());
                    }
                    text(ui, *piece, sans(9.0), *color);
                }
            });
        });
    });
}

/// `.badge` pill with leading dot.
pub fn badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) -> Response {
    let font = mono(8.0);
    let galley = ui.painter().layout_no_wrap(label.to_uppercase(), font, fg);
    let size = Vec2::new(galley.size().x + 6.0 + 4.0 + 14.0, 16.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, cr(8), bg);
    let dot = rect.left() + 7.0;
    ui.painter()
        .circle_filled(egui::pos2(dot + 3.0, rect.center().y), 3.0, fg);
    ui.painter().galley(
        egui::pos2(dot + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        fg,
    );
    response
}

/// `.progress` bar, 3px tall, radius 4; amber when the session waits for input.
pub fn progress(ui: &mut Ui, percent: u8, waiting: bool) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 3.0), Sense::hover());
    ui.painter().rect_filled(rect, cr(2), TRACK());
    let filled = (width * f32::from(percent) / 100.0).max(0.0);
    if filled > 0.5 {
        let bar = egui::Rect::from_min_size(rect.min, Vec2::new(filled, 3.0));
        let color = if waiting { AMBER() } else { GREEN() };
        ui.painter().rect_filled(bar, cr(2), color);
    }
}

/// Ellipsizes `text` to `width` using the painter's metrics.
pub fn truncate_to_width(ui: &Ui, text: &str, font: egui::FontId, width: f32) -> String {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), TEXT());
    if galley.size().x <= width {
        return text.to_owned();
    }
    let dots = "\u{2026}";
    let mut result = String::new();
    for character in text.chars() {
        let candidate = format!("{result}{character}{dots}");
        let measured = ui
            .painter()
            .layout_no_wrap(candidate.clone(), font.clone(), TEXT());
        if measured.size().x > width {
            break;
        }
        result.push(character);
    }
    if !result.ends_with(dots) {
        result.push_str(dots);
    }
    result
}

/// Schema v2 status vocabulary: colour + shape, never colour alone.
/// Running pulses (static here), waiting wears a halo, idle is hollow, error
/// is a diamond; finished states are a neutral filled dot.
pub fn status_dot(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    status: crate::engine::SessionStatus,
) {
    use crate::engine::SessionStatus::*;
    match status {
        Running => {
            painter.circle_filled(center, radius, GREEN());
        }
        Waiting => {
            painter.circle_filled(center, radius, AMBER());
            let halo = Stroke::new(2.5_f32, AMBER().gamma_multiply(0.35));
            painter.circle_stroke(center, radius + 2.5, halo);
        }
        Idle => {
            painter.circle_stroke(center, radius, Stroke::new(1.5_f32, IDLE_C()));
        }
        Error => {
            // A diamond: the square rotated 45 degrees.
            let points = [
                egui::pos2(center.x, center.y - radius),
                egui::pos2(center.x + radius, center.y),
                egui::pos2(center.x, center.y + radius),
                egui::pos2(center.x - radius, center.y),
            ];
            painter.add(egui::Shape::convex_polygon(
                points.to_vec(),
                RED(),
                Stroke::NONE,
            ));
        }
        Done | Exited | Interrupted => {
            painter.circle_filled(center, radius, IDLE_C());
        }
    }
}

/// `.stat` pill: status dot (shape-coded), label, 1px border in the status
/// colour at 45% over the panel.
pub fn status_pill(ui: &mut Ui, status: crate::engine::SessionStatus) -> Response {
    use crate::engine::SessionStatus::*;
    let color = match status {
        Running => GREEN(),
        Waiting => AMBER(),
        Idle => IDLE_C(),
        Error => RED(),
        Done | Exited | Interrupted => IDLE_C(),
    };
    let galley = ui
        .painter()
        .layout_no_wrap(status.label().to_owned(), mono(9.5), color);
    let size = Vec2::new(galley.size().x + 8.0 + 4.0 + 12.0, 18.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let border = Stroke::new(1.0_f32, color.gamma_multiply(0.55));
    ui.painter().rect(
        rect,
        cr(9),
        Color32::TRANSPARENT,
        border,
        egui::StrokeKind::Inside,
    );
    status_dot(
        ui.painter(),
        egui::pos2(rect.left() + 7.0, rect.center().y),
        3.0,
        status,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 14.0, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    response
}

/// Agent icon chip (`.agenticon`).
pub fn agent_chip(ui: &mut Ui, glyph: &str, style: (Color32, Color32), size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect_filled(rect, cr(7), style.0);
    let font = bold(size * 0.42);
    let galley = ui.painter().layout_no_wrap(glyph.to_owned(), font, style.1);
    centered_galley(ui, rect.center(), galley, style.1);
}

/// `.folder` square used by projects.
pub fn folder_chip(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect_filled(rect, cr(6), FOLDER_BG());
    let font = sans(size * 0.55);
    let galley = ui
        .painter()
        .layout_no_wrap("▱".to_owned(), font, FOLDER_TEXT());
    centered_galley(ui, rect.center(), galley, FOLDER_TEXT());
}

/// `.toggle` switch, 34 x 19.
pub fn toggle(ui: &mut Ui, on: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(34.0, 19.0), Sense::click());
    let bg = if on { TOGGLE_ON() } else { TOGGLE_OFF() };
    ui.painter().rect_filled(rect, cr(10), bg);
    let knob_color = if on {
        TOGGLE_KNOB_ON()
    } else {
        TOGGLE_KNOB_OFF()
    };
    let x = if on {
        rect.right() - 2.0 - 7.5
    } else {
        rect.left() + 2.0 + 7.5
    };
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 7.5, knob_color);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Styled text input (`.search` / `.field input` / `textarea`).
pub fn input(ui: &mut Ui, id: &str, buffer: &mut String, hint: &str, width: f32) -> Response {
    let inner = Frame::new()
        .fill(INPUT_BG())
        .stroke(Stroke::new(1.0_f32, LINE()))
        .corner_radius(cr(7))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_width(width.max(40.0));
            ui.add(
                egui::TextEdit::singleline(buffer)
                    .id_salt(id)
                    .frame(false)
                    .desired_width(f32::INFINITY)
                    .font(sans(10.0))
                    .text_color(TEXT())
                    .hint_text(RichText::new(hint).font(sans(10.0)).color(DIM())),
            )
        });
    inner.inner
}

/// Same frame as `input`, but the characters are masked: a value typed here is
/// on its way to the OS keychain and should not sit on screen.
pub fn secret_input(
    ui: &mut Ui,
    id: &str,
    buffer: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let inner = Frame::new()
        .fill(INPUT_BG())
        .stroke(Stroke::new(1.0_f32, LINE()))
        .corner_radius(cr(7))
        .inner_margin(Margin::symmetric(9, 7))
        .show(ui, |ui| {
            ui.set_width(width.max(40.0));
            ui.add(
                egui::TextEdit::singleline(buffer)
                    .id_salt(id)
                    .frame(false)
                    .password(true)
                    .desired_width(f32::INFINITY)
                    .font(mono(10.0))
                    .text_color(TEXT())
                    .hint_text(RichText::new(hint).font(mono(10.0)).color(DIM())),
            )
        });
    inner.inner
}

pub fn text_area(ui: &mut Ui, id: &str, buffer: &mut String, hint: &str, rows: usize) -> Response {
    let inner = Frame::new()
        .fill(INPUT_BG())
        .stroke(Stroke::new(1.0_f32, LINE()))
        .corner_radius(cr(8))
        .inner_margin(Margin::symmetric(10, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width() - 2.0);
            ui.add(
                egui::TextEdit::multiline(buffer)
                    .id_salt(id)
                    .frame(false)
                    .desired_rows(rows)
                    .desired_width(f32::INFINITY)
                    .font(sans(10.0))
                    .text_color(TEXT())
                    .hint_text(RichText::new(hint).font(sans(10.0)).color(DIM())),
            )
        });
    inner.inner
}

/// Styled `<select>`: returns the new value when the user picks another option.
pub fn select(
    ui: &mut Ui,
    id: &str,
    current: &str,
    options: &[(String, String)],
    width: f32,
) -> Option<String> {
    let selected_label = options
        .iter()
        .find(|(value, _)| value == current)
        .map(|(_, label)| label.clone())
        .unwrap_or_else(|| current.to_owned());
    let mut chosen = current.to_owned();
    ui.scope(|ui| {
        let visuals = ui.visuals_mut();
        visuals.widgets.inactive.weak_bg_fill = INPUT_BG();
        visuals.widgets.inactive.bg_fill = INPUT_BG();
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE());
        visuals.widgets.inactive.corner_radius = cr(7);
        visuals.widgets.hovered.weak_bg_fill = PANEL2();
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, HOVER_LINE());
        visuals.widgets.hovered.corner_radius = cr(7);
        visuals.override_text_color = Some(TEXT());
        egui::ComboBox::from_id_salt(id)
            .width(width)
            .selected_text(RichText::new(selected_label).font(sans(10.0)))
            .show_ui(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (value, label) in options {
                    ui.selectable_value(
                        &mut chosen,
                        value.clone(),
                        RichText::new(label).font(sans(10.0)),
                    );
                }
            });
    });
    (chosen != current).then_some(chosen)
}

pub fn field_label(ui: &mut Ui, label: &str) {
    text(ui, label, sans(10.0), MUTED());
}

/// `.notice` banner.
pub fn notice(ui: &mut Ui, message: &str) {
    Frame::new()
        .fill(NOTICE_BG())
        .stroke(Stroke::new(1.0_f32, NOTICE_LINE()))
        .corner_radius(cr(9))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            wrapped(ui, message, sans(10.0), NOTICE_TEXT());
        });
}

/// `.empty` placeholder.
/// Empty state with one action: the shortest path out of the emptiness.
pub fn empty_action(ui: &mut Ui, message: &str, label: &str) -> bool {
    let width = ui.available_width();
    let galley = ui.painter().layout(
        message.to_owned(),
        sans(11.0),
        MUTED(),
        (width - 32.0).max(40.0),
    );
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(width, 96.0 + galley.size().y), Sense::hover());
    let galley_height = galley.size().y;
    centered_galley(
        ui,
        egui::pos2(rect.center().x, rect.top() + 30.0 + galley_height / 2.0),
        galley,
        MUTED(),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_max(
                egui::pos2(rect.left(), rect.top() + 30.0 + galley_height + 12.0),
                rect.max,
            ))
            .layout(egui::Layout::top_down(egui::Align::Center)),
        |ui| button(ui, label, BtnKind::Primary).clicked(),
    )
    .inner
}

pub fn empty(ui: &mut Ui, message: &str) {
    let width = ui.available_width();
    let galley = ui.painter().layout(
        message.to_owned(),
        sans(11.0),
        MUTED(),
        (width - 32.0).max(40.0),
    );
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(width, 64.0 + galley.size().y), Sense::hover());
    centered_galley(ui, rect.center(), galley, MUTED());
}

/// `.summaryline` with a leading marker and optional code span.
pub fn summary_line(ui: &mut Ui, marker: &str, marker_color: Color32, body: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        text(ui, marker, sans(10.0), marker_color);
        wrapped(ui, body, sans(10.0), SUMMARY_TEXT());
    });
}

pub fn summary_code_line(ui: &mut Ui, marker: &str, label: &str, code: &str, code_color: Color32) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        text(ui, marker, sans(10.0), DIM());
        text(ui, label, sans(10.0), SUMMARY_TEXT());
        text(ui, code, mono(9.0), code_color);
    });
}
