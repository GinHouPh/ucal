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
    /// Which keys the UI will actually offer, for tests.
    #[cfg(test)]
    fn key(&self) -> Option<&'static str> {
        match self {
            Self::Toggle { key, .. } => Some(key),
            Self::Fixed { .. } => None,
        }
    }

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

type SettingGroup = (&'static str, Vec<Row>);

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    super::page_actions(ui, |ui| {
        if button(ui, "Reset defaults", BtnKind::Ghost).clicked() {
            actions.push(Action::ResetSettings);
        }
    });

    let desktop_notifications = desktop_notifications_row(app.is_live());

    let groups: Vec<SettingGroup> = vec![
        (
            "Session management",
            vec![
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
                Row::toggle(
                    "soundCues",
                    "Play sound cues",
                    "A short system sound when an agent needs input or exits. Desktop notifications and sound are separate switches.",
                ),
                Row::toggle(
                    "extendedScrollback",
                    "Extended scrollback",
                    "New sessions keep 5000 lines of terminal history instead of 1000. Sessions already running keep the buffer they were born with.",
                ),
            ],
        ),
        (
            "Notifications",
            vec![
                Row::toggle(
                    "notifications",
                    "Session notices",
                    "Show an in-app notice when an agent needs input or exits.",
                ),
                desktop_notifications,
            ],
        ),
        (
            "Privacy & appearance",
            vec![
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
                    "Switches the whole interface between the dark and light palettes. Terminal tiles stay dark: the ANSI colours your agent emits are not restyled.",
                ),
            ],
        ),
    ];

    for (title, items) in &groups {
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
        panel_head(ui, "Team config", "", |_ui| {});
        if app.is_live() {
            crate::widgets::pad(ui, 11, 8, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if button(ui, "Export team config", BtnKind::Ghost).clicked() {
                        actions.push(Action::ExportTeamConfig);
                    }
                    if button(ui, "Import team config…", BtnKind::Ghost).clicked() {
                        actions.push(Action::ImportTeamConfig);
                    }
                });
            });
            static_row(
                ui,
                "Share agents and profiles",
                "Exports a TOML file you can keep in a repo or dotfiles. Secret values never travel: variable names are declared and each machine fills its own keychain.",
                None,
                "",
            );
        } else {
            static_row(
                ui,
                "Share agents and profiles",
                "Team config export and import need the live engine and its registry file.",
                None,
                if app.is_live() {
                    ""
                } else {
                    "Live engine only"
                },
            );
        }
    });
    super::panel_gap(ui);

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
            env!("CARGO_PKG_VERSION"),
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
                    text(ui, title, bold(11.0), TEXT());
                    ui.add_space(4.0);
                    wrapped(ui, description, sans(9.0), MUTED());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some(label) = badge {
                        crate::widgets::badge(ui, label, AMBER(), AMBER_BG());
                    } else if !value.is_empty() {
                        text(ui, value.to_string(), sans(10.0), DIM());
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

/// Prototype data has no processes behind it, so a desktop toast there would be
/// theatre: the switch only exists where the engine can actually raise one.
fn desktop_notifications_row(live: bool) -> Row {
    if live {
        Row::toggle(
            "desktopNotifications",
            "Desktop notifications",
            "Ask the operating system for a notification when an agent needs input or exits.",
        )
    } else {
        Row::fixed(
            "Desktop notifications",
            "Prototype data has no processes to watch, so there is nothing to notify about.",
            "Live sessions only",
            "",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_switch_exists_only_where_it_can_do_something() {
        // Live: a real switch on the store-backed setting.
        assert_eq!(
            desktop_notifications_row(true).key(),
            Some("desktopNotifications")
        );
        // Prototype: a statement, never a control that cannot work.
        assert_eq!(desktop_notifications_row(false).key(), None);
    }
}
