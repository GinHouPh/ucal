//! Composite cards: sessions, activity rows, live tiles.

use crate::actions::Action;
use crate::app::AppState;
use crate::engine::{Activity, Session};
use crate::theme::*;
use crate::widgets::{agent_chip, button, hline, progress, text, wrapped, BtnKind};
use eframe::egui::{
    self, Align, Color32, Frame, Layout, Margin, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2,
};

/// Schema v2 status colour per state (shape lives in []).
pub fn status_color(status: crate::engine::SessionStatus) -> Color32 {
    use crate::engine::SessionStatus::*;
    match status {
        Running => GREEN(),
        Waiting => AMBER(),
        Idle => IDLE_C(),
        Done | Exited | Interrupted => IDLE_C(),
        Error => RED(),
    }
}

pub fn status_badge(ui: &mut Ui, status: crate::engine::SessionStatus) -> Response {
    crate::widgets::status_pill(ui, status)
}

/// `.session` card (Overview grid).
pub fn session_card(
    ui: &mut Ui,
    app: &AppState,
    session: &Session,
    actions: &mut Vec<Action>,
    width: f32,
) {
    let selected = app.selected_session == session.id;
    let stroke = if selected {
        Stroke::new(1.0_f32, SESSION_FOCUS())
    } else {
        Stroke::new(1.0_f32, SESSION_LINE())
    };
    let response = Frame::new()
        .fill(SESSION_BG())
        .stroke(stroke)
        .corner_radius(cr(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width((width - 24.0).max(60.0));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let agent = app.agent(&session.agent);
                if let Some(agent) = agent {
                    agent_chip(ui, &agent.icon, agent.style.chip(), 24.0);
                    text(ui, agent.name.clone(), bold(11.0), TEXT());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    status_badge(ui, session.status);
                });
            });
            ui.add_space(10.0);
            wrapped(ui, session.title.clone(), semi(12.0), TEXT());
            ui.add_space(5.0);
            wrapped(ui, session.desc.clone(), sans(10.0), MUTED());
            ui.add_space(10.0);
            progress(
                ui,
                session.progress,
                session.status == crate::engine::SessionStatus::Waiting,
            );
            ui.add_space(9.0);
            hline(ui, SMETA_LINE());
            ui.add_space(9.0);
            ui.horizontal(|ui| {
                text(ui, format!("⎇ {}", session.branch), mono(9.0), BRANCH());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    text(ui, session.elapsed.clone(), mono(9.0), DIM());
                });
            });
        })
        .response;
    if response.interact(Sense::click()).clicked() {
        actions.push(Action::FocusSession(session.id.clone()));
    }
    if response.hovered() {
        ui.painter().rect_stroke(
            response.rect,
            cr(10),
            Stroke::new(1.0_f32, Color32::from_rgb(0x60, 0x76, 0x89)),
            egui::StrokeKind::Inside,
        );
    }
}

/// One `.activityrow`.
pub fn activity_row(ui: &mut Ui, activity: &Activity, draw_border: bool) {
    let width = ui.available_width();
    let start = ui.cursor().min.y;
    let inner = Frame::new()
        .inner_margin(Margin::symmetric(14, 11))
        .show(ui, |ui| {
            ui.set_width((width - 28.0).max(60.0));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.horizontal_top(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(23.0), Sense::hover());
                ui.painter().rect_filled(rect, cr(7), ACTIVITY_ICO());
                let glyph = ui.painter().layout_no_wrap(
                    activity.kind.glyph().to_owned(),
                    sans(11.0),
                    GREEN(),
                );
                let position = rect.center() - glyph.size() / 2.0;
                ui.painter().galley(position, glyph, GREEN());
                ui.add_space(9.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        text(ui, activity.agent.clone(), bold(10.0), TEXT());
                        wrapped(ui, activity.text.clone(), sans(10.0), MUTED());
                    });
                    ui.add_space(3.0);
                    text(
                        ui,
                        format!("{} · {}", activity.time, activity.project),
                        mono(9.0),
                        DIM(),
                    );
                });
            });
        })
        .response;
    if draw_border {
        let y = inner.rect.bottom();
        ui.painter().hline(
            (inner.rect.left() + 14.0)..=(inner.rect.right() - 14.0),
            y - 0.5,
            Stroke::new(1.0_f32, ACTIVITY_LINE()),
        );
    }
    let _ = start;
}

/// `.live-tile` inside the live canvas.
/// The prototype's tile body, kept as the fallback for sessions whose engine
/// cannot supply a terminal grid (for example a session the store restored
/// without a live process).
fn mock_body(ui: &mut Ui, session: &Session, body: Rect, maximized: bool) {
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(body)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_clip_rect(body);
            ui.set_width(body.width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            wrapped(
                ui,
                session.title.clone(),
                bold(if maximized { 18.0 } else { 12.0 }),
                TEXT(),
            );
            ui.add_space(8.0);
            wrapped(
                ui,
                session.desc.clone(),
                sans(if maximized { 13.0 } else { 10.0 }),
                MUTED(),
            );
            ui.add_space(10.0);
            progress(
                ui,
                session.progress,
                session.status == crate::engine::SessionStatus::Waiting,
            );
            ui.add_space(12.0);
            hline(ui, LIVE_ACTIVITY_LINE());
            ui.add_space(9.0);
            text(
                ui,
                "Latest activity",
                bold(9.0),
                Color32::from_rgb(0xd5, 0xe0, 0xe9),
            );
            ui.add_space(4.0);
            ui.set_clip_rect(Rect::from_min_max(ui.cursor().min, body.max));
            wrapped(
                ui,
                session.detail.clone(),
                sans(if maximized { 12.0 } else { 9.0 }),
                LIVE_ACTIVITY_TEXT(),
            );
        },
    );
}

pub fn live_tile(
    ui: &mut Ui,
    app: &mut AppState,
    session: &Session,
    maximized: bool,
    rect: Rect,
    actions: &mut Vec<Action>,
) {
    let body_pad = if maximized { 12.0 } else { 10.0 };
    // The whole-tile click is registered first so the header buttons (added
    // later, and therefore topmost at equal distance) win the hit test.
    // In the grid the tile is also draggable: drop it on another tile to
    // swap the two panes (drag to split).
    let click = ui.interact(
        rect,
        ui.id().with(("live-tile", &session.id)),
        if maximized {
            Sense::click()
        } else {
            Sense::click_and_drag()
        },
    );
    // Checklist G2: the tile carries its session title for screen readers.
    click.widget_info(|| {
        eframe::egui::WidgetInfo::labeled(
            eframe::egui::WidgetType::Button,
            true,
            session.title.clone(),
        )
    });
    if click.clicked() {
        actions.push(Action::Maximize(session.id.clone()));
    }
    if click.drag_started() {
        actions.push(Action::DragStart(session.id.clone()));
    }
    if click.drag_stopped() {
        // egui delivers drag events to the widget that started the drag, so
        // the release position decides the target: whichever other tile's
        // surface the pointer was over when the button came up.
        let target = click
            .interact_pointer_pos()
            .and_then(|pointer| {
                app.tile_surfaces
                    .iter()
                    .find(|(id, (rect, _, _))| id.as_str() != session.id && rect.contains(pointer))
                    .map(|(id, _)| id.clone())
            })
            .unwrap_or_else(|| session.id.clone());
        actions.push(Action::DragDrop(target));
    }
    if let Some(dragging) = &app.dragging_session {
        if *dragging == session.id && click.dragged() {
            // A faint lift on the tile being carried.
            ui.painter().rect(
                rect,
                cr(if maximized { 0 } else { 10 }),
                egui::Color32::TRANSPARENT,
                Stroke::new(2.0_f32, LIVE_SELECTED()),
                egui::StrokeKind::Inside,
            );
        }
    }
    let selected = app.selected_session == session.id;
    let stroke = if selected || maximized {
        Stroke::new(1.0_f32, LIVE_SELECTED())
    } else {
        Stroke::new(1.0_f32, LIVE_TILE_LINE())
    };
    ui.painter().rect(
        rect,
        if maximized { cr(0) } else { cr(10) },
        LIVE_TILE(),
        stroke,
        egui::StrokeKind::Inside,
    );
    // Schema v2 pane header: 44px, two-line identity block (name over
    // project-and-branch), status pill and actions on the right.
    let head_height = 44.0;
    let foot_height = 24.0;
    let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), head_height));
    ui.painter().rect_filled(
        head,
        if maximized { cr(0) } else { cr(10) },
        LIVE_TILE_HEAD(),
    );
    ui.painter().hline(
        rect.x_range(),
        head.bottom() - 0.5,
        Stroke::new(1.0_f32, SESSION_LINE()),
    );

    let head_inner = Rect::from_min_max(
        head.min + Vec2::new(10.0, 7.0),
        head.max - Vec2::new(10.0, 7.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(head_inner), |ui| {
        ui.set_clip_rect(head_inner);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 9.0;
            if let Some(agent) = app.agent(&session.agent) {
                agent_chip(ui, &agent.icon, agent.style.chip(), 24.0);
                ui.spacing_mut().item_spacing.x = 9.0;
                let meta_width = (head_inner.width() - 24.0 - 9.0 - 170.0).max(60.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    text(ui, agent.name.clone(), semi(11.5), TEXT());
                    let meta = crate::widgets::truncate_to_width(
                        ui,
                        &format!(
                            "{} \u{2388} {}",
                            app.project_name(&session.project),
                            session.branch
                        ),
                        mono(9.0),
                        meta_width,
                    );
                    text(ui, meta, mono(9.0), DIM());
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if maximized {
                    if app.live_fullscreen {
                        if button(ui, "⤢ Exit fullscreen", BtnKind::Mini).clicked() {
                            actions.push(Action::ToggleLiveFullscreen);
                        }
                        ui.add_space(7.0);
                    }
                    if button(ui, "⇩ Export transcript", BtnKind::Mini).clicked() {
                        actions.push(Action::ExportTranscript(session.id.clone()));
                    }
                    ui.add_space(7.0);
                } else {
                    let _ = button(ui, "▣ Maximize", BtnKind::Mini);
                }
                ui.add_space(7.0);
                if session.read_only {
                    crate::widgets::badge(ui, "READ-ONLY", AMBER(), AMBER_BG());
                    ui.add_space(7.0);
                }
                status_badge(ui, session.status);
                if app.focused_tile.as_deref() == Some(session.id.as_str()) {
                    ui.add_space(7.0);
                    text(ui, "⌨ FOCUS", mono(8.0), GREEN());
                }
            });
        });
    });

    let foot = Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - foot_height),
        rect.max,
    );
    ui.painter().hline(
        rect.x_range(),
        foot.top() - 0.5,
        Stroke::new(1.0_f32, LIVE_ACTIVITY_LINE()),
    );
    let foot_inner = Rect::from_min_max(
        foot.min + Vec2::new(10.0, 6.0),
        foot.max - Vec2::new(10.0, 6.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(foot_inner), |ui| {
        ui.set_clip_rect(foot_inner);
        ui.horizontal(|ui| {
            // The footer is part of the terminal body, so it keeps terminal ink.
            text(
                ui,
                format!(
                    "{} · {}",
                    app.project_name(&session.project),
                    session.branch
                ),
                mono(9.0),
                crate::theme::TERM_DIM,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                text(
                    ui,
                    session.elapsed.clone(),
                    mono(9.0),
                    crate::theme::TERM_DIM,
                );
            });
        });
    });

    let body = Rect::from_min_max(
        egui::pos2(rect.left() + body_pad, head.bottom() + body_pad),
        egui::pos2(rect.right() - body_pad, foot.top() - body_pad),
    );
    if body.height() > 8.0 {
        let metrics = crate::terminal::CellMetrics::measure(ui);
        let (rows, cols) = metrics.cells(body);
        app.resize_terminal(&session.id, rows, cols);
        app.tile_surfaces.insert(
            session.id.clone(),
            (body, metrics.advance, metrics.line_height),
        );
        if let Some(grid) = app.snapshot.terminal(&session.id).cloned() {
            crate::terminal::render(ui, body, &grid);
        } else {
            mock_body(ui, session, body, maximized);
        }
    }

    if click.hovered() && !maximized {
        ui.painter().rect_stroke(
            rect,
            cr(10),
            Stroke::new(1.0_f32, Color32::from_rgb(0x78, 0x91, 0xa5)),
            egui::StrokeKind::Inside,
        );
    }
    click.on_hover_text("Click to maximize this agent");
}
