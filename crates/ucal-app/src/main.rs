//! UCAL — native Rust port of `ucal_full_interactive_prototype_v3.html`.
//!
//! This build reproduces the prototype's design schema and mock data exactly;
//! no PTY, storage or agent process is connected yet.

mod actions;
mod app;
mod cards;
mod collections;
mod engine;
mod live_engine;
mod mock_engine;
mod modal_forms;
mod modals;
mod pages;
mod profile_secrets;
mod rail;
mod terminal;
mod terminal_input;
mod theme;
mod toasts;
mod widgets;

use crate::actions::Action;
use crate::app::{AppState, Page};
use crate::theme::*;
use crate::widgets::{button, text, BtnKind};
use eframe::egui::{
    self, Align, CursorIcon, Frame, Layout, Margin, Response, Sense, Stroke, Ui, Vec2,
};

struct UcalApp {
    state: AppState,
}

impl UcalApp {
    fn new(state: AppState) -> Self {
        Self { state }
    }
}

impl Default for UcalApp {
    fn default() -> Self {
        Self::new(AppState::default())
    }
}

impl eframe::App for UcalApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut actions: Vec<Action> = Vec::new();

        // The palette follows the stored preference, so the toggle takes effect
        // on the next frame rather than after a restart.
        let want_light = !self.state.settings().theme;
        if theme::light_mode() != want_light {
            theme::set_light(want_light);
            theme::apply_style(ctx);
        }

        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            actions.push(Action::QuickSwitch);
        }
        // Ctrl+L: jump to the live canvas of the current project.
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::L)) {
            actions.push(Action::GoLive(self.state.live_project.clone()));
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            actions.push(Action::CloseModal);
        }
        // Dialogs confirm on Enter; the terminal gets Enter only when no dialog
        // is open (the input pump skips that case).
        if self.state.modal.is_some()
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            actions.push(Action::ConfirmModal);
        }

        // Paint the whole window first. Panels are opaque, but a gap between two
        // of them would otherwise reveal the platform clear colour, which looks
        // like a black bar on a light palette.
        ctx.layer_painter(egui::LayerId::background())
            .rect_filled(ctx.content_rect(), 0, BG());

        egui::TopBottomPanel::top("ucal-top")
            .exact_height(60.0)
            .frame(Frame::new().fill(TOP()))
            .show(ctx, |ui| {
                top_bar(&mut self.state, ui, &mut actions);
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    ui.max_rect().bottom() - 0.5,
                    Stroke::new(1.0_f32, LINE()),
                );
            });

        let rail_width = if self.state.sidebar_collapsed {
            70.0
        } else {
            246.0
        };
        egui::SidePanel::left("ucal-rail")
            .exact_width(rail_width)
            .resizable(false)
            .frame(Frame::new().fill(BG()).inner_margin(Margin {
                left: 10,
                right: 0,
                top: 10,
                bottom: 10,
            }))
            .show(ctx, |ui| {
                rail::sidebar(&mut self.state, ui, &mut actions);
            });

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG()))
            .show(ctx, |ui| {
                if let Some(error) = self.state.snapshot.error.clone() {
                    crate::widgets::pad(ui, 28, 8, |ui| {
                        crate::widgets::text(
                            ui,
                            format!("Engine: {error}"),
                            crate::theme::sans(10.0),
                            crate::theme::RED(),
                        );
                    });
                }
                if self.state.page == Page::Live {
                    crate::widgets::pad(ui, 14, 10, |ui| {
                        pages::live::ui(&mut self.state, ui, &mut actions);
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            crate::widgets::pad(ui, 0, 25, |ui| {
                                page_area(ui, |ui| match self.state.page {
                                    Page::Overview => {
                                        pages::overview::ui(&mut self.state, ui, &mut actions)
                                    }
                                    Page::Sessions => {
                                        pages::sessions::ui(&mut self.state, ui, &mut actions)
                                    }
                                    Page::Activity => {
                                        pages::activity::ui(&mut self.state, ui, &mut actions)
                                    }
                                    Page::Agents => {
                                        pages::agents::ui(&mut self.state, ui, &mut actions)
                                    }
                                    Page::Projects => {
                                        pages::projects::ui(&mut self.state, ui, &mut actions)
                                    }
                                    Page::Profiles => {
                                        pages::profiles::ui(&mut self.state, ui, &mut actions)
                                    }
                                    Page::Settings => {
                                        pages::settings::ui(&mut self.state, ui, &mut actions)
                                    }
                                    Page::Live => {}
                                });
                            });
                            ui.add_space(50.0);
                        });
                }
            });

        for action in actions {
            self.state.apply(action);
        }
        if ctx.input(|input| input.focused) {
            self.state.pump_terminal_input(ctx);
        }
        self.state.tick();
        // Terminals repaint on their own clock; ask for the next frame instead of
        // waiting for a mouse move.
        if self.state.page == Page::Live {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        let mut modal_actions: Vec<Action> = Vec::new();
        modals::ui(&mut self.state, ctx, &mut modal_actions);
        for action in modal_actions {
            self.state.apply(action);
        }
        modals::toast(&self.state, ctx);
    }
}

/// `main{max-width:1600px;margin:0 auto;padding:0 28px}`.
fn page_area(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let full = ui.available_width();
    let content = full.min(1600.0);
    let offset = ((full - content) / 2.0).max(0.0);
    ui.add_space(offset);
    let inner_width = (content - 56.0).max(320.0);
    ui.allocate_ui(Vec2::new(inner_width, 0.0), |ui| {
        ui.set_width(inner_width);
        add(ui);
    });
}

fn top_bar(app: &mut AppState, ui: &mut Ui, actions: &mut Vec<Action>) {
    let height = ui.available_height();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(22.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut content;

    if button(ui, "☰", BtnKind::Icon).clicked() {
        actions.push(Action::ToggleSidebar);
    }
    ui.add_space(19.0);
    logo(ui, 29.0);
    ui.add_space(10.0);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        text(ui, "ucal", black(15.0), TEXT());
        text(ui, "UNIVERSAL CLI AGENT LAUNCHER", mono(9.0), DIM());
    });
    ui.add_space(27.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        text(ui, "Workspace", sans(12.0), MUTED());
        text(ui, "/", sans(12.0), DIM());
        text(ui, app.page.breadcrumb(), bold(12.0), TEXT());
    });

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 9.0;
        avatar(ui, "D");
        if button(ui, "♧", BtnKind::Icon).clicked() {
            actions.push(Action::Notifications);
        }
        if search_button(ui).clicked() {
            actions.push(Action::QuickSwitch);
        }
    });
}

fn logo(ui: &mut Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    ui.painter().rect_filled(
        rect,
        cr(9),
        eframe::egui::Color32::from_rgb(0xbf, 0xf4, 0xd5),
    );
    let galley = ui.painter().layout_no_wrap(
        "u".to_owned(),
        black(size * 0.66),
        eframe::egui::Color32::from_rgb(0x10, 0x25, 0x1a),
    );
    let position = rect.center() - galley.size() / 2.0;
    ui.painter().galley(
        position,
        galley,
        eframe::egui::Color32::from_rgb(0x10, 0x25, 0x1a),
    );
}

fn avatar(ui: &mut Ui, initial: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 14.0, AVATAR_BG());
    let galley = ui
        .painter()
        .layout_no_wrap(initial.to_owned(), bold(11.0), AVATAR_TEXT());
    let position = rect.center() - galley.size() / 2.0;
    ui.painter().galley(position, galley, AVATAR_TEXT());
}

/// `.btn` with the `⌕ Search anything` label and inline `Ctrl K` key badge.
fn search_button(ui: &mut Ui) -> Response {
    let key_font = mono(9.0);
    let label = ui
        .painter()
        .layout_no_wrap("⚲  Search anything".to_owned(), sans(12.0), MUTED());
    let key = ui
        .painter()
        .layout_no_wrap("Ctrl K".to_owned(), key_font, DIM());
    let size = Vec2::new(
        label.size().x + key.size().x + 46.0,
        label.size().y.max(key.size().y) + 22.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered();
    ui.painter().rect(
        rect,
        cr(8),
        PANEL(),
        Stroke::new(1.0_f32, if hovered { HOVER_LINE() } else { LINE() }),
        egui::StrokeKind::Inside,
    );
    let color = if hovered { TEXT() } else { MUTED() };
    let label = ui
        .painter()
        .layout_no_wrap("⚲  Search anything".to_owned(), sans(12.0), color);
    ui.painter().galley(
        egui::pos2(rect.left() + 11.0, rect.center().y - label.size().y / 2.0),
        label,
        color,
    );
    let key_rect = egui::Rect::from_min_size(
        egui::pos2(
            rect.right() - 11.0 - key.size().x - 8.0,
            rect.center().y - key.size().y / 2.0 - 3.0,
        ),
        key.size() + Vec2::new(8.0, 6.0),
    );
    ui.painter().rect(
        key_rect,
        cr(4),
        eframe::egui::Color32::TRANSPARENT,
        Stroke::new(1.0_f32, eframe::egui::Color32::from_rgb(0x39, 0x47, 0x54)),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(key_rect.center() - key.size() / 2.0, key, DIM());
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([900.0, 600.0])
            .with_title("UCAL — Universal CLI Agent Launcher"),
        ..Default::default()
    };
    // `UCAL_ENGINE=live` starts real PTY sessions against the local store;
    // anything else (including a failed bootstrap) keeps the prototype data.
    let live = matches!(std::env::var("UCAL_ENGINE").as_deref(), Ok("live"));
    let mut startup_error = None;
    let state = if live {
        match AppState::live() {
            Ok(state) => state,
            Err(error) => {
                startup_error = Some(format!("Live engine unavailable: {error}"));
                AppState::default()
            }
        }
    } else {
        AppState::default()
    };
    eframe::run_native(
        "UCAL",
        options,
        Box::new(move |creation| {
            theme::install_fonts(&creation.egui_ctx);
            let mut app = UcalApp::new(state);
            // The stored preference decides the palette before the first frame.
            theme::set_light(!app.state.settings().theme);
            theme::apply_style(&creation.egui_ctx);
            if let Some(error) = startup_error {
                app.state.notify(error);
            }
            Ok(Box::new(app))
        }),
    )
}
