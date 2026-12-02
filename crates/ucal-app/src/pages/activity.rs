//! `renderActivity`.

use crate::actions::Action;
use crate::app::AppState;
use crate::cards::activity_row;
use crate::theme::*;
use crate::widgets::{button, empty, input, panel, panel_head, select, text, BtnKind};
use eframe::egui::Ui;

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    super::page_actions(ui, |ui| {
        if button(ui, "Clear history", BtnKind::Ghost).clicked() {
            actions.push(Action::ClearActivity);
        }
        if button(ui, "Export activity", BtnKind::Ghost).clicked() {
            actions.push(Action::ExportActivity);
        }
    });

    panel(ui, |ui| {
        panel_head(ui, "Event timeline", "/ LOCAL HISTORY", |_ui| {});
        crate::widgets::pad(ui, 14, 12, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                input(
                    ui,
                    "activity-search",
                    &mut app.activity_search,
                    "Search activity…",
                    190.0,
                );
                let types = [
                    ("all", "All event types"),
                    ("complete", "Completed"),
                    ("waiting", "Needs input"),
                    ("launch", "Session started"),
                    ("restore", "Restored"),
                ]
                .iter()
                .map(|(value, label)| (value.to_string(), label.to_string()))
                .collect::<Vec<_>>();
                if let Some(value) = select(ui, "activity-type", &app.activity_type, &types, 130.0)
                {
                    actions.push(Action::SetActivityType(value));
                }
                let mut projects = vec![("all".to_string(), "All projects".to_string())];
                projects.extend(
                    app.projects()
                        .iter()
                        .map(|project| (project.name.clone(), project.name.clone())),
                );
                if let Some(value) = select(
                    ui,
                    "activity-project",
                    &app.activity_project,
                    &projects,
                    130.0,
                ) {
                    actions.push(Action::SetActivityProject(value));
                }
                if button(ui, "Clear filters", BtnKind::Ghost).clicked() {
                    actions.push(Action::ClearActivityFilters);
                }
            });
        });
        crate::widgets::hline(ui, LINE());
        let rows = app
            .filtered_activities()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        if rows.is_empty() {
            empty(ui, "No activity matches these filters.");
        }
        for (index, activity) in rows.iter().enumerate() {
            activity_row(ui, activity, index + 1 < rows.len());
        }
        ui.add_space(9.0);
    });
    ui.add_space(13.0);
    crate::widgets::pad(ui, 0, 0, |ui| {
        text(
            ui,
            if app.is_live() {
                "Event summaries are stored locally in the session database. Terminal content is never captured."
            } else {
                "Activity shown here is prototype data. A production build should persist event records locally and avoid capturing terminal content by default."
            },
            sans(9.0),
            DIM(),
        );
    });
}
