//! `renderProfiles`.

use crate::actions::Action;
use crate::app::{AppState, Modal};
use crate::collections::profile_card;
use crate::widgets::{button, notice, pad, panel, panel_head, BtnKind};
use eframe::egui::Ui;

pub fn ui(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    super::page_actions(ui, |ui| {
        if button(ui, "+ New profile", BtnKind::Primary).clicked() {
            actions.push(Action::OpenModal(Modal::AddProfile {
                name: String::new(),
                description: String::new(),
                agent: app
                    .launchable_agents()
                    .first()
                    .map(|agent| agent.id.clone())
                    .unwrap_or_default(),
                project: app
                    .projects()
                    .first()
                    .map(|p| p.path.clone())
                    .unwrap_or_default(),
                worktree: false,
                readonly: false,
            }));
        }
    });

    let profiles = app.profiles().to_vec();
    panel(ui, |ui| {
        panel_head(
            ui,
            "Saved profiles",
            &format!("/ {} PROFILES", profiles.len()),
            |_ui| {},
        );
        pad(ui, 10, 10, |ui| {
            // Tall enough for the three behaviour lines plus an optional SECRETS
            // line: the action buttons were being clipped on profiles that carry
            // declared variables.
            // Tall enough for the behaviour lines (agent, project, shell,
            // worktree, read-only) plus an optional SECRETS line: the action
            // buttons were being clipped on profiles that carry variables.
            super::card_rows(ui, profiles.len(), 196.0, |ui, index, rect| {
                profile_card(app, ui, &profiles[index], actions, rect);
            });
        });
    });
    ui.add_space(13.0);
    notice(
        ui,
        "Profiles define launch behavior; credentials and secrets should be stored in the operating system keychain, never in plaintext profile files.",
    );
}
