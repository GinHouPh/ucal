//! `renderProjects`.

use crate::actions::Action;
use crate::app::AppState;
use crate::collections::project_card;
use crate::theme::*;
use crate::widgets::{button, pad, panel, panel_head, text, wrapped, BtnKind};
use eframe::egui::{self, Align, Layout, Ui};

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    super::page_actions(ui, |ui| {
        if button(ui, "+ Add project", BtnKind::Primary).clicked() {
            actions.push(Action::OpenModal(crate::app::Modal::AddProject {
                name: String::new(),
                path: String::new(),
                branch: "main".into(),
            }));
        }
    });

    let projects = app.projects().to_vec();
    let counts = projects
        .iter()
        .map(|project| app.project_session_count(&project.id))
        .collect::<Vec<_>>();
    panel(ui, |ui| {
        panel_head(
            ui,
            "Your projects",
            &format!("/ {} WORKSPACES", projects.len()),
            |_ui| {},
        );
        pad(ui, 10, 10, |ui| {
            if projects.is_empty() {
                if crate::widgets::empty_action(
                    ui,
                    "No workspaces yet. Add a project directory to launch agents in it.",
                    "+ Add project",
                ) {
                    actions.push(Action::OpenModal(crate::app::Modal::AddProject {
                        name: String::new(),
                        path: String::new(),
                        branch: String::new(),
                    }));
                }
                return;
            }
            super::card_rows(ui, projects.len(), 158.0, |ui, index, rect| {
                project_card(ui, &projects[index], counts[index], actions, rect);
            });
        });
    });
    super::panel_gap(ui);

    let selected_name = app.project_name(&app.selected_project);
    panel(ui, |ui| {
        panel_head(ui, "Workspace behavior", "/ PROJECT DEFAULTS", |_ui| {});
        static_row(
            ui,
            "Default project for quick launch",
            "New sessions start in the currently selected project.",
            &selected_name,
        );
        static_row(
            ui,
            "Concurrent folder warning",
            "Warn when multiple sessions share the same working directory.",
            "Enabled",
        );
    });
}

/// `.settingrow` with a read-only green value instead of a toggle.
fn static_row(ui: &mut Ui, title: &str, description: &str, value: &str) {
    let width = ui.available_width();
    let response = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(80.0));
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((width - 32.0 - 120.0).max(80.0));
                    ui.spacing_mut().item_spacing = eframe::egui::Vec2::ZERO;
                    text(ui, title, bold(11.0), TEXT());
                    ui.add_space(4.0);
                    wrapped(ui, description, sans(9.0), MUTED());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    text(ui, value.to_string(), sans(10.0), GREEN());
                });
            });
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom() - 0.5,
        eframe::egui::Stroke::new(1.0_f32, SETTING_LINE()),
    );
}
