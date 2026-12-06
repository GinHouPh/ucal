//! Page renderers, one module per prototype page.

pub mod activity;
pub mod agents;
pub mod compare;
pub mod live;
pub mod overview;
pub mod profiles;
pub mod projects;
pub mod sessions;
pub mod settings;

use crate::app::AppState;
use eframe::egui::{Align, Color32, Layout, Ui};

type StatRow = (
    &'static str,
    &'static str,
    String,
    Color32,
    Vec<(String, Color32)>,
);

/// `.pagehead` as refined by the prototype CSS: the title block is hidden,
/// leaving only the right-aligned action buttons above the content.
pub fn page_actions(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
    ui.add_space(12.0);
}

/// `.stats` row shared by Overview and All sessions.
pub fn stats_row(app: &AppState, ui: &mut Ui) {
    let gap = 11.0;
    let width = ui.available_width();
    let card = ((width - gap * 3.0) / 4.0).floor();
    let running = format!("{} running", app.running_count());
    let waiting = format!("{} waiting", app.waiting_count());
    let missing = format!("{} need setup", app.missing_agent_count());
    let rows: [StatRow; 4] = [
        (
            "Active sessions",
            "◉",
            format!("{:02}", app.active_count()),
            crate::theme::TEXT(),
            vec![
                (running, crate::theme::GREEN()),
                (waiting, crate::theme::DIM()),
            ],
        ),
        (
            "Projects",
            "▦",
            format!("{:02}", app.projects().len()),
            crate::theme::TEXT(),
            vec![("Local project workspaces".into(), crate::theme::DIM())],
        ),
        (
            "Available agents",
            "◇",
            format!("{:02}", app.available_agent_count()),
            crate::theme::TEXT(),
            vec![(missing, crate::theme::DIM())],
        ),
        (
            "Workspace health",
            "↗",
            "Healthy".into(),
            crate::theme::GREEN(),
            if app.is_live() {
                vec![
                    ("Live PTY sessions".into(), crate::theme::GREEN()),
                    ("local store on disk".into(), crate::theme::DIM()),
                ]
            } else {
                vec![
                    ("Local prototype state".into(), crate::theme::DIM()),
                    ("no live process checks".into(), crate::theme::DIM()),
                ]
            },
        ),
    ];
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (label, glyph, value, color, foot) in rows.iter() {
            ui.vertical(|ui| {
                ui.set_width(card);
                let pieces: Vec<(&str, Color32)> = foot
                    .iter()
                    .map(|(text, color)| (text.as_str(), *color))
                    .collect();
                crate::widgets::stat_card(ui, label, glyph, value, *color, &pieces);
            });
        }
    });
    ui.add_space(17.0);
}

/// Two column `.grid`: 1.6fr content + 0.85fr sidebar, collapsing under 1050px.
pub struct Columns {
    pub left: f32,
    pub right: f32,
    pub gap: f32,
    pub stacked: bool,
}

pub fn columns(ui: &Ui) -> Columns {
    let width = ui.available_width();
    let gap = 13.0;
    if width < 1050.0 {
        return Columns {
            left: width,
            right: width,
            gap,
            stacked: true,
        };
    }
    let left = ((width - gap) * (1.6 / 2.45)).floor();
    Columns {
        left,
        right: width - gap - left,
        gap,
        stacked: false,
    }
}

/// Three-column card grid (`repeat(3, 1fr)`, two columns below 1050px) with
/// explicit cell rects so every card shares the same width and row height.
pub fn card_rows(
    ui: &mut Ui,
    count: usize,
    row_height: f32,
    mut add: impl FnMut(&mut Ui, usize, eframe::egui::Rect),
) {
    let width = ui.available_width();
    let columns = if width < 1050.0 { 2 } else { 3 };
    let gap = 11.0;
    let cell = ((width - gap * (columns as f32 - 1.0)) / columns as f32).floor();
    let rows = count.div_ceil(columns);
    for row in 0..rows {
        let (rect, _) = ui.allocate_exact_size(
            eframe::egui::Vec2::new(width, row_height),
            eframe::egui::Sense::hover(),
        );
        for column in 0..columns {
            let index = row * columns + column;
            if index >= count {
                break;
            }
            let min = eframe::egui::pos2(rect.left() + column as f32 * (cell + gap), rect.top());
            let cell_rect =
                eframe::egui::Rect::from_min_size(min, eframe::egui::Vec2::new(cell, row_height));
            add(ui, index, cell_rect);
        }
        ui.add_space(gap);
    }
}

pub fn panel_gap(ui: &mut Ui) {
    ui.add_space(13.0);
}
