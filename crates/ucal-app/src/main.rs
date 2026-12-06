//! UCAL — native Rust port of `ucal_full_interactive_prototype_v3.html`.
//!
//! This build reproduces the prototype's design schema and mock data exactly;
//! no PTY, storage or agent process is connected yet.

mod actions;
mod app;
mod cards;
mod chrome;
mod collections;
mod engine;
mod live_engine;
mod mock_engine;
mod modal_forms;
mod modals;
mod pages;
mod profile_secrets;
mod rail;
mod sounds;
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
        let mut want_light = !self.state.settings().theme;
        // Screenshot automation, debug builds only (see docs/screens/capture.md):
        // UCAL_SHOT_LIGHT forces the light palette for the docs captures.
        #[cfg(debug_assertions)]
        if std::env::var("UCAL_SHOT_LIGHT").as_deref() == Ok("1") {
            want_light = true;
        }
        if theme::light_mode() != want_light {
            theme::set_light(want_light);
            theme::apply_style(ctx);
        }

        // Screenshot automation, debug builds only: UCAL_SHOT_PAGE pins the
        // page every frame so a capture script does not have to click through
        // the navigation.
        #[cfg(debug_assertions)]
        if let Ok(pinned) = std::env::var("UCAL_SHOT_PAGE") {
            let page = match pinned.as_str() {
                "overview" => Some(Page::Overview),
                "sessions" => Some(Page::Sessions),
                "activity" => Some(Page::Activity),
                "agents" => Some(Page::Agents),
                "projects" => Some(Page::Projects),
                "profiles" => Some(Page::Profiles),
                "settings" => Some(Page::Settings),
                "live" => Some(Page::Live),
                _ => None,
            };
            if let Some(page) = page {
                self.state.page = page;
            }
        }

        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            actions.push(Action::Palette);
        }
        // Ctrl+L: jump to the live canvas of the current project.
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::L)) {
            actions.push(Action::GoLive(self.state.live_project.clone()));
        }
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            // Fullscreen first: Esc leaves the fullscreen live view before it
            // looks at dialogs (there rarely is one open in that mode).
            if self.state.live_fullscreen && self.state.modal.is_none() {
                actions.push(Action::ToggleLiveFullscreen);
            } else {
                actions.push(Action::CloseModal);
            }
        }
        // Dialogs confirm on Enter; the terminal gets Enter only when no dialog
        // is open (the input pump skips that case).
        let palette_open = matches!(self.state.modal, Some(crate::app::Modal::Palette { .. }));
        if self.state.modal.is_some()
            && !palette_open
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            actions.push(Action::ConfirmModal);
        }

        // Paint the whole window first. Panels are opaque, but a gap between two
        // of them would otherwise reveal the platform clear colour, which looks
        // like a black bar on a light palette.
        ctx.layer_painter(egui::LayerId::background())
            .rect_filled(ctx.content_rect(), 0, BG());

        // The rail is added first, so it owns the full window height and the
        // title bar starts just after it.
        let fullscreen_live = self.state.live_fullscreen && self.state.page == Page::Live;
        let rail_width = if self.state.sidebar_collapsed {
            70.0
        } else {
            218.0
        };
        if !fullscreen_live {
            egui::SidePanel::left("ucal-rail")
                .exact_width(rail_width)
                .resizable(false)
                .frame(Frame::new().fill(SIDE_RAIL()).inner_margin(Margin::same(0)))
                .show(ctx, |ui| {
                    rail::sidebar(&mut self.state, ui, &mut actions);
                });

            egui::TopBottomPanel::top("ucal-top")
                .exact_height(34.0)
                .frame(Frame::new().fill(TOP()))
                .show(ctx, |ui| {
                    top_bar(&mut self.state, ui, &mut actions);
                    ui.painter().hline(
                        ui.max_rect().x_range(),
                        ui.max_rect().bottom() - 0.5,
                        Stroke::new(1.0_f32, LINE()),
                    );
                });
        }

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
                if fullscreen_live {
                    // Fullscreen: the focused session's tile owns the whole
                    // window content, edge to edge.
                    pages::live::ui(&mut self.state, ui, &mut actions);
                } else if self.state.page == Page::Live {
                    crate::widgets::pad(ui, 10, 8, |ui| {
                        pages::live::ui(&mut self.state, ui, &mut actions);
                    });
                } else {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            crate::widgets::pad(ui, 0, 18, |ui| {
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
        chrome::resize_edges(ctx);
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
    let ctx = ui.ctx().clone();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    // The whole bar is the title bar: drag it to move the window, double-click
    // it to maximise. Registered first so the widgets below win the hit test.
    chrome::title_drag(ui, "ucal-title-drag", rect, &ctx);
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(Vec2::new(22.0, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut content;

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        // The sidebar folds from the header, where it is easy to find.
        if button(
            ui,
            if app.sidebar_collapsed { "»" } else { "«" },
            BtnKind::Icon,
        )
        .clicked()
        {
            actions.push(Action::ToggleSidebar);
        }
        text(ui, "Workspace", sans(11.0), MUTED());
        text(ui, "/", sans(11.0), DIM());
        text(ui, app.page.breadcrumb(), bold(11.0), TEXT());
    });

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 9.0;
        // Window controls sit in the very corner, then the workspace chrome.
        chrome::window_buttons(ui, &ctx);
        ui.add_space(6.0);
        avatar(ui, "D");
        if button(ui, "♧", BtnKind::Icon).clicked() {
            actions.push(Action::Notifications);
        }
        if search_button(ui).clicked() {
            actions.push(Action::Palette);
        }
    });
}

fn avatar(ui: &mut Ui, initial: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 11.0, AVATAR_BG());
    let galley = ui
        .painter()
        .layout_no_wrap(initial.to_owned(), bold(10.0), AVATAR_TEXT());
    let position = rect.center() - galley.size() / 2.0;
    ui.painter().galley(position, galley, AVATAR_TEXT());
}

/// `.btn` with the `⌕ Search anything` label and inline `Ctrl K` key badge.
fn search_button(ui: &mut Ui) -> Response {
    let key_font = mono(9.0);
    let label = ui
        .painter()
        .layout_no_wrap("⚲  Search anything".to_owned(), sans(11.0), MUTED());
    let key = ui
        .painter()
        .layout_no_wrap("Ctrl K".to_owned(), key_font, DIM());
    let size = Vec2::new(
        label.size().x + key.size().x + 36.0,
        label.size().y.max(key.size().y) + 14.0,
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
        .layout_no_wrap("⚲  Search anything".to_owned(), sans(11.0), color);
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
            // The workspace wants the room it can get: start maximized.
            .with_maximized(true)
            .with_title("UCAL — Universal CLI Agent Launcher")
            // The frame is ours: custom title bar, window buttons and resize
            // edges (see `chrome`).
            .with_decorations(false),
        ..Default::default()
    };
    // The live engine is the default: real PTY sessions against the local
    // store, with no seeded data. `UCAL_ENGINE=prototype` asks for the
    // prototype's mock workspace instead (the design demo).
    let live = !matches!(std::env::var("UCAL_ENGINE").as_deref(), Ok("prototype"));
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
