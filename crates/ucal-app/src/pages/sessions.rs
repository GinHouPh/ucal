//! `renderSessions`.

use crate::actions::Action;
use crate::app::AppState;
use crate::cards::status_badge;
use crate::collections::{cell, table_header, table_row};
use crate::theme::*;
use crate::widgets::{agent_chip, button, empty, input, panel, panel_head, select, text, BtnKind};
use eframe::egui::{Ui, Vec2};

const FRACTIONS: [f32; 6] = [0.30, 0.14, 0.14, 0.18, 0.10, 0.14];

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    super::page_actions(ui, |ui| {
        if button(ui, "+ New session", BtnKind::Primary).clicked() {
            actions.push(Action::LaunchAgent);
        }
    });
    super::stats_row(app, ui);

    panel(ui, |ui| {
        let count = app.filtered_sessions().len();
        panel_head(
            ui,
            "Session registry",
            &format!("/ {count} RESULTS"),
            |_ui| {},
        );
        toolbar(app, ui, actions);
        table_header(
            ui,
            &[
                "Agent / session",
                "Project",
                "Status",
                "Branch",
                "Duration",
                "Actions",
            ],
            &FRACTIONS,
        );
        let rows = app
            .filtered_sessions()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        if rows.is_empty() {
            empty(ui, "No sessions found. Launch an agent to get started.");
            return;
        }
        for session in rows {
            let agent = app.agent(&session.agent).cloned();
            let project = app.project_name(&session.project);
            let active = session.status.is_active();
            table_row(ui, 58.0, &FRACTIONS, |ui, cells| {
                cell(ui, cells[0], |ui| {
                    ui.spacing_mut().item_spacing.x = 9.0;
                    if let Some(agent) = &agent {
                        agent_chip(ui, &agent.icon, agent.style.chip(), 24.0);
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        text(
                            ui,
                            agent
                                .as_ref()
                                .map(|agent| agent.name.clone())
                                .unwrap_or_default(),
                            semi(10.0),
                            TEXT(),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            text(ui, session.title.clone(), mono(9.0), DIM());
                            if session.transcript_hit {
                                text(ui, "transcript", mono(9.0), GREEN());
                            }
                        });
                    });
                });
                cell(ui, cells[1], |ui| text(ui, project, sans(10.0), MUTED()));
                cell(ui, cells[2], |ui| {
                    status_badge(ui, session.status);
                });
                cell(ui, cells[3], |ui| {
                    let label = if session.worktree.is_some() {
                        format!("⌂ {}", session.branch)
                    } else {
                        session.branch.clone()
                    };
                    text(ui, label, sans(10.0), BRANCH());
                });
                cell(ui, cells[4], |ui| {
                    text(ui, session.elapsed.clone(), sans(10.0), MUTED())
                });
                cell(ui, cells[5], |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if button(ui, "Focus", BtnKind::Mini).clicked() {
                        actions.push(Action::FocusSession(session.id.clone()));
                    }
                    if button(ui, if active { "Stop" } else { "Restart" }, BtnKind::Mini).clicked()
                    {
                        actions.push(Action::StopOrRestart(session.id.clone()));
                    }
                    if button(ui, "•••", BtnKind::Mini).clicked() {
                        actions.push(Action::SessionDetails(session.id.clone()));
                    }
                });
            });
        }
    });
}

fn toolbar(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    crate::widgets::pad(ui, 11, 9, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            input(
                ui,
                "session-search",
                &mut app.query,
                "Search sessions, agents, projects…",
                190.0,
            );
            let states = [
                ("all", "All states"),
                ("running", "Running"),
                ("idle", "Idle"),
                ("waiting", "Needs input"),
                ("done", "Completed"),
                ("error", "Error"),
                ("exited", "Exited"),
            ]
            .iter()
            .map(|(value, label)| (value.to_string(), label.to_string()))
            .collect::<Vec<_>>();
            if let Some(value) = select(ui, "session-state", &app.status_filter, &states, 110.0) {
                actions.push(Action::SetStatusFilter(value));
            }
            let mut projects = vec![("all".to_string(), "All projects".to_string())];
            projects.extend(
                app.projects()
                    .iter()
                    .map(|project| (project.id.clone(), project.name.clone())),
            );
            if let Some(value) =
                select(ui, "session-project", &app.project_filter, &projects, 130.0)
            {
                actions.push(Action::SetProjectFilter(value));
            }
            if button(ui, "Clear filters", BtnKind::Ghost).clicked() {
                actions.push(Action::ClearFilters);
            }
            // Only offered when there is something to clean up.
            let cleanable = app
                .sessions()
                .iter()
                .filter(|session| !session.status.is_active() && session.worktree.is_some())
                .count();
            if cleanable > 0
                && button(
                    ui,
                    &format!("Clean up worktrees ({cleanable})"),
                    BtnKind::Ghost,
                )
                .clicked()
            {
                actions.push(Action::CleanupWorktrees);
            }
        });
    });
    crate::widgets::hline(ui, LINE());
}
