//! Schema v2 sidebar (`aside.side`): projects with their sessions, agents with
//! quick launch, and the honesty footer. Replaces the v1 navigation rail - the
//! pages it used to list live in the top-bar tabs and overflow menu now.

use crate::actions::Action;
use crate::app::{AppState, Modal, Page};
use crate::theme::*;
use crate::widgets::status_dot;
use eframe::egui::{self, Color32, Sense, Stroke, Ui, Vec2};

pub fn sidebar(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    // The honesty footer is a fixed block pinned below the scrolling list
    // (`.sfoot { margin-top: auto }`), with its schema top border.
    let footer_height = 58.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .max_height((ui.available_height() - footer_height).max(160.0))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;

            if header(ui, "Projects", Some(("+", "New session (Alt+N)"))) {
                actions.push(Action::OpenModal(Modal::AddProject {
                    name: String::new(),
                    path: String::new(),
                    branch: "main".into(),
                }));
            }
            let projects = app.projects().to_vec();
            for project in &projects {
                let sessions = app
                    .sessions()
                    .iter()
                    .filter(|session| session.project == project.id)
                    .cloned()
                    .collect::<Vec<_>>();
                if project_row(ui, &project.name, sessions.len()) {
                    actions.push(Action::SetLiveProject(project.id.clone()));
                }
                for session in &sessions {
                    if session_row(app, ui, session) {
                        actions.push(Action::SetLiveProject(project.id.clone()));
                        actions.push(Action::FocusSession(session.id.clone()));
                        actions.push(Action::Go(Page::Live));
                    }
                }
            }

            if header(ui, "Agents", Some(("◇", "Open the registry"))) {
                actions.push(Action::Go(Page::Agents));
            }
            let agents = app.agents().to_vec();
            for agent in &agents {
                let sub = if agent.installed {
                    if agent.version.is_empty() {
                        "ready".to_owned()
                    } else {
                        format!("v{}", agent.version)
                    }
                } else {
                    "not found".to_owned()
                };
                if agent_row(
                    ui,
                    &agent.icon,
                    agent.style.chip(),
                    &agent.name,
                    &sub,
                    agent.installed,
                ) {
                    if agent.installed {
                        actions.push(Action::OpenModal(Modal::Launch {
                            agent: agent.id.clone(),
                            project: app.live_project.clone(),
                            profile: app
                                .profiles()
                                .first()
                                .map(|profile| profile.id.clone())
                                .unwrap_or_default(),
                            label: agent.name.clone(),
                        }));
                    } else {
                        actions.push(Action::Go(Page::Agents));
                        app.notify(format!(
                            "{} is not installed - open the registry to see install steps.",
                            agent.name
                        ));
                    }
                }
            }
        });
    // The fixed footer: 1px top border, 12px left gutter, honesty line and
    // the engine/version readout - painted directly so no layout pass can
    // push it around.
    let (footer, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), footer_height),
        Sense::hover(),
    );
    ui.painter().hline(
        footer.x_range(),
        footer.top() + 0.5,
        Stroke::new(1.0_f32, LINE()),
    );
    let honesty = ui.painter().layout(
        "Runs on this machine. No cloud service, no account.".to_owned(),
        sans(10.5),
        DIM(),
        footer.width() - 24.0,
    );
    let honesty_height = honesty.size().y;
    ui.painter().galley(
        egui::pos2(footer.left() + 12.0, footer.top() + 9.0),
        honesty,
        DIM(),
    );
    let version = ui.painter().layout_no_wrap(
        format!(
            "UCAL {} \u{00b7} v{}",
            if app.is_live() { "LIVE" } else { "PREVIEW" },
            env!("CARGO_PKG_VERSION")
        ),
        mono(9.5),
        DIM(),
    );
    ui.painter().galley(
        egui::pos2(
            footer.left() + 12.0,
            footer.top() + 9.0 + honesty_height + 4.0,
        ),
        version,
        DIM(),
    );
}

/// `.sh`: section header with an optional trailing icon button, drawn on one
/// full-width row with explicit offsets. A nested right-to-left layout here
/// used to inflate the ScrollArea's min content width by 18px, which pushed
/// every row's status dots past the panel edge.
fn header(ui: &mut Ui, label: &str, action: Option<(&str, &str)>) -> bool {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::click());
    let label_galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), sans(11.0), DIM());
    ui.painter().galley(
        egui::pos2(
            rect.left() + 12.0,
            rect.center().y - label_galley.size().y / 2.0,
        ),
        label_galley,
        DIM(),
    );
    let mut clicked = false;
    if let Some((glyph, _tip)) = action {
        let button = egui::Rect::from_min_size(
            egui::pos2(rect.right() - 32.0, rect.center().y - 10.0),
            Vec2::splat(20.0),
        );
        let hit = ui.interact(button, ui.id().with(("ucal-sh-btn", label)), Sense::click());
        if hit.hovered() {
            ui.painter().rect_filled(button, cr(3), PANEL2());
        }
        let color = if hit.hovered() { TEXT() } else { DIM() };
        let galley = ui
            .painter()
            .layout_no_wrap(glyph.to_owned(), sans(11.0), color);
        ui.painter()
            .galley(button.center() - galley.size() / 2.0, galley, color);
        clicked = hit.clicked();
    }
    ui.add_space(5.0);
    clicked
}

/// `.proj`: a workspace row with its session count.
fn project_row(ui: &mut Ui, name: &str, count: usize) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, cr(3), PANEL());
    }
    let chip = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 12.0, rect.center().y - 8.0),
        Vec2::splat(16.0),
    );
    ui.painter().rect_filled(chip, cr(4), FOLDER_BG());
    let glyph = ui
        .painter()
        .layout_no_wrap("\u{25af}".to_owned(), sans(9.5), FOLDER_TEXT());
    ui.painter()
        .galley(chip.center() - glyph.size() / 2.0, glyph, FOLDER_TEXT());
    let name_galley = ui
        .painter()
        .layout_no_wrap(name.to_owned(), sans(11.5), TEXT());
    ui.painter().galley(
        egui::pos2(
            rect.left() + 34.0,
            rect.center().y - name_galley.size().y / 2.0,
        ),
        name_galley,
        TEXT(),
    );
    let count_galley = ui
        .painter()
        .layout_no_wrap(count.to_string(), mono(9.5), DIM());
    ui.painter().galley(
        egui::pos2(
            rect.right() - 12.0 - count_galley.size().x,
            rect.center().y - count_galley.size().y / 2.0,
        ),
        count_galley,
        DIM(),
    );
    response.clicked()
}

/// The v2 glyph chip, drawn directly so rows stay painter-only surfaces.
fn chip_at(ui: &mut Ui, x: f32, y: f32, icon: &str, style: (Color32, Color32), size: f32) {
    let rect = eframe::egui::Rect::from_min_size(egui::pos2(x, y), Vec2::splat(size));
    ui.painter().rect_filled(rect, cr(3), style.0);
    let galley = ui
        .painter()
        .layout_no_wrap(icon.to_owned(), semi(size * 0.55), style.1);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, style.1);
}

/// `.srow`: a session under its project - glyph, name over branch, status dot.
/// Highlighted when it sits on the grid (`vis`) or owns the focus ring.
fn session_row(app: &mut AppState, ui: &mut Ui, session: &crate::engine::Session) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    // Checklist G2: name the row for the accessibility tree.
    response.widget_info(|| {
        eframe::egui::WidgetInfo::labeled(
            eframe::egui::WidgetType::Button,
            true,
            // The title already ends in "session"; appending it again
            // produced accessible names like "Sleeper session session".
            session.title.clone(),
        )
    });
    let on_grid = app
        .live_sessions()
        .iter()
        .any(|visible| visible.id == session.id);
    let focused = app.focused_tile.as_deref() == Some(session.id.as_str());
    let agent = app.agent(&session.agent);
    let style = agent
        .map(|agent| agent.style.chip())
        .unwrap_or((PANEL3(), TEXT()));
    if focused {
        ui.painter().rect_filled(rect, cr(0), PANEL2());
        ui.painter()
            .vline(rect.left(), rect.y_range(), Stroke::new(2.0_f32, style.0));
    } else if on_grid || response.hovered() {
        ui.painter().rect_filled(rect, cr(0), PANEL());
    }
    chip_at(
        ui,
        rect.left() + 22.0,
        rect.center().y - 10.0,
        agent.map(|a| a.icon.as_str()).unwrap_or("?"),
        style,
        20.0,
    );
    let name = agent
        .map(|agent| agent.name.clone())
        .unwrap_or_else(|| session.agent.clone());
    let name_galley = ui
        .painter()
        .layout_no_wrap(name.clone(), sans(11.5), TEXT());
    ui.painter().galley(
        egui::pos2(rect.left() + 48.0, rect.top() + 5.0),
        name_galley,
        TEXT(),
    );
    let branch_galley = ui
        .painter()
        .layout_no_wrap(session.branch.clone(), sans(10.5), DIM());
    ui.painter().galley(
        egui::pos2(rect.left() + 48.0, rect.top() + 17.0),
        branch_galley,
        DIM(),
    );
    status_dot(
        ui.painter(),
        egui::pos2(rect.right() - 18.0, rect.center().y),
        4.0,
        session.status,
    );
    response.clicked()
}

/// `.arow`: an agent with its health sub-label. Missing agents stay dim.
fn agent_row(
    ui: &mut Ui,
    icon: &str,
    style: (Color32, Color32),
    name: &str,
    sub: &str,
    installed: bool,
) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::click());
    response.widget_info(|| {
        eframe::egui::WidgetInfo::labeled(
            eframe::egui::WidgetType::Button,
            true,
            format!("Agent {name}"),
        )
    });
    if response.hovered() {
        ui.painter().rect_filled(rect, cr(0), PANEL());
    }
    chip_at(
        ui,
        rect.left() + 12.0,
        rect.center().y - 10.0,
        icon,
        style,
        20.0,
    );
    let name_galley = ui.painter().layout_no_wrap(
        name.to_owned(),
        sans(11.5),
        if installed { TEXT() } else { DIM() },
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 38.0, rect.top() + 5.0),
        name_galley,
        if installed { TEXT() } else { DIM() },
    );
    let sub_color = if installed { MUTED() } else { DIM() };
    let sub_galley = ui
        .painter()
        .layout_no_wrap(sub.to_owned(), sans(10.5), sub_color);
    ui.painter().galley(
        egui::pos2(rect.left() + 38.0, rect.top() + 17.0),
        sub_galley,
        sub_color,
    );
    response.clicked()
}
