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
#[cfg(test)]
mod measurements;
mod mock_engine;
mod modal_forms;
mod modals;
mod pages;
mod profile_secrets;
mod rail;
mod sounds;
mod statusbar;
mod terminal;
mod terminal_input;
mod theme;
mod toasts;
mod vendor_smoke;
mod widgets;

use crate::actions::Action;
use crate::app::{AppState, LayoutMode, Page};
use crate::theme::*;
use crate::widgets::text;
use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, Sense, Stroke, Ui, Vec2};

struct UcalApp {
    state: AppState,
    /// Receiver for toast activations (checklist NFR-8/G1): clicking a
    /// desktop notification brings UCAL back to the foreground.
    toast_focus: std::sync::mpsc::Receiver<()>,
}

impl UcalApp {
    fn new(state: AppState) -> Self {
        Self {
            state,
            toast_focus: toasts::install_focus_requester(),
        }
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

        // A clicked desktop notification asks to be answered by the window
        // itself: restore it if minimized, then take focus (NFR-8/G1).
        while self.toast_focus.try_recv().is_ok() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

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
                "compare" => Some(Page::Compare),
                "settings" => Some(Page::Settings),
                "live" => Some(Page::Live),
                _ => None,
            };
            if let Some(page) = page {
                self.state.page = page;
            }
        }

        // Checklist F11-3: keys a terminal needs (Ctrl+K kill-line, Ctrl+L
        // clear, Esc, `?`) are never stolen while a terminal is focused. The
        // palette trigger, view chords and help only work when no terminal
        // owns the keyboard; fullscreen keeps Esc as its exit (the tile also
        // has a button).
        let typing = self.state.modal.is_some() || self.state.input_target().is_some();
        if !typing {
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
                actions.push(Action::Palette);
            }
            // Ctrl+L: jump to the live canvas of the current project.
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::L)) {
                actions.push(Action::GoLive(self.state.live_project.clone()));
            }
        }
        if !typing {
            if ctx.input(|input| input.key_pressed(egui::Key::G)) {
                self.state.chord_at = Some(std::time::Instant::now());
            } else if let Some(started) = self.state.chord_at {
                if started.elapsed() > std::time::Duration::from_millis(900) {
                    self.state.chord_at = None;
                } else {
                    let target = ctx.input(|input| {
                        [egui::Key::S, egui::Key::C, egui::Key::A, egui::Key::H]
                            .into_iter()
                            .find_map(|key| {
                                input
                                    .key_pressed(key)
                                    .then_some(crate::app::chord_target(key))
                                    .flatten()
                            })
                    });
                    if let Some(page) = target {
                        actions.push(Action::Go(page));
                        self.state.chord_at = None;
                    }
                }
            }
            // `?` (Shift+Slash) opens the shortcut list, like the prototype.
            if ctx.input(|input| {
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Text(text) if text == "?"))
            }) {
                actions.push(Action::Help);
            }
            if ctx.input(|input| input.key_pressed(egui::Key::OpenBracket)) {
                actions.push(Action::FocusPaneStep(-1));
            }
            if ctx.input(|input| input.key_pressed(egui::Key::CloseBracket)) {
                actions.push(Action::FocusPaneStep(1));
            }
            if ctx.input_mut(|input| input.consume_key(egui::Modifiers::ALT, egui::Key::N)) {
                actions.push(Action::LaunchAgent);
            }
        }
        // Esc: exit fullscreen, then close a dialog - but never steal it from
        // a focused terminal (vim, less) unless fullscreen is active, where it
        // is the documented exit alongside the tile's button.
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            match crate::app::route_escape(self.state.live_fullscreen, self.state.modal.is_some()) {
                crate::app::EscapeRoute::ExitFullscreen => {
                    actions.push(Action::ToggleLiveFullscreen)
                }
                crate::app::EscapeRoute::CloseDialog => actions.push(Action::CloseModal),
                crate::app::EscapeRoute::None => {}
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

        // Shell: 46px top bar with the scrollable view tabs, a collapsible
        // and resizable sidebar, a 26px status bar, and a 12px gutter between
        // the sidebar and the content. The fullscreen live view keeps only
        // its tile.
        let fullscreen_live = self.state.live_fullscreen && self.state.page == Page::Live;
        if !fullscreen_live {
            egui::TopBottomPanel::top("ucal-top")
                .exact_height(46.0)
                .frame(Frame::new().fill(TOP()).inner_margin(Margin::same(0)))
                .show(ctx, |ui| {
                    top_bar(&mut self.state, ui, &mut actions);
                    ui.painter().hline(
                        ui.max_rect().x_range(),
                        ui.max_rect().bottom() - 0.5,
                        Stroke::new(1.0_f32, LINE()),
                    );
                });

            if !self.state.sidebar_collapsed {
                egui::SidePanel::left("ucal-rail")
                    .resizable(true)
                    .default_width(262.0)
                    .width_range(180.0..=420.0)
                    .frame(Frame::new().fill(SIDE_RAIL()).inner_margin(Margin {
                        left: 0,
                        right: 0,
                        top: 8,
                        bottom: 12,
                    }))
                    // egui remembers the dragged width in-session; the
                    // default applies on the first frame of a run.
                    .show(ctx, |ui| {
                        rail::sidebar(&mut self.state, ui, &mut actions);
                    });
            }

            egui::TopBottomPanel::bottom("ucal-sbar")
                .exact_height(26.0)
                .frame(Frame::new().fill(SIDE_RAIL()).inner_margin(Margin::same(0)))
                .show(ctx, |ui| {
                    statusbar::status_bar(&mut self.state, ui);
                    ui.painter().hline(
                        ui.max_rect().x_range(),
                        ui.max_rect().top() + 0.5,
                        Stroke::new(1.0_f32, LINE()),
                    );
                });
        }

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG()).inner_margin(Margin {
                left: if self.state.sidebar_collapsed { 0 } else { 12 },
                right: 0,
                top: 0,
                bottom: 0,
            }))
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
                                    Page::Compare => {
                                        pages::compare::ui(&mut self.state, ui, &mut actions)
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
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let ui = &mut content;
    ui.spacing_mut().item_spacing.x = 8.0;
    ui.add_space(12.0);

    // Brand: UCAL + the amber cursor block + the tag (hidden on narrow windows).
    text(ui, "UCAL", semi(16.0), TEXT());
    let (cursor, _) = ui.allocate_exact_size(Vec2::new(8.0, 15.0), Sense::hover());
    ui.painter().rect_filled(cursor, cr(1), ACCENT());
    if ui.available_width() > 980.0 {
        text(ui, "Universal CLI Agent Launcher", sans(10.5), DIM());
    }

    // View tabs: every page is a tab; the strip scrolls horizontally when the
    // window is narrow, so nothing hides behind an overflow menu. The four
    // `g`-chord views carry their hints.
    ui.add_space(6.0);
    let tabs: [(Page, &str, &str, Option<&str>); 9] = [
        (Page::Live, "\u{25A6}", "Sessions", Some("g s")),
        (Page::Compare, "\u{21C4}", "Compare", Some("g c")),
        (Page::Agents, "\u{25C7}", "Agents", Some("g a")),
        (Page::Activity, "\u{25F7}", "History", Some("g h")),
        (Page::Overview, "\u{25EB}", "Overview", None),
        (Page::Sessions, "\u{25A6}", "All sessions", None),
        (Page::Projects, "\u{25AF}", "Projects", None),
        (Page::Profiles, "\u{25C8}", "Profiles", None),
        (Page::Settings, "\u{2699}", "Settings", None),
    ];
    // Reserve room for the right-hand cluster (window buttons, toggles, the
    // layout switcher and the palette trigger) so the strip takes the rest.
    let reserved = 490.0;
    let strip_width = (ui.available_width() - reserved).max(120.0);
    ui.allocate_ui(egui::Vec2::new(strip_width, height), |ui| {
        egui::ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for (page, glyph, label, hint) in tabs {
                    let active = app.page == page;
                    let tab_rect = tab_button(ui, glyph, label, hint.unwrap_or(""), active);
                    let tab =
                        ui.interact(tab_rect, egui::Id::new(("ucal-tab", label)), Sense::click());
                    tab.widget_info(|| {
                        eframe::egui::WidgetInfo::selected(
                            eframe::egui::WidgetType::SelectableLabel,
                            true,
                            active,
                            format!("{label} {}", hint.unwrap_or("")),
                        )
                    });
                    if tab.clicked() {
                        actions.push(Action::Go(page));
                    }
                }
            });
    });

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        chrome::window_buttons(ui, &ctx);
        ui.add_space(4.0);
        // Sidebar collapse toggle.
        if icon_button_named(
            ui,
            if app.sidebar_collapsed {
                "\u{00BB}"
            } else {
                "\u{00AB}"
            },
            if app.sidebar_collapsed {
                "Expand the sidebar"
            } else {
                "Collapse the sidebar"
            },
            false,
        ) {
            actions.push(Action::ToggleSidebar);
        }
        // Theme toggle.
        if icon_button_named(
            ui,
            if theme::light_mode() {
                "\u{263E}"
            } else {
                "\u{263C}"
            },
            if theme::light_mode() {
                "Switch to the dark theme"
            } else {
                "Switch to the light theme"
            },
            false,
        ) {
            actions.push(Action::ToggleSetting("theme".into()));
        }
        // Notifications bell.
        if icon_button_named(ui, "\u{266B}", "Notification settings", false) {
            actions.push(Action::Notifications);
        }
        // Inspector toggle (i).
        // Broadcast: the bar lives on the Sessions grid.
        if icon_button_named(
            ui,
            "\u{21C9}",
            "Go to the live sessions grid",
            app.page == Page::Live,
        ) {
            actions.push(Action::Go(Page::Live));
        }
        // Layout switcher: 1 / 2 / W / 4.
        let seg: [(LayoutMode, &str); 4] = [
            (LayoutMode::Focus, "1"),
            (LayoutMode::SplitV, "2"),
            (LayoutMode::Wide, "W"),
            (LayoutMode::Grid4, "4"),
        ];
        for (mode, label) in seg {
            let on = app.layout_mode == mode;
            let (_, response) = ui.allocate_exact_size(Vec2::new(24.0, 22.0), Sense::click());
            response.widget_info(|| {
                eframe::egui::WidgetInfo::labeled(
                    eframe::egui::WidgetType::Button,
                    true,
                    format!("Layout: {}", mode.label()),
                )
            });
            let rect = response.rect;
            if on {
                ui.painter().rect_filled(rect, cr(3), PANEL2());
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(
                        egui::pos2(rect.left(), rect.bottom() - 2.0),
                        egui::pos2(rect.right(), rect.bottom()),
                    ),
                    0,
                    ACCENT(),
                );
            } else if response.hovered() {
                ui.painter().rect_filled(rect, cr(3), PANEL2());
            }
            let color = if on { ACCENT() } else { DIM() };
            let galley = ui
                .painter()
                .layout_no_wrap(label.to_owned(), mono(10.0), color);
            ui.painter()
                .galley(rect.center() - galley.size() / 2.0, galley, color);
            if response.clicked() {
                if app.page != Page::Live {
                    actions.push(Action::Go(Page::Live));
                }
                actions.push(Action::SetLayout(mode));
            }
        }
        ui.add_space(6.0);
        // Command palette trigger (Ctrl+K).
        if palette_trigger(ui) {
            actions.push(Action::Palette);
        }
    });
}

/// One `.tab`: glyph + label + kbd hint, active = panel fill + amber
/// underline. Returns the rect the click is registered on.
fn tab_button(
    ui: &mut Ui,
    glyph: &str,
    label: &str,
    hint: &str,
    active: bool,
) -> eframe::egui::Rect {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), sans(12.0), TEXT());
    let glyph_galley = ui
        .painter()
        .layout_no_wrap(glyph.to_owned(), sans(12.0), TEXT());
    let hint_galley = ui
        .painter()
        .layout_no_wrap(hint.to_owned(), mono(9.0), DIM());
    let width = glyph_galley.size().x + 7.0 + galley.size().x + 7.0 + hint_galley.size().x + 20.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 30.0), Sense::hover());
    if active {
        ui.painter().rect_filled(rect, cr(3), PANEL2());
        ui.painter().rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rect.left() + 8.0, rect.bottom() - 2.0),
                egui::pos2(rect.right() - 8.0, rect.bottom()),
            ),
            0,
            ACCENT(),
        );
    } else if ui
        .interact(
            rect,
            egui::Id::new(("ucal-tab-hover", label)),
            Sense::hover(),
        )
        .hovered()
    {
        ui.painter().rect_filled(rect, cr(3), PANEL());
    }
    let color = if active { TEXT() } else { MUTED() };
    let mut x = rect.left() + 10.0;
    for (galley, paint_color) in [(glyph_galley, color), (galley, color), (hint_galley, DIM())] {
        let advance = galley.size().x + 7.0;
        ui.painter().galley(
            egui::pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            paint_color,
        );
        x += advance;
    }
    rect
}

/// `.ib`: bare icon button with hover fill.
/// Checklist G2: hand-painted controls carry their name into the
/// accessibility tree; a bare glyph is meaningless to a screen reader.
fn icon_button_named(ui: &mut Ui, glyph: &str, name: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::click());
    response.widget_info(|| {
        eframe::egui::WidgetInfo::labeled(eframe::egui::WidgetType::Button, true, name.to_owned())
    });
    if on || response.hovered() {
        ui.painter().rect_filled(rect, cr(3), PANEL2());
    }
    let color = if on {
        ACCENT()
    } else if response.hovered() {
        TEXT()
    } else {
        DIM()
    };
    let galley = ui
        .painter()
        .layout_no_wrap(glyph.to_owned(), sans(12.0), color);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, color);
    response.clicked()
}

/// `.cmdk`: the "Launch or switch" trigger with its Ctrl K badge.
fn palette_trigger(ui: &mut Ui) -> bool {
    let label =
        ui.painter()
            .layout_no_wrap("\u{2315}  Launch or switch".to_owned(), sans(11.0), DIM());
    let key = ui
        .painter()
        .layout_no_wrap("Ctrl K".to_owned(), mono(9.0), DIM());
    let size = Vec2::new(
        label.size().x + key.size().x + 34.0,
        label.size().y.max(key.size().y) + 12.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        eframe::egui::WidgetInfo::labeled(
            eframe::egui::WidgetType::Button,
            true,
            "Launch or switch (Ctrl+K)",
        )
    });
    ui.painter().rect(
        rect,
        cr(3),
        BG(),
        Stroke::new(1.0_f32, if response.hovered() { MUTED() } else { LINE() }),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 10.0, rect.center().y - label.size().y / 2.0),
        label,
        if response.hovered() { TEXT() } else { DIM() },
    );
    let key_rect = egui::Rect::from_min_size(
        egui::pos2(
            rect.right() - key.size().x - 16.0,
            rect.center().y - key.size().y / 2.0 - 2.0,
        ),
        key.size() + Vec2::new(8.0, 5.0),
    );
    ui.painter().rect(
        key_rect,
        cr(3),
        Color32::TRANSPARENT,
        Stroke::new(1.0_f32, LINE()),
        egui::StrokeKind::Inside,
    );
    ui.painter()
        .galley(key_rect.center() - key.size() / 2.0, key, DIM());
    response.clicked()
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

#[cfg(test)]
mod release_tests {
    /// The crates' version must match the newest CHANGELOG entry: releases are
    /// tagged and packaged from the repo, so a lag here ships an app whose own
    /// About/footer shows the previous release (v0.6.5 shipped as 0.6.4).
    #[test]
    fn the_crate_version_matches_the_newest_changelog_entry() {
        let changelog = include_str!("../../../CHANGELOG.md");
        let version = env!("CARGO_PKG_VERSION");
        let expected = format!("## {} - ", version);
        assert!(
            changelog.contains(&expected),
            "CHANGELOG's newest entry is not {}: bump the crate version and the CHANGELOG together before tagging",
            version
        );
    }
}
