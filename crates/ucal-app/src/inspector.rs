//! Schema v2 surfaces the v1 port did not have: the persistent right-hand
//! session inspector (`aside.ins`) and the 24px status bar (`footer.sbar`).

use crate::actions::Action;
use crate::app::AppState;
use crate::cards::{status_badge, status_color};
use crate::theme::*;
use crate::widgets::{button, status_dot, text, BtnKind};
use eframe::egui::{self, Align, Layout, Sense, Stroke, Ui, Vec2};

/// The inspector shows the focused session; the focused tile when one is set,
/// the selected session otherwise.
fn inspector_session(app: &AppState) -> Option<&crate::engine::Session> {
    if let Some(id) = app.focused_tile.as_deref() {
        if let Some(session) = app.session(id) {
            return Some(session);
        }
    }
    app.session(&app.selected_session)
}

pub fn inspector(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(12.0);
            let Some(session) = inspector_session(app) else {
                text(
                    ui,
                    "Select a session to see its details here.",
                    sans(11.5),
                    MUTED(),
                );
                return;
            };
            let session = session.clone();
            let agent = app.agent(&session.agent).cloned();
            let agent_name = agent
                .as_ref()
                .map(|agent| agent.name.clone())
                .unwrap_or_else(|| session.agent.clone());

            // Head: glyph, name, project.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.add_space(14.0);
                if let Some(agent) = &agent {
                    crate::widgets::agent_chip(ui, &agent.icon, agent.style.chip(), 22.0);
                }
                ui.vertical(|ui| {
                    text(ui, agent_name.clone(), semi(12.0), TEXT());
                    text(ui, app.project_name(&session.project), sans(11.0), MUTED());
                });
            });
            ui.add_space(14.0);

            section(ui, "Session");
            status_pill_row(ui, session.status);
            kv_row(ui, "Branch", &session.branch);
            kv_row(
                ui,
                "Worktree",
                session.worktree.as_deref().unwrap_or("in place"),
            );
            if session.read_only {
                kv_row(ui, "Mode", "read-only");
            }
            kv_row(ui, "Uptime", &session.elapsed);
            kv_row(
                ui,
                "Exit code",
                &session
                    .exit_code
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "not recorded".to_owned()),
            );

            section(ui, "Files changed");
            text(
                ui,
                "Not shown: file changes are transcript facts, and UCAL never \
                 reads terminal content.",
                sans(10.5),
                MUTED(),
            );

            section(ui, "Timeline");
            // The activity log is UCAL's own record - launch, waiting, exit -
            // so it is honest timeline material. Matched loosely by agent and
            // project because activities are not keyed by session.
            let events = app
                .activities()
                .iter()
                .filter(|activity| {
                    activity.agent == session.agent && activity.project == session.project
                })
                .rev()
                .take(6)
                .cloned()
                .collect::<Vec<_>>();
            if events.is_empty() {
                text(ui, "Nothing recorded yet.", sans(11.5), MUTED());
            }
            for activity in events {
                // Timeline row: the 1px rail with 5px dots (schema `.tl`),
                // drawn at a stable x, then the entry's two lines.
                let (row, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
                ui.painter().vline(
                    row.left() + 16.5,
                    row.y_range(),
                    Stroke::new(1.0_f32, LINE()),
                );
                ui.painter().circle_filled(
                    egui::pos2(row.left() + 17.0, row.center().y),
                    2.5,
                    LINE2(),
                );
                let title = ui
                    .painter()
                    .layout_no_wrap(activity.text.clone(), sans(11.0), MUTED());
                ui.painter().galley(
                    egui::pos2(row.left() + 30.0, row.top() + 3.0),
                    title,
                    MUTED(),
                );
                let time = ui
                    .painter()
                    .layout_no_wrap(activity.time.clone(), mono(10.0), DIM());
                ui.painter()
                    .galley(egui::pos2(row.left() + 30.0, row.top() + 16.0), time, DIM());
            }

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                if button(ui, "Export", BtnKind::Ghost).clicked() {
                    actions.push(Action::ExportTranscript(session.id.clone()));
                }
                ui.add_space(6.0);
                if button(ui, "Details", BtnKind::Ghost).clicked() {
                    actions.push(Action::SessionDetails(session.id.clone()));
                }
            });
        });
}

fn section(ui: &mut Ui, label: &str) {
    // Schema `.ins .h3`: 18px above the section label.
    ui.add_space(18.0);
    text(ui, label.to_owned(), sans(11.0), MUTED());
    ui.add_space(6.0);
}

/// The `.stat` pill needs a row context; reuse the widget's allocation.
fn status_pill_row(ui: &mut Ui, status: crate::engine::SessionStatus) {
    ui.horizontal(|ui| {
        status_badge(ui, status);
    });
    ui.add_space(4.0);
}

/// `.kv` row: mute label left, value right.
fn kv_row(ui: &mut Ui, label: &str, value: &str) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 16.0), Sense::hover());
    let label_galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), sans(11.5), DIM());
    let label_width = label_galley.size().x;
    ui.painter().galley(
        egui::pos2(
            rect.left() + 14.0,
            rect.center().y - label_galley.size().y / 2.0,
        ),
        label_galley,
        DIM(),
    );
    let value_galley = ui
        .painter()
        .layout_no_wrap(value.to_owned(), sans(11.5), TEXT());
    let max = rect.width() - label_width - 34.0;
    let value_width = value_galley.size().x.min(max.max(20.0));
    ui.painter().galley(
        egui::pos2(
            rect.right() - value_width - 14.0,
            rect.center().y - value_galley.size().y / 2.0,
        ),
        value_galley.clone(),
        TEXT(),
    );
    ui.add_space(2.0);
}

/// `.sbar`: shape-coded status counts, shortcut hints, session count.
pub fn status_bar(app: &mut AppState, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.x = 16.0;
    let statuses = [
        crate::engine::SessionStatus::Running,
        crate::engine::SessionStatus::Waiting,
        crate::engine::SessionStatus::Idle,
        crate::engine::SessionStatus::Error,
    ];
    ui.add_space(12.0);
    for status in statuses {
        let count = app
            .sessions()
            .iter()
            .filter(|session| session.status == status)
            .count();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            status_dot(
                ui.painter(),
                egui::pos2(ui.cursor().left() + 4.0, ui.cursor().center().y),
                4.0,
                status,
            );
            let _ = ui.allocate_exact_size(Vec2::new(8.0, 14.0), Sense::hover());
            text(
                ui,
                format!("{count} {}", status.label()),
                mono(11.0),
                status_color(status),
            );
        });
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_space(12.0);
        text(
            ui,
            format!(
                "{} sessions · UCAL {}",
                app.sessions().len(),
                if app.is_live() { "LIVE" } else { "PREVIEW" }
            ),
            mono(11.0),
            DIM(),
        );
    });
}
