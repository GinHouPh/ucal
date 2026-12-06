//! Schema v2 Compare view (`renderCmp`) on the honest subset of data.
//!
//! The prototype ranks agent attempts by their transcript: diff sizes, tool
//! calls, test outcomes. A real UCAL session is a VT100 stream the app never
//! reads (the standing product rule), so this view compares only what UCAL
//! owns - status, branch, worktree, exit code, uptime - and says so by name.

use crate::actions::Action;
use crate::app::AppState;
use crate::cards::status_badge;
use crate::engine::Session;
use crate::theme::*;
use crate::widgets::{agent_chip, button, hline, text, wrapped, BtnKind};
use eframe::egui::{
    self, Align, Color32, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder, Vec2,
};

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    // The selection starts on the first three sessions, like the prototype.
    if app.compare_sel.is_empty() {
        app.compare_sel = app
            .sessions()
            .iter()
            .take(3)
            .map(|session| session.id.clone())
            .collect();
    }

    text(ui, "Compare results", semi(16.0), TEXT());
    ui.add_space(3.0);
    text(
        ui,
        "Same task, different agents. Pick the branch you want to keep.",
        sans(11.5),
        MUTED(),
    );
    ui.add_space(12.0);

    chips(app, ui, actions);
    ui.add_space(14.0);

    let selected = app
        .sessions()
        .iter()
        .filter(|session| app.compare_sel.contains(&session.id))
        .cloned()
        .collect::<Vec<_>>();
    if selected.is_empty() {
        text(
            ui,
            "Choose two or more sessions above to compare them.",
            sans(12.0),
            MUTED(),
        );
        return;
    }

    let width = ui.available_width();
    let gap = 12.0;
    let columns = (width / 300.0).floor().max(1.0) as usize;
    let cell = ((width - gap * (columns as f32 - 1.0)) / columns as f32).floor();
    let rows = selected.len().div_ceil(columns);
    let row_height = 250.0;
    for row in 0..rows {
        let (band, _) = ui.allocate_exact_size(Vec2::new(width, row_height + gap), Sense::hover());
        for column in 0..columns {
            let index = row * columns + column;
            if index >= selected.len() {
                break;
            }
            let min = egui::pos2(band.left() + column as f32 * (cell + gap), band.top());
            let rect = Rect::from_min_size(min, Vec2::new(cell, row_height));
            card(app, ui, &selected[index], rect, actions);
        }
    }

    ui.add_space(18.0);
    text(ui, "Files touched", semi(12.5), TEXT());
    ui.add_space(6.0);
    wrapped(
        ui,
        "Not shown: which files changed, how many lines, and which attempt passed \
         its tests are transcript facts. UCAL never reads terminal content, so it \
         cannot rank branches by their diffs - open the panes and judge there.",
        sans(11.5),
        MUTED(),
    );
}

/// `.chipsel` row: one toggle chip per session.
fn chips(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    let sessions = app.sessions().to_vec();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for session in &sessions {
            let agent = app.agent(&session.agent);
            let on = app.compare_sel.contains(&session.id);
            let name = agent
                .map(|agent| agent.name.clone())
                .unwrap_or_else(|| session.agent.clone());
            let label = format!("{name} · {}", app.project_name(&session.project));
            let galley = ui
                .painter()
                .layout_no_wrap(label.clone(), sans(11.0), TEXT());
            let size = Vec2::new(galley.size().x + 34.0, 24.0);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let border = if on { ACCENT() } else { LINE() };
            ui.painter().rect(
                rect,
                cr(9),
                if on { PANEL2() } else { Color32::TRANSPARENT },
                Stroke::new(1.0_f32, border),
                egui::StrokeKind::Inside,
            );
            if let Some(agent) = agent {
                agent_chip(ui, &agent.icon, agent.style.chip(), 16.0);
            }
            ui.painter().galley(
                egui::pos2(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0),
                galley,
                TEXT(),
            );
            if response.clicked() {
                actions.push(Action::CompareToggle(session.id.clone()));
            }
        }
    });
}

/// A compare card at an explicit rect: identity, status pill, UCAL-owned facts.
fn card(app: &mut AppState, ui: &mut Ui, session: &Session, rect: Rect, actions: &mut Vec<Action>) {
    let agent = app.agent(&session.agent).cloned();
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_clip_rect(rect);
            // Schema `.card`: 1px border, 2px top border in the agent colour,
            // and the card fills its grid cell with the action row pinned to
            // the bottom (`margin-top: auto`).
            let top_color = agent
                .as_ref()
                .map(|agent| agent.style.chip().0)
                .unwrap_or_else(ACCENT);
            Frame::new()
                .fill(PANEL())
                .stroke(Stroke::new(1.0_f32, LINE()))
                .corner_radius(cr(3))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(rect.width() - 24.0);
                    ui.set_min_height(rect.height() - 24.0);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.painter().rect_filled(
                        egui::Rect::from_min_size(
                            ui.cursor().min - Vec2::new(12.0, 12.0),
                            Vec2::new(rect.width() - 22.0, 2.0),
                        ),
                        0,
                        top_color,
                    );
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        if let Some(agent) = &agent {
                            agent_chip(ui, &agent.icon, agent.style.chip(), 22.0);
                        }
                        ui.vertical(|ui| {
                            text(
                                ui,
                                agent
                                    .as_ref()
                                    .map(|agent| agent.name.clone())
                                    .unwrap_or_else(|| session.agent.clone()),
                                semi(12.0),
                                TEXT(),
                            );
                            text(
                                ui,
                                format!(
                                    "{} · {}",
                                    app.project_name(&session.project),
                                    session.branch
                                ),
                                sans(10.0),
                                MUTED(),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            status_badge(ui, session.status);
                        });
                    });
                    ui.add_space(10.0);
                    kv_row(ui, "Uptime", &session.elapsed);
                    kv_row(
                        ui,
                        "Worktree",
                        session.worktree.as_deref().unwrap_or("in place"),
                    );
                    kv_row(
                        ui,
                        "Exit code",
                        &session
                            .exit_code
                            .map(|code| code.to_string())
                            .unwrap_or_else(|| "not recorded".to_owned()),
                    );
                    ui.add_space(8.0);
                    hline(ui, LINE());
                    // Stretch: the action row pins to the card bottom.
                    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                        ui.set_min_height(ui.available_height().max(0.0));
                        ui.add_space(10.0);
                        if button(ui, "Open pane", BtnKind::Ghost).clicked() {
                            actions.push(Action::GoLive(session.project.clone()));
                        }
                    });
                });
        },
    );
}

/// `.kv` row: mute label left, value right, ellipsized to the row width.
fn kv_row(ui: &mut Ui, label: &str, value: &str) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 16.0), Sense::hover());
    let label_galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), sans(11.5), DIM());
    let label_width = label_galley.size().x;
    ui.painter().galley(
        egui::pos2(rect.left(), rect.center().y - label_galley.size().y / 2.0),
        label_galley,
        DIM(),
    );
    let value_galley = ui
        .painter()
        .layout_no_wrap(value.to_owned(), sans(11.5), TEXT());
    let value_width = value_galley.size().x.min(rect.width() - label_width - 14.0);
    ui.painter().galley(
        egui::pos2(
            rect.right() - value_width - 4.0,
            rect.center().y - value_galley.size().y / 2.0,
        ),
        value_galley.clone(),
        TEXT(),
    );
}
