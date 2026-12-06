//! Schema v2 status bar (`footer.sbar`): shape-coded status counts,
//! shortcut hints and the session/engine readout. The right-hand session
//! inspector was removed - the session details modal carries that content.

use crate::app::AppState;
use crate::cards::status_color;
use crate::theme::*;
use crate::widgets::{status_dot, text};
use eframe::egui::{self, Align, Layout, Sense, Ui, Vec2};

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
