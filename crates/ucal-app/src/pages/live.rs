//! `renderLive` — the full-viewport multi-agent canvas.

use crate::actions::Action;
use crate::app::{AppState, LayoutMode};
use crate::cards::live_tile;
use crate::theme::*;
use crate::widgets::{button, select, text, BtnKind};
use eframe::egui::{self, Align, Layout, Rect, Sense, Stroke, Ui, Vec2};

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    let maximized = app.maximized_session.is_some();
    let fullscreen = app.live_fullscreen && maximized;
    // Surface rects are rebuilt while painting below. Last frame's entries
    // are kept until overwritten: drag-stop handling needs the full set of
    // tile rects while it runs, before the loop has repainted them all.
    let projects = app
        .projects()
        .iter()
        .map(|project| (project.id.clone(), project.name.clone()))
        .collect::<Vec<_>>();
    let layouts = LayoutMode::ALL
        .iter()
        .map(|mode| (mode.key().to_string(), format!("Layout · {}", mode.label())))
        .collect::<Vec<_>>();

    if !fullscreen {
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if button(ui, "+ Launch agent", BtnKind::Primary).clicked() {
                    actions.push(Action::LaunchAgent);
                }
                let back = if maximized {
                    "▦ Back to grid"
                } else {
                    "← Workspace overview"
                };
                if button(ui, back, BtnKind::Ghost).clicked() {
                    actions.push(if maximized {
                        Action::RestoreGrid
                    } else {
                        Action::BackOverview
                    });
                }
                if let Some(value) =
                    select(ui, "live-layout", app.layout_mode.key(), &layouts, 170.0)
                {
                    if let Some(mode) = LayoutMode::ALL.into_iter().find(|mode| mode.key() == value)
                    {
                        actions.push(Action::SetLayout(mode));
                    }
                }
                if let Some(value) = select(ui, "live-project", &app.live_project, &projects, 170.0)
                {
                    actions.push(Action::SetLiveProject(value));
                }
            });
        });
        ui.add_space(9.0);
    }

    let available = ui.available_rect_before_wrap();
    let canvas = Rect::from_min_size(
        available.min,
        Vec2::new(available.width(), available.height()),
    );
    ui.allocate_rect(canvas, Sense::hover());
    ui.painter().rect(
        canvas,
        cr(12),
        LIVE_CANVAS(),
        Stroke::new(1.0_f32, LINE()),
        egui::StrokeKind::Inside,
    );

    let controls = Rect::from_min_size(
        egui::pos2(canvas.left() + 1.0, canvas.top() + 1.0),
        Vec2::new(canvas.width() - 2.0, 36.0),
    );
    if !fullscreen {
        ui.painter().rect_filled(controls, 0, LIVE_CONTROLS());
        ui.painter().hline(
            controls.x_range(),
            controls.bottom(),
            Stroke::new(1.0_f32, LINE()),
        );
        let project_name = app.project_name(&app.live_project);
        let total = app.project_session_count(&app.live_project);
        let inner = controls.shrink2(Vec2::new(10.0, 8.0));
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.set_clip_rect(inner);
                ui.spacing_mut().item_spacing.x = 7.0;
                text(ui, "WORKSPACE", mono(9.0), DIM());
                text(
                    ui,
                    if project_name.is_empty() {
                        "No project".to_string()
                    } else {
                        project_name.clone()
                    },
                    semi(10.0),
                    TEXT(),
                );
                text(
                    ui,
                    format!("{total} session{}", if total == 1 { "" } else { "s" }),
                    mono(9.0),
                    DIM(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    text(
                        ui,
                        if maximized {
                            "FOCUSED AGENT".to_string()
                        } else {
                            app.layout_mode.key().to_uppercase()
                        },
                        mono(9.0),
                        DIM(),
                    );
                    if total > 0 && !app.live_fullscreen {
                        ui.add_space(7.0);
                        if button(ui, "⤢ Fullscreen", BtnKind::Mini).clicked() {
                            actions.push(Action::ToggleLiveFullscreen);
                        }
                    }
                });
            },
        );
    } else {
        // Fullscreen renders the tile edge to edge; the exit affordance lives
        // in the tile header (see cards.rs), so nothing floats above the
        // terminal here.
    }

    let sessions = app.live_sessions().into_iter().cloned().collect::<Vec<_>>();
    let padding = if maximized { 0.0 } else { 10.0 };
    // Fullscreen has no controls strip: the tile owns the canvas outright.
    let grid_top = if fullscreen {
        canvas.top() + 1.0
    } else {
        controls.bottom()
    };
    let grid = Rect::from_min_max(
        egui::pos2(canvas.left() + 1.0 + padding, grid_top + padding),
        egui::pos2(
            canvas.right() - 1.0 - padding,
            canvas.bottom() - 1.0 - padding,
        ),
    );
    if sessions.is_empty() {
        let galley = ui.painter().layout(
            "No agents are active in this project. Launch an agent to populate the live workspace."
                .to_owned(),
            sans(12.0),
            MUTED(),
            (grid.width() - 40.0).max(120.0),
        );
        ui.painter()
            .galley(grid.center() - galley.size() / 2.0, galley, MUTED());
        return;
    }

    let gap = 8.0;
    // Schema v2 `lw`: one large pane on the left, two stacked on the right.
    let wide = !maximized && app.layout_mode == LayoutMode::Wide;
    let layout = app.layout_mode;
    let pane_rect = move |index: usize| -> Rect {
        if wide {
            let left_w = ((grid.width() - gap) * 1.35 / 2.35).floor();
            if index == 0 {
                return Rect::from_min_size(grid.min, Vec2::new(left_w, grid.height()));
            }
            let right_x = grid.left() + left_w + gap;
            let right_w = grid.right() - right_x;
            let row = index - 1;
            let h = ((grid.height() - gap) / 2.0).floor();
            return Rect::from_min_size(
                egui::pos2(right_x, grid.top() + row as f32 * (h + gap)),
                Vec2::new(right_w, h),
            );
        }
        let (columns, rows) = (layout.columns(), layout.rows());
        let tile_width = ((grid.width() - gap * (columns as f32 - 1.0)) / columns as f32).floor();
        let tile_height = ((grid.height() - gap * (rows as f32 - 1.0)) / rows as f32).floor();
        let column = index % columns;
        let row = index / columns;
        Rect::from_min_size(
            egui::pos2(
                grid.left() + column as f32 * (tile_width + gap),
                grid.top() + row as f32 * (tile_height + gap),
            ),
            Vec2::new(tile_width, tile_height),
        )
    };
    let visible = if maximized {
        1
    } else if wide {
        3
    } else {
        app.layout_mode.columns() * app.layout_mode.rows()
    };
    for (index, session) in sessions.iter().take(visible).enumerate() {
        let rect = pane_rect(index);
        // While a tile is being carried, mark the tile under the pointer as
        // the drop target: releasing there swaps the two panes.
        if let (Some(source), Some(pointer)) =
            (app.dragging_session.as_ref(), ui.ctx().pointer_latest_pos())
        {
            if source != &session.id && rect.contains(pointer) {
                ui.painter().rect(
                    rect,
                    cr(10),
                    egui::Color32::TRANSPARENT,
                    Stroke::new(2.0_f32, LIVE_SELECTED()),
                    egui::StrokeKind::Inside,
                );
            }
        }
        live_tile(ui, app, session, maximized, rect, actions);
    }
}
