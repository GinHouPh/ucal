//! `renderSettings`.

use crate::actions::Action;
use crate::app::AppState;
use crate::collections::setting_row;
use crate::theme::*;
use crate::widgets::{button, panel, panel_head, text, wrapped, BtnKind};
use eframe::egui::{self, Align, Layout, Margin, Stroke, Ui};

/// One settings row: either a switch or a fixed value with a badge.
enum Row {
    Toggle {
        key: &'static str,
        title: &'static str,
        description: &'static str,
    },
    Fixed {
        title: &'static str,
        description: &'static str,
        badge: &'static str,
        detail: &'static str,
    },
}

impl Row {
    const fn toggle(key: &'static str, title: &'static str, description: &'static str) -> Self {
        Self::Toggle {
            key,
            title,
            description,
        }
    }

    const fn fixed(
        title: &'static str,
        description: &'static str,
        badge: &'static str,
        detail: &'static str,
    ) -> Self {
        Self::Fixed {
            title,
            description,
            badge,
            detail,
        }
    }
}

type SettingGroup = (&'static str, &'static [Row]);

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    super::page_actions(ui, |ui| {
        if button(ui, "Reset defaults", BtnKind::Ghost).clicked() {
            actions.push(Action::ResetSettings);
        }
    });

    static GROUPS: [SettingGroup; 3] = [
        (
            "Session management",
            &[
                Row::toggle(
                    "restore",
                    "Restore sessions on startup",
                    "Reopen the last workspace and session layout.",
                ),
                Row::fixed(
                    "Confirm before closing active sessions",
                    "Stop, remove and worktree cleanup always ask first; this is not a preference.",
                    "Always on",
                    "",
                ),
                Row::toggle(
                    "worktreeWarn",
                    "Enable session worktrees",
                    "Let profiles that ask for one start in a fresh git worktree.",
                ),
            ],
        ),
        (
            "Notifications",
            &[
                Row::toggle(
                    "notifications",
                    "Session notices",
                    "Show an in-app notice when an agent needs input or exits.",
                ),
                // Nothing sends OS toasts yet, so the row says so instead of
                // offering a switch that would do nothing.
                Row::fixed(
                    "Desktop notifications",
                    "OS-level toasts are not wired in this build. Session notices appear inside UCAL.",
                    "Not available",
                    "",
                ),
            ],
        ),
        (
            "Privacy & appearance",
            &[
                // The PRD forbids terminal-content telemetry, so this is a
                // statement of fact rather than a control.
                Row::fixed(
                    "Share anonymous usage diagnostics",
                    "UCAL has no diagnostics collector and never captures terminal content.",
                    "Always off",
                    "",
                ),
                Row::toggle(
                    "theme",
                    "Use dark appearance",
                    "Stored with the workspace. This build ships the dark palette only.",
                ),
            ],
        ),
    ];

    for (title, items) in GROUPS.iter() {
        panel(ui, |ui| {
            panel_head(ui, title, "", |_ui| {});
            for row in items.iter() {
                match row {
                    Row::Toggle {
                        key,
                        title,
                        description,
                    } => setting_row(
                        ui,
                        title,
                        description,
                        app.settings().get(key),
                        key,
                        actions,
                    ),
                    Row::Fixed {
                        title,
                        description,
                        badge,
                        detail,
                    } => static_row(ui, title, description, Some(badge), detail),
                }
            }
        });
        super::panel_gap(ui);
    }

    panel(ui, |ui| {
        panel_head(ui, "About UCAL", "", |_ui| {});
        static_row(
            ui,
            "Version",
            if app.is_live() {
                "Live build · sessions, projects, profiles and activity are stored in a local SQLite database."
            } else {
                "Prototype build · UI state is stored in memory only."
            },
            None,
            "0.2.0-preview",
        );
        static_row(
            ui,
            "Runtime integration",
            if app.is_live() {
                "PTY sessions, CLI detection and the OS keychain are connected. Worktrees and session restore are wired to the store."
            } else {
                "PTY, ConPTY, real CLI detection and OS keychain are not connected in this HTML prototype."
            },
            if app.is_live() {
                None
            } else {
                Some("Not connected")
            },
            if app.is_live() { "Connected" } else { "" },
        );
    });
}

/// `.settingrow` with a static right-hand value (or an amber badge).
fn static_row(ui: &mut Ui, title: &str, description: &str, badge: Option<&str>, value: &str) {
    let width = ui.available_width();
    let response = egui::Frame::new()
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(80.0));
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((width - 32.0 - 150.0).max(80.0));
                    ui.spacing_mut().item_spacing = eframe::egui::Vec2::ZERO;
                    text(ui, title, bold(11.0), TEXT);
                    ui.add_space(4.0);
                    wrapped(ui, description, sans(9.0), MUTED);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(label) = badge {
                        crate::widgets::badge(ui, label, AMBER, AMBER_BG);
                    } else if !value.is_empty() {
                        text(ui, value.to_string(), sans(10.0), DIM);
                    }
                });
            });
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom() - 0.5,
        Stroke::new(1.0_f32, SETTING_LINE),
    );
}
