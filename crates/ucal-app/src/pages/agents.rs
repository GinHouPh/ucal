//! `renderAgents`.

use crate::actions::Action;
use crate::app::AppState;
use crate::collections::agent_card;
use crate::theme::*;
use crate::widgets::{
    button, notice, pad, panel, panel_head, summary_code_line, summary_line, wrapped, BtnKind,
};
use eframe::egui::Ui;

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    super::page_actions(ui, |ui| {
        if button(ui, "+ Add agent", BtnKind::Primary).clicked() {
            actions.push(Action::OpenModal(crate::app::Modal::AddAgent {
                name: String::new(),
                command: String::new(),
                vendor: String::new(),
                description: String::new(),
            }));
        }
    });

    notice(
        ui,
        "UCAL is a launcher and session manager, not a replacement coding agent. This registry is the shared configuration layer for supported CLIs.",
    );
    ui.add_space(13.0);

    let agents = app.agents().to_vec();
    panel(ui, |ui| {
        panel_head(
            ui,
            "Configured agents",
            &format!("/ {} ADAPTERS", agents.len()),
            |_ui| {},
        );
        pad(ui, 10, 10, |ui| {
            if agents.is_empty() {
                if crate::widgets::empty_action(
                    ui,
                    "No agents are configured yet. Register a CLI here, or copy an entry into agents.toml (palette: reload the registry afterwards).",
                    "+ Register agent",
                ) {
                    actions.push(Action::OpenModal(crate::app::Modal::AddAgent {
                        name: String::new(),
                        command: String::new(),
                        vendor: String::new(),
                        description: String::new(),
                    }));
                }
                return;
            }
            super::card_rows(ui, agents.len(), 176.0, |ui, index, rect| {
                agent_card(ui, &agents[index], actions, rect);
            });
        });
    });
    super::panel_gap(ui);

    panel(ui, |ui| {
        panel_head(ui, "Adapter configuration", "/ DECLARATIVE MODEL", |_ui| {});
        pad(ui, 15, 14, |ui| {
            summary_line(
                ui,
                "",
                MUTED(),
                "Each agent definition can include a display name, executable command, arguments, environment variables, version check and status parser.",
            );
            ui.add_space(7.0);
            summary_code_line(
                ui,
                "",
                "",
                "name · command · args · env · working_dir · version_check",
                CODE(),
            );
            ui.add_space(2.0);
            wrapped(ui, "", sans(9.0), DIM());
        });
    });
}
