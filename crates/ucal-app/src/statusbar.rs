//! Schema v2 status bar (`footer.sbar`): shape-coded status counts,
//! shortcut hints and the session/engine readout. The right-hand session
//! inspector was removed - the session details modal carries that content.

use crate::app::AppState;
use crate::cards::status_color;
use crate::theme::*;
use crate::widgets::{status_dot, text};
use eframe::egui::{self, Align, Layout, Sense, Ui, Vec2};

/// Checklist UX-5/F10-6: the focused session's agent, branch and worktree
/// marker. The branch already carries the worktree branch name; the marker
/// says the tile is isolated without printing a full path.
pub fn focused_readout(focused: &crate::engine::Session) -> String {
    let marker = if focused.worktree.is_some() {
        " · worktree"
    } else {
        ""
    };
    format!("{} · ⎇ {}{}", focused.agent, focused.branch, marker)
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
    // Checklist UX-5/F10-6: the focused session is named in the status bar -
    // agent, branch and a worktree marker when the tile is isolated.
    if let Some(focused) = app.focused_session() {
        text(ui, focused_readout(focused), mono(11.0), DIM());
        ui.add_space(16.0);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_bar_names_the_focused_session() {
        // Checklist UX-5/F10-6: agent, branch and a worktree marker.
        let mut session = crate::engine::Session {
            id: "s1".into(),
            read_only: false,
            transcript_hit: false,
            exit_code: None,
            agent: "claude".into(),
            project: "p1".into(),
            title: "claude in proj".into(),
            desc: String::new(),
            status: crate::engine::SessionStatus::Running,
            branch: "feature-x".into(),
            elapsed: String::new(),
            progress: 0,
            started: String::new(),
            detail: String::new(),
            worktree: None,
            profile: None,
        };
        assert_eq!(
            focused_readout(&session),
            "claude · ⎇ feature-x",
            "no worktree, no marker"
        );
        session.worktree = Some("C:/wt/session-1".into());
        session.profile = Some("Default".into());
        assert_eq!(
            focused_readout(&session),
            "claude · ⎇ feature-x · worktree",
            "the marker names isolation, not the path"
        );
    }
}
