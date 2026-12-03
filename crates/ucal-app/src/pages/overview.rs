//! `renderOverview`.

use crate::actions::Action;
use crate::app::{AppState, Page};
use crate::cards::{activity_row, session_card, status_badge};
use crate::theme::*;
use crate::widgets::{
    agent_chip, button, empty, pad, panel, panel_head, select, summary_code_line, summary_line,
    text, text_area, wrapped, BtnKind,
};
use eframe::egui::{
    self, Align, CursorIcon, Frame, Layout, Margin, Response, Sense, Stroke, Ui, Vec2,
};

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    super::page_actions(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if button(ui, "+ Launch agent", BtnKind::Primary).clicked() {
            actions.push(Action::LaunchAgent);
        }
        if button(ui, "Manage agents", BtnKind::Ghost).clicked() {
            actions.push(Action::Go(Page::Agents));
        }
    });
    super::stats_row(app, ui);

    let widths = super::columns(ui);
    if widths.stacked {
        left_column(app, ui, actions);
        super::panel_gap(ui);
        right_column(app, ui, actions);
        return;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = widths.gap;
        ui.vertical(|ui| {
            ui.set_width(widths.left);
            left_column(app, ui, actions);
        });
        ui.vertical(|ui| {
            ui.set_width(widths.right);
            right_column(app, ui, actions);
        });
    });
}

fn left_column(app: &AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    let project_name = app.project_name(&app.selected_project);
    let project_path = app
        .project(&app.selected_project)
        .map(|project| project.path.clone())
        .unwrap_or_default();
    let sessions = app
        .overview_sessions()
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();

    panel(ui, |ui| {
        panel_head(
            ui,
            "Live sessions",
            &format!("/ {}", project_name.to_uppercase()),
            |ui| {
                if button(ui, "View all ↗", BtnKind::Small).clicked() {
                    actions.push(Action::Go(Page::Sessions));
                }
            },
        );
        repo_head(app, ui, &project_name, &project_path, actions);
        pad(ui, 12, 12, |ui| {
            if sessions.is_empty() {
                let launch = crate::widgets::empty_action(
                    ui,
                    "No sessions in this project yet. Launch an agent to start one.",
                    "+ Launch agent",
                );
                if launch {
                    actions.push(Action::LaunchAgent);
                }
                return;
            }
            let gap = 10.0;
            let cell = ((ui.available_width() - gap) / 2.0).floor();
            for chunk in sessions.chunks(2) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for session in chunk.iter() {
                        ui.vertical(|ui| {
                            ui.set_width(cell);
                            session_card(ui, app, session, actions, cell);
                        });
                    }
                });
                ui.add_space(gap);
            }
        });
    });
    super::panel_gap(ui);

    panel(ui, |ui| {
        panel_head(ui, "Session focus", "/ SELECTED SESSION", |ui| {
            if button(ui, "Open session manager ↗", BtnKind::Small).clicked() {
                actions.push(Action::Go(Page::Sessions));
            }
        });
        focus_summary(app, ui, actions);
    });
}

fn right_column(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    quick_launch(app, ui, actions);
    super::panel_gap(ui);
    broadcast(app, ui, actions);
    super::panel_gap(ui);
    let recent = app.activities().iter().take(4).cloned().collect::<Vec<_>>();
    panel(ui, |ui| {
        panel_head(ui, "Recent activity", "", |ui| {
            if button(ui, "View all", BtnKind::Small).clicked() {
                actions.push(Action::Go(Page::Activity));
            }
        });
        if recent.is_empty() {
            empty(ui, "No activity yet.");
        }
        for (index, activity) in recent.iter().enumerate() {
            activity_row(ui, activity, index + 1 < recent.len());
        }
        ui.add_space(9.0);
    });
    super::panel_gap(ui);
    usage_panel(app, ui);
}

/// `.usagecard`: token totals the agents themselves exposed, over the last
/// seven days. UCAL reads the agents' own files and never terminal content.
fn usage_panel(app: &AppState, ui: &mut Ui) {
    let rows = app.usage_last_days(7);
    panel(ui, |ui| {
        panel_head(ui, "Usage", "/ LAST 7 DAYS", |_ui| {});
        if rows.is_empty() {
            empty(ui, "No usage files found from Claude Code yet.");
        }
        for (index, row) in rows.iter().enumerate() {
            let (name, icon, style) = app
                .agent(&row.agent)
                .map(|agent| (agent.name.clone(), agent.icon.clone(), agent.style.chip()))
                .unwrap_or_else(|| (row.agent.clone(), "\u{25c8}".into(), AGENT_PROFILE()));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                agent_chip(ui, &icon, style, 22.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    text(ui, name, semi(10.0), TEXT());
                    ui.add_space(2.0);
                    text(
                        ui,
                        format!(
                            "{} in \u{b7} {} out \u{b7} {} cache reads",
                            thousands(row.input_tokens),
                            thousands(row.output_tokens),
                            thousands(row.cache_read_tokens)
                        ),
                        mono(9.0),
                        MUTED(),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    text(
                        ui,
                        match row.cost {
                            Some(cost) => format!("${cost:.2}"),
                            None => "no cost exposed".into(),
                        },
                        mono(9.0),
                        if row.cost.is_some() { TEXT() } else { DIM() },
                    );
                });
            });
            if index + 1 < rows.len() {
                ui.add_space(6.0);
            }
        }
        ui.add_space(6.0);
        text(
            ui,
            "Read from the files the agents themselves write. UCAL never reads terminal content.",
            sans(9.0),
            DIM(),
        );
        ui.add_space(4.0);
    });
}

fn thousands(value: u64) -> String {
    let text = value.to_string();
    let mut grouped = String::new();
    for (index, ch) in text.chars().enumerate() {
        if index > 0 && (text.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    grouped
}

/// `.repohead` strip above the session cards.
fn repo_head(
    app: &AppState,
    ui: &mut Ui,
    project_name: &str,
    project_path: &str,
    actions: &mut Vec<Action>,
) {
    let response = Frame::new()
        .fill(REPOHEAD())
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                text(ui, "▱", sans(10.0), MUTED());
                text(ui, project_name.to_string(), sans(10.0), TEXT());
                text(ui, format!("· {project_path}"), mono(9.0), DIM());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    let id = app.selected_project.clone();
                    if link_button(ui, "Open Live Session ↗").clicked() {
                        actions.push(Action::GoLive(id));
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.0, GREEN());
                        text(ui, "WORKSPACE READY", mono(9.0), GREEN());
                    });
                });
            });
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom() - 0.5,
        Stroke::new(1.0_f32, LINE()),
    );
}

fn link_button(ui: &mut Ui, label: &str) -> Response {
    let color = eframe::egui::Color32::from_rgb(0xbc, 0xeb, 0xd0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), sans(9.0), color);
    let size = galley.size() + Vec2::new(18.0, 12.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    ui.painter().rect(
        rect,
        cr(7),
        eframe::egui::Color32::from_rgb(0x1b, 0x30, 0x27),
        Stroke::new(1.0_f32, eframe::egui::Color32::from_rgb(0x39, 0x5b, 0x49)),
        egui::StrokeKind::Inside,
    );
    let position = rect.center() - galley.size() / 2.0;
    ui.painter().galley(position, galley, color);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// `.summary` body of the Session focus panel.
fn focus_summary(app: &AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    let Some(session) = app.focused_session().cloned() else {
        empty(ui, "Select a session to inspect its activity.");
        return;
    };
    let agent = app.agent(&session.agent).cloned();
    let project = app.project(&session.project).cloned();
    pad(ui, 15, 14, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            if let Some(agent) = &agent {
                agent_chip(ui, &agent.icon, agent.style.chip(), 24.0);
                text(ui, agent.name.clone(), bold(11.0), TEXT());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_badge(ui, session.status);
            });
        });
        ui.add_space(10.0);
        wrapped(ui, session.title.clone(), semi(12.0), TEXT());
        ui.add_space(12.0);
        text(
            ui,
            format!(
                "LATEST ACTIVITY SUMMARY · {}",
                project.as_ref().map(|p| p.name.as_str()).unwrap_or("")
            ),
            mono(9.0),
            DIM(),
        );
        ui.add_space(8.0);
        summary_line(ui, "✓", GREEN(), &session.detail);
        ui.add_space(8.0);
        summary_code_line(
            ui,
            "↳",
            "Working directory:",
            project.as_ref().map(|p| p.path.as_str()).unwrap_or(""),
            CODE(),
        );
        summary_code_line(ui, "↳", "Git branch:", &session.branch, CODE());
        ui.add_space(13.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            let label = if session.status.is_active() {
                "Stop session"
            } else {
                "Restart session"
            };
            if button(ui, label, BtnKind::Mini).clicked() {
                actions.push(Action::StopOrRestart(session.id.clone()));
            }
            if button(ui, "Session details", BtnKind::Mini).clicked() {
                actions.push(Action::SessionDetails(session.id.clone()));
            }
        });
    });
}

fn quick_launch(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    let projects = app
        .projects()
        .iter()
        .map(|project| (project.id.clone(), project.name.clone()))
        .collect::<Vec<_>>();
    let agents = app
        .launchable_agents()
        .iter()
        .map(|agent| (agent.id.clone(), agent.name.clone()))
        .collect::<Vec<_>>();
    panel(ui, |ui| {
        panel_head(ui, "Quick launch", "/ NEW SESSION", |_ui| {});
        pad(ui, 13, 13, |ui| {
            let cell = ((ui.available_width() - 7.0) / 2.0).floor();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if let Some(value) =
                    select(ui, "quick-project", &app.quick_project, &projects, cell)
                {
                    app.quick_project = value;
                }
                ui.add_space(7.0);
                if let Some(value) = select(ui, "quick-agent", &app.quick_agent, &agents, cell) {
                    app.quick_agent = value;
                }
            });
            ui.add_space(8.0);
            if full_width_button(ui, "Launch in project ↗").clicked() {
                actions.push(Action::QuickLaunch);
            }
            ui.add_space(8.0);
            wrapped(
                ui,
                if app.is_live() {
                    "Starts the selected CLI in its own PTY-backed session inside the chosen project directory."
                } else {
                    "Starts the selected CLI in its own session and chosen project directory. In this prototype, launch is simulated."
                },
                sans(9.0),
                DIM(),
            );
        });
    });
}

fn full_width_button(ui: &mut Ui, label: &str) -> Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 35.0), Sense::click());
    let fill = if response.hovered() {
        PRIMARY_HOVER()
    } else {
        PRIMARY_BG()
    };
    ui.painter().rect_filled(rect, cr(8), fill);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), bold(13.0), PRIMARY_TEXT());
    let position = rect.center() - galley.size() / 2.0;
    ui.painter().galley(position, galley, PRIMARY_TEXT());
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn broadcast(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    panel(ui, |ui| {
        panel_head(ui, "Broadcast prompt", "/ MULTI-AGENT", |_ui| {});
        pad(ui, 13, 13, |ui| {
            text_area(
                ui,
                "broadcast-text",
                &mut app.broadcast_text,
                "Give multiple agents the same task…",
                3,
            );
            ui.add_space(8.0);
            // Real recipients: the running sessions of this workspace. An empty
            // selection means "every running session", which is what the count shows.
            let running = app
                .sessions()
                .iter()
                .filter(|session| session.status.is_active())
                .cloned()
                .collect::<Vec<_>>();
            if !running.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    for session in running.iter().take(4) {
                        let selected = app.broadcast_targets.is_empty()
                            || app.broadcast_targets.contains(&session.id);
                        let label = format!(
                            "{} {}",
                            if selected { "◉" } else { "○" },
                            app.agent_name(&session.agent)
                        );
                        if button(ui, label.as_str(), BtnKind::Mini).clicked() {
                            actions.push(Action::ToggleBroadcastTarget(session.id.clone()));
                        }
                    }
                });
                ui.add_space(6.0);
            }
            let targeted = if app.broadcast_targets.is_empty() {
                running.len()
            } else {
                running
                    .iter()
                    .filter(|session| app.broadcast_targets.contains(&session.id))
                    .count()
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                text(ui, "Targets:", sans(9.0), MUTED());
                text(
                    ui,
                    format!(
                        "{targeted} selected session{}",
                        if targeted == 1 { "" } else { "s" }
                    ),
                    bold(9.0),
                    if targeted == 0 { MUTED() } else { GREEN() },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, "Send to selected ↗", BtnKind::Ghost).clicked() {
                        actions.push(Action::Broadcast);
                    }
                });
            });
        });
    });
}
