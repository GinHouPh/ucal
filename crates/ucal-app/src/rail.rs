//! Sidebar navigation rail (`aside.sidebar`).

use crate::actions::Action;
use crate::app::{AppState, Modal, Page};
use crate::chrome;
use crate::theme::*;
use crate::widgets::{button, text, BtnKind};
use eframe::egui::{self, Align, Layout, Response, Sense, Stroke, Ui, Vec2};

pub fn sidebar(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    let collapsed = app.sidebar_collapsed;
    let height = (ui.available_height() - 10.0).max(220.0);
    // The rail is the full window height now, so it is a flat surface with a
    // single visible edge (the right one) instead of a floating rounded card.
    egui::Frame::new()
        .fill(SIDE_RAIL())
        .stroke(Stroke::new(1.0_f32, BRAND_LINE()))
        .inner_margin(egui::Margin::symmetric(10, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(height);
            ui.spacing_mut().item_spacing.y = 1.0;

            brand(ui, collapsed, actions);
            if !collapsed {
                nav_label(ui, "Workspace", None);
            }
            let items: [(Page, &str, &str); 4] = [
                (Page::Overview, "◫", "Overview"),
                (Page::Sessions, "▦", "All sessions"),
                (Page::Activity, "◷", "Activity"),
                (Page::Agents, "◇", "Agent library"),
            ];
            for (page, glyph, label) in items {
                let badge = (page == Page::Sessions).then(|| format!("{:02}", app.active_count()));
                if nav_item(ui, glyph, label, app.page == page, badge, collapsed).clicked() {
                    actions.push(Action::Go(page));
                }
            }
            if !collapsed {
                nav_label(ui, "Manage", None);
            }
            let manage: [(Page, &str, &str); 3] = [
                (Page::Projects, "▱", "Projects"),
                (Page::Profiles, "◈", "Profiles"),
                (Page::Settings, "⚙", "Settings"),
            ];
            for (page, glyph, label) in manage {
                if nav_item(ui, glyph, label, app.page == page, None, collapsed).clicked() {
                    actions.push(Action::Go(page));
                }
            }

            let pinned_header = if collapsed {
                None
            } else {
                nav_label(ui, "Pinned projects", Some("+"))
            };
            if pinned_header == Some(true) {
                actions.push(Action::OpenModal(Modal::AddProject {
                    name: String::new(),
                    path: String::new(),
                    branch: "main".into(),
                }));
            }
            let pinned = app
                .projects()
                .iter()
                .filter(|project| project.pinned)
                .cloned()
                .collect::<Vec<_>>();
            for project in pinned {
                let count = app.project_session_count(&project.id);
                if project_item(
                    ui,
                    &project.id,
                    &project.name,
                    &project.path,
                    count,
                    app.selected_project == project.id,
                    collapsed,
                )
                .clicked()
                {
                    actions.push(Action::ProjectOpen(project.id.clone()));
                }
            }

            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let version = egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(10, 12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if collapsed {
                                return;
                            }
                            text(
                                ui,
                                if app.engine_label == "live" {
                                    "UCAL LIVE"
                                } else {
                                    "UCAL PREVIEW"
                                },
                                mono(9.0),
                                if app.engine_label == "live" {
                                    GREEN()
                                } else {
                                    DIM()
                                },
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                text(
                                    ui,
                                    format!("v{}", env!("CARGO_PKG_VERSION")),
                                    mono(9.0),
                                    DIM(),
                                );
                            });
                        });
                    })
                    .response;
                ui.painter().hline(
                    version.rect.x_range(),
                    version.rect.top() - 0.5,
                    Stroke::new(1.0_f32, LINE()),
                );
                if nav_item(ui, "?", "Help & shortcuts", false, None, collapsed).clicked() {
                    actions.push(Action::Help);
                }
                if nav_item(ui, "⚙", "Preferences", false, None, collapsed).clicked() {
                    actions.push(Action::Go(Page::Settings));
                }
                ui.add_space(8.0);
            });
        });
}

fn brand(ui: &mut Ui, collapsed: bool, actions: &mut Vec<Action>) {
    let ctx = ui.ctx().clone();
    let width = ui.available_width();
    // One title-bar-height row, so the rail top and the top bar line up.
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width.max(1.0), 60.0), Sense::hover());
    chrome::title_drag(ui, "ucal-rail-drag", rect, &ctx);
    let size = 27.0;
    let logo_rect = if collapsed {
        egui::Rect::from_center_size(rect.center(), Vec2::splat(size))
    } else {
        egui::Rect::from_min_size(
            egui::pos2(rect.left() + 7.0, rect.center().y - size / 2.0),
            Vec2::splat(size),
        )
    };
    ui.painter().rect_filled(
        logo_rect,
        cr(9),
        eframe::egui::Color32::from_rgb(0xbf, 0xf4, 0xd5),
    );
    let galley = ui.painter().layout_no_wrap(
        "u".to_owned(),
        black(17.0),
        eframe::egui::Color32::from_rgb(0x10, 0x25, 0x1a),
    );
    ui.painter().galley(
        logo_rect.center() - galley.size() / 2.0,
        galley,
        eframe::egui::Color32::from_rgb(0x10, 0x25, 0x1a),
    );
    if !collapsed {
        let brand = ui
            .painter()
            .layout_no_wrap("ucal".to_owned(), black(15.0), TEXT());
        ui.painter().galley(
            egui::pos2(
                logo_rect.right() + 10.0,
                rect.center().y - brand.size().y / 2.0,
            ),
            brand,
            TEXT(),
        );
        // The collapse control lives in the rail, where the sidebar it folds is.
        let slot = egui::Rect::from_min_size(
            egui::pos2(rect.right() - 30.0, rect.center().y - 13.0),
            Vec2::new(24.0, 26.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(slot)
                .layout(Layout::top_down(Align::Center)),
        );
        if button(&mut child, "«", crate::widgets::BtnKind::Icon).clicked() {
            actions.push(crate::actions::Action::ToggleSidebar);
        }
    } else {
        let slot = egui::Rect::from_min_size(
            egui::pos2(rect.center().x - 12.0, rect.bottom() + 4.0),
            Vec2::new(24.0, 24.0),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(slot)
                .layout(Layout::top_down(Align::Center)),
        );
        if button(&mut child, "»", crate::widgets::BtnKind::Icon).clicked() {
            actions.push(crate::actions::Action::ToggleSidebar);
        }
    }
    ui.add_space(6.0);
}

fn nav_label(ui: &mut Ui, label: &str, action: Option<&str>) -> Option<bool> {
    let mut clicked = false;
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 12,
            bottom: 7,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                text(ui, label.to_uppercase(), mono(9.0), DIM());
                if let Some(glyph) = action {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, glyph, BtnKind::Small).clicked() {
                            clicked = true;
                        }
                    });
                }
            });
        });
    action.map(|_| clicked)
}

fn nav_item(
    ui: &mut Ui,
    glyph: &str,
    label: &str,
    active: bool,
    badge: Option<String>,
    collapsed: bool,
) -> Response {
    let width = ui.available_width();
    let height = if collapsed { 36.0 } else { 34.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = response.hovered();
    if active {
        ui.painter().rect_filled(rect, cr(8), NAV_ACTIVE_BG());
    } else if hovered {
        ui.painter().rect_filled(rect, cr(8), PANEL2());
    }
    let color = if active {
        NAV_ACTIVE_TEXT()
    } else if hovered {
        TEXT()
    } else {
        MUTED()
    };
    let glyph_galley = ui
        .painter()
        .layout_no_wrap(glyph.to_owned(), sans(14.0), color);
    if collapsed {
        ui.painter().galley(
            rect.center() - glyph_galley.size() / 2.0,
            glyph_galley,
            color,
        );
    } else {
        let glyph_x = rect.left() + 10.0 + (17.0 - glyph_galley.size().x) / 2.0;
        ui.painter().galley(
            egui::pos2(glyph_x, rect.center().y - glyph_galley.size().y / 2.0),
            glyph_galley,
            color,
        );
        let label_galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), sans(12.0), color);
        ui.painter().galley(
            egui::pos2(
                rect.left() + 37.0,
                rect.center().y - label_galley.size().y / 2.0,
            ),
            label_galley,
            color,
        );
        if let Some(badge) = badge {
            let galley = ui.painter().layout_no_wrap(badge, mono(10.0), DIM());
            ui.painter().galley(
                egui::pos2(
                    rect.right() - 10.0 - galley.size().x,
                    rect.center().y - galley.size().y / 2.0,
                ),
                galley,
                DIM(),
            );
        }
    }
    let hover = if collapsed {
        label.to_string()
    } else {
        String::new()
    };
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if hover.is_empty() {
        response
    } else {
        response.on_hover_text(hover)
    }
}

fn truncate_to_width(ui: &Ui, text: &str, font: egui::FontId, width: f32) -> String {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font.clone(), TEXT());
    if galley.size().x <= width {
        return text.to_owned();
    }
    let mut result = String::new();
    for character in text.chars() {
        let candidate = format!("{result}{character}…");
        let measured = ui
            .painter()
            .layout_no_wrap(candidate.clone(), font.clone(), TEXT());
        if measured.size().x > width {
            break;
        }
        result.push(character);
    }
    result.push('…');
    result
}

fn project_item(
    ui: &mut Ui,
    id: &str,
    name: &str,
    path: &str,
    count: usize,
    selected: bool,
    collapsed: bool,
) -> Response {
    let width = ui.available_width();
    let height = if collapsed { 43.0 } else { 47.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    if selected || response.hovered() {
        ui.painter().rect_filled(rect, cr(8), PANEL2());
    }
    let chip = 20.0;
    let chip_size = if collapsed { 27.0 } else { chip };
    let chip_rect = if collapsed {
        egui::Rect::from_center_size(rect.center(), Vec2::splat(chip_size))
    } else {
        egui::Rect::from_min_size(
            egui::pos2(rect.left() + 10.0, rect.center().y - chip_size / 2.0),
            Vec2::splat(chip_size),
        )
    };
    ui.painter().rect_filled(chip_rect, cr(6), FOLDER_BG());
    let folder = ui
        .painter()
        .layout_no_wrap("▱".to_owned(), sans(chip_size * 0.55), FOLDER_TEXT());
    ui.painter().galley(
        chip_rect.center() - folder.size() / 2.0,
        folder,
        FOLDER_TEXT(),
    );
    if !collapsed {
        let available = rect.right() - 10.0 - 34.0 - (chip_rect.right() + 8.0);
        let name = truncate_to_width(ui, name, semi(11.0), available.max(24.0));
        let name_galley = ui.painter().layout_no_wrap(name, semi(11.0), TEXT());
        ui.painter().galley(
            egui::pos2(chip_rect.right() + 8.0, rect.top() + 9.0),
            name_galley,
            TEXT(),
        );
        let path_galley = ui
            .painter()
            .layout_no_wrap(path.to_owned(), mono(9.0), DIM());
        ui.painter().galley(
            egui::pos2(chip_rect.right() + 8.0, rect.top() + 26.0),
            path_galley,
            DIM(),
        );
        let count_galley = ui
            .painter()
            .layout_no_wrap(count.to_string(), mono(9.0), GREEN());
        ui.painter().galley(
            egui::pos2(
                rect.right() - 10.0 - count_galley.size().x,
                rect.top() + 10.0,
            ),
            count_galley,
            GREEN(),
        );
    }
    let _ = id;
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if collapsed {
        response.on_hover_text(name.to_string())
    } else {
        response
    }
}
