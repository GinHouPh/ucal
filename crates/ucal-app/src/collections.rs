//! Cards for agents, projects and profiles, plus table and setting row helpers.

use crate::actions::Action;
use crate::app::AppState;
use crate::engine::{Agent, Profile, Project};
use crate::theme::*;
use crate::widgets::{
    agent_chip, button, button_fill, folder_chip, text, toggle, wrapped, BtnKind,
};
use eframe::egui::{
    self, Align, Color32, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder, Vec2,
};

/// `.agentcard` / `.projectcard` / `.profilecard` surface painted into an exact rect.
pub fn card_shell(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui)) {
    ui.painter().rect(
        rect,
        cr(10),
        SESSION_BG(),
        Stroke::new(1.0_f32, SESSION_LINE()),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(10.0);
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            ui.set_clip_rect(inner);
            ui.set_width(inner.width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            add(ui);
        },
    );
}

pub fn agent_card(ui: &mut Ui, agent: &Agent, actions: &mut Vec<Action>, rect: Rect) {
    card_shell(ui, rect, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 9.0;
            agent_chip(ui, &agent.icon, agent.style.chip(), 24.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                text(ui, agent.name.clone(), bold(12.0), TEXT());
                text(ui, agent.vendor.clone(), sans(9.0), DIM());
            });
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                if agent.installed {
                    crate::widgets::badge(ui, "Detected", GREEN(), GREEN_BG());
                } else {
                    crate::widgets::badge(ui, "Not detected", AMBER(), AMBER_BG());
                }
            });
        });
        ui.add_space(10.0);
        wrapped(ui, agent.description.clone(), sans(10.0), MUTED());
        ui.add_space(9.0);
        hline_local(ui, SESSION_LINE());
        ui.add_space(8.0);
        text(ui, format!("COMMAND   {}", agent.command), mono(9.0), DIM());
        text(ui, format!("VERSION   {}", agent.version), mono(9.0), DIM());
        // Checklist F7-2/UX-9: a missing agent says what to do about it -
        // the registry command is the vendor's install entry point.
        if !agent.installed {
            ui.add_space(6.0);
            wrapped(
                ui,
                format!(
                    "Not found on PATH. Install it with your vendor's command (typically `{} …`), then reload the registry from the palette.",
                    agent.command
                ),
                sans(9.0),
                AMBER(),
            );
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let color = if agent.enabled { GREEN() } else { DIM() };
            let (marker, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
            ui.painter().circle_filled(marker.center(), 3.0, color);
            text(
                ui,
                if agent.enabled {
                    "Enabled for launch"
                } else {
                    "Disabled"
                },
                sans(9.0),
                GREEN(),
            );
        });
        ui.add_space(9.0);
        let gap = 6.0;
        let third = ((ui.available_width() - gap * 2.0) / 3.0).floor().max(40.0);
        let id = agent.id.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if button_fill(ui, "Configure", BtnKind::Mini, third).clicked() {
                actions.push(Action::AgentEdit(id.clone()));
            }
            if button_fill(
                ui,
                if agent.enabled { "Disable" } else { "Enable" },
                BtnKind::Mini,
                third,
            )
            .clicked()
            {
                actions.push(Action::AgentToggle(id.clone()));
            }
            if button_fill(ui, "Check", BtnKind::Mini, third).clicked() {
                actions.push(Action::AgentCheck(id.clone()));
            }
        });
    });
}

pub fn project_card(
    ui: &mut Ui,
    project: &Project,
    sessions: usize,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    card_shell(ui, rect, |ui| {
        folder_chip(ui, 27.0);
        ui.add_space(12.0);
        text(ui, project.name.clone(), bold(12.0), TEXT());
        // Checklist F6-2: a moved or deleted folder is visible, not silent.
        if project.folder_missing {
            ui.add_space(2.0);
            text(ui, "folder missing - edit to relocate", mono(9.0), RED());
        }
        ui.add_space(4.0);
        wrapped(ui, project.path.clone(), sans(10.0), MUTED());
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 13.0;
            text(ui, format!("{sessions} sessions"), mono(9.0), DIM());
            text(ui, format!("⎇ {}", project.branch), mono(9.0), DIM());
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if button(ui, "Overview", BtnKind::Mini).clicked() {
                actions.push(Action::ProjectOpen(project.id.clone()));
            }
            if button(ui, "Live session ↗", BtnKind::Mini).clicked() {
                actions.push(Action::GoLive(project.id.clone()));
            }
            if button(ui, "Edit", BtnKind::Mini).clicked() {
                actions.push(Action::ProjectEdit(project.id.clone()));
            }
            if button(
                ui,
                if project.pinned { "Unpin" } else { "Pin" },
                BtnKind::Mini,
            )
            .clicked()
            {
                actions.push(Action::ProjectPin(project.id.clone()));
            }
            if button(ui, "Remove", BtnKind::Mini).clicked() {
                actions.push(Action::RemoveProject(project.id.clone()));
            }
        });
    });
}

/// What the card calls the agent a profile launches.
pub fn profile_agent_label(app: &AppState, profile: &Profile) -> String {
    if profile.agent.trim().is_empty() {
        return "Not set".to_string();
    }
    app.agent(&profile.agent)
        .map(|agent| agent.name.clone())
        .unwrap_or_else(|| profile.agent.clone())
}

/// What the card calls the workspace a profile is pinned to.
pub fn profile_project_label(app: &AppState, profile: &Profile) -> String {
    let Some(path) = profile.project_override.as_deref() else {
        return "Decide at launch".to_string();
    };
    let norm = |value: &str| {
        value
            .trim_start_matches([std::path::MAIN_SEPARATOR, '?'])
            .replace(std::path::MAIN_SEPARATOR, "/")
            .to_lowercase()
    };
    app.projects()
        .iter()
        .find(|candidate| norm(&candidate.path) == norm(path))
        .map(|candidate| candidate.name.clone())
        .unwrap_or_else(|| {
            path.trim_start_matches([std::path::MAIN_SEPARATOR, '?'])
                .rsplit(['/', std::path::MAIN_SEPARATOR])
                .next()
                .unwrap_or(path)
                .to_string()
        })
}

pub fn profile_card(
    app: &AppState,
    ui: &mut Ui,
    profile: &Profile,
    actions: &mut Vec<Action>,
    rect: Rect,
) {
    card_shell(ui, rect, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            agent_chip(ui, "\u{25c8}", AGENT_PROFILE(), 24.0);
            if profile.agent_missing {
                crate::widgets::badge(ui, "Agent missing", AMBER(), AMBER_BG());
            } else if profile.agent.trim().is_empty() {
                crate::widgets::badge(ui, "Unbound", AMBER(), AMBER_BG());
            } else {
                crate::widgets::badge(ui, &profile_agent_label(app, profile), GREEN(), GREEN_BG());
            }
        });
        ui.add_space(11.0);
        text(ui, profile.name.clone(), bold(12.0), TEXT());
        ui.add_space(4.0);
        wrapped(ui, profile.desc.clone(), sans(10.0), MUTED());
        ui.add_space(9.0);
        hline_local(ui, SESSION_LINE());
        ui.add_space(8.0);
        text(
            ui,
            format!("AGENT   {}", profile_agent_label(app, profile)),
            mono(9.0),
            DIM(),
        );
        text(
            ui,
            format!("PROJECT   {}", profile_project_label(app, profile)),
            mono(9.0),
            DIM(),
        );
        text(ui, format!("SHELL   {}", profile.shell), mono(9.0), DIM());
        text(
            ui,
            format!(
                "WORKTREE   {}",
                if profile.worktree {
                    "Enabled"
                } else {
                    "Disabled"
                }
            ),
            mono(9.0),
            DIM(),
        );
        text(
            ui,
            format!(
                "READ ONLY   {}",
                if profile.readonly { "Yes" } else { "No" }
            ),
            mono(9.0),
            DIM(),
        );
        if !profile.variables.is_empty() {
            let missing = profile
                .variables
                .iter()
                .filter(|variable| !variable.has_value)
                .count();
            let label = if missing == 0 {
                format!("SECRETS   {} stored", profile.variables.len())
            } else {
                format!(
                    "SECRETS   {} of {} missing",
                    missing,
                    profile.variables.len()
                )
            };
            text(
                ui,
                label,
                mono(9.0),
                if missing == 0 { DIM() } else { AMBER() },
            );
        }
        ui.add_space(9.0);
        let gap = 6.0;
        let half = ((ui.available_width() - gap) / 2.0).floor().max(60.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            if button_fill(ui, "Configure", BtnKind::Mini, half).clicked() {
                actions.push(Action::ProfileEdit(profile.id.clone()));
            }
            if button_fill(ui, "Use profile", BtnKind::Mini, half).clicked() {
                actions.push(Action::ProfileUse(profile.id.clone()));
            }
        });
    });
}

/// `.settingrow` with a `.toggle` control.
pub fn setting_row(
    ui: &mut Ui,
    title: &str,
    description: &str,
    on: bool,
    key: &str,
    actions: &mut Vec<Action>,
) {
    let width = ui.available_width();
    let response = Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(80.0));
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((width - 32.0 - 54.0).max(80.0));
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    text(ui, title, bold(11.0), TEXT());
                    ui.add_space(4.0);
                    wrapped(ui, description, sans(9.0), MUTED());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle(ui, on).clicked() {
                        actions.push(Action::ToggleSetting(key.to_string()));
                    }
                });
            });
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom() - 0.5,
        Stroke::new(1.0_f32, SETTING_LINE()),
    );
}

pub fn hline_local(ui: &mut Ui, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, color);
}

/// Table header cells (`th`): 9px mono uppercase on #141c25.
pub fn table_header(ui: &mut Ui, headers: &[&str], fractions: &[f32]) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::hover());
    ui.painter().rect_filled(rect, 0, TH_BG());
    let mut x = rect.left();
    for (index, header) in headers.iter().enumerate() {
        let cell_width = width * fractions[index];
        let cell = Rect::from_min_size(
            egui::pos2(x, rect.top()),
            Vec2::new(cell_width, rect.height()),
        );
        let inner = cell.shrink2(Vec2::new(14.0, 0.0));
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.set_clip_rect(inner);
                text(ui, header.to_uppercase(), mono(9.0), DIM());
            },
        );
        x += cell_width;
    }
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0_f32, LINE()),
    );
}

/// Table body row with hover highlight and bottom border.
pub fn table_row(ui: &mut Ui, height: f32, fractions: &[f32], add: impl FnOnce(&mut Ui, &[Rect])) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    if response.hovered() {
        ui.painter().rect_filled(rect, 0, ROW_HOVER());
    }
    let mut cells = Vec::with_capacity(fractions.len());
    let mut x = rect.left();
    for fraction in fractions {
        let cell_width = width * fraction;
        cells.push(Rect::from_min_size(
            egui::pos2(x, rect.top()),
            Vec2::new(cell_width, rect.height()),
        ));
        x += cell_width;
    }
    add(ui, &cells);
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0_f32, TD_LINE()),
    );
}

/// Centered content inside one table cell.
pub fn cell<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let inner = rect.shrink2(Vec2::new(14.0, 0.0));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.set_clip_rect(inner);
            add(ui)
        },
    )
    .inner
}

/// `.choice` card painted into an exact rect so the two-column grid stays aligned.
pub fn choice_slot(
    ui: &mut Ui,
    rect: Rect,
    selected: bool,
    glyph: &str,
    style: (Color32, Color32),
    title: &str,
    subtitle: &str,
) -> eframe::egui::Response {
    let response = ui.interact(rect, ui.id().with(("choice", title)), Sense::click());
    response.widget_info(|| {
        eframe::egui::WidgetInfo::selected(
            eframe::egui::WidgetType::SelectableLabel,
            true,
            selected,
            title.to_owned(),
        )
    });
    let (bg, stroke) = if selected {
        (CHOICE_SEL_BG(), Stroke::new(1.0_f32, CHOICE_SEL_LINE()))
    } else {
        (CHOICE_BG(), Stroke::new(1.0_f32, LINE()))
    };
    ui.painter()
        .rect(rect, cr(8), bg, stroke, egui::StrokeKind::Inside);
    let inner = rect.shrink2(Vec2::new(9.0, 0.0));
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.set_clip_rect(inner);
            ui.spacing_mut().item_spacing.x = 8.0;
            agent_chip(ui, glyph, style, 22.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                text(ui, title.to_string(), sans(11.0), TEXT());
                ui.add_space(2.0);
                text(ui, subtitle.to_string(), sans(9.0), DIM());
            });
        },
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod profile_label_tests {
    use super::*;
    use crate::engine::Profile;

    fn profile(agent: &str, project: Option<&str>) -> Profile {
        Profile {
            id: "pr1".into(),
            name: "P".into(),
            desc: String::new(),
            agent: agent.into(),
            project_override: project.map(|path| path.to_string()),
            shell: "Default shell".into(),
            worktree: false,
            readonly: false,
            agent_missing: false,
            variables: Vec::new(),
        }
    }

    #[test]
    fn the_agent_label_resolves_the_registry_name() {
        let app = AppState::default();
        assert_eq!(
            profile_agent_label(&app, &profile("claude", None)),
            "Claude Code"
        );
        assert_eq!(profile_agent_label(&app, &profile("ghost", None)), "ghost");
        assert_eq!(profile_agent_label(&app, &profile("", None)), "Not set");
    }

    #[test]
    fn the_project_label_prefers_the_workspace_name() {
        let app = AppState::default();
        assert_eq!(
            profile_project_label(&app, &profile("claude", Some("~/work/ekklesia"))),
            "ekklesia-saas"
        );
        // A path no workspace claims falls back to its tail.
        assert_eq!(
            profile_project_label(&app, &profile("claude", Some("D:/elsewhere/repo"))),
            "repo"
        );
        assert_eq!(
            profile_project_label(&app, &profile("claude", None)),
            "Decide at launch"
        );
    }
}
