//! Modal shell: backdrop, header, scrollable body and footer.

use crate::app::AppState;
use crate::theme::*;
use crate::widgets::{button, hline, text, BtnKind};
use eframe::egui::{self, Align, Frame, Layout, Margin, Order, Stroke, Vec2};

pub fn ui(app: &mut AppState, ctx: &egui::Context, actions: &mut Vec<crate::actions::Action>) {
    // Consume the open-frame marker before anything reads it, so a modal
    // opened by a click does not close itself on that same click.
    let fresh = std::mem::take(&mut app.modal_opened_this_frame);
    let Some(mut modal) = app.modal.take() else {
        return;
    };
    if matches!(modal, crate::app::Modal::Palette { .. }) {
        let closed = palette(app, ctx, &mut modal, actions, fresh);
        app.modal = if closed { None } else { Some(modal) };
        return;
    }
    let screen = ctx.content_rect();
    let width = (screen.width() - 36.0).min(540.0);
    let body_max_height = (screen.height() * 0.9 - 150.0).max(120.0);

    ctx.layer_painter(egui::LayerId::new(
        Order::Middle,
        egui::Id::new("ucal-backdrop"),
    ))
    .rect_filled(screen, 0, BACKDROP());

    let mut close = false;
    let mut confirm = false;

    let area = egui::Area::new(egui::Id::new("ucal-modal"))
        .order(Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(MODAL_BG())
                .stroke(Stroke::new(1.0_f32, MODAL_LINE()))
                .corner_radius(cr(14))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 25],
                    blur: 90,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(0xa0),
                })
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;

                    // .modalhead
                    crate::widgets::pad(ui, 18, 15, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::ZERO;
                                text(ui, "UCAL WORKSPACE", mono(9.0), GREEN());
                                ui.add_space(4.0);
                                text(ui, modal.title().to_string(), bold(15.0), TEXT());
                            });
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                if button(ui, "✕", BtnKind::Icon).clicked() {
                                    close = true;
                                }
                            });
                        });
                    });
                    hline(ui, LINE());

                    // .modalbody
                    crate::widgets::pad(ui, 18, 17, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(body_max_height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                crate::modal_forms::body(app, ui, &mut modal, actions);
                            });
                    });
                    hline(ui, LINE());

                    // .modalfoot
                    crate::widgets::pad(ui, 18, 15, |ui| {
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if button(ui, modal.confirm_label(), BtnKind::Primary).clicked() {
                                    confirm = true;
                                }
                                if button(ui, "Cancel", BtnKind::Ghost).clicked() {
                                    close = true;
                                }
                            });
                        });
                    });
                });
        });

    let clicked_outside = !fresh
        && ctx.input(|input| {
            input
                .pointer
                .any_click()
                .then(|| input.pointer.interact_pos())
                .flatten()
                .is_some_and(|position| !area.response.rect.contains(position))
        });
    if clicked_outside {
        close = true;
    }

    if close {
        app.modal = None;
    } else if confirm {
        app.modal = Some(modal);
        app.apply(crate::actions::Action::ConfirmModal);
    } else {
        app.modal = Some(modal);
    }
}

/// The Ctrl+K command palette: a top-anchored type-to-filter window with
/// keyboard-first navigation (up/down to select, Enter to run, Esc to close).
/// Returns `true` when the palette should close.
fn palette(
    app: &mut AppState,
    ctx: &egui::Context,
    modal: &mut crate::app::Modal,
    actions: &mut Vec<crate::actions::Action>,
    fresh: bool,
) -> bool {
    let crate::app::Modal::Palette { query, selected } = modal else {
        return false;
    };
    let screen = ctx.content_rect();

    ctx.layer_painter(egui::LayerId::new(
        Order::Middle,
        egui::Id::new("ucal-backdrop"),
    ))
    .rect_filled(screen, 0, BACKDROP());

    let entries = crate::modal_forms::palette_entries(app);
    let filtered: Vec<&crate::modal_forms::PaletteEntry> = entries
        .iter()
        .filter(|entry| crate::modal_forms::palette_matches(entry, query))
        .collect();
    if *selected >= filtered.len() {
        *selected = filtered.len().saturating_sub(1);
    }

    let mut run: Option<usize> = None;
    let mut close = false;

    let area = egui::Area::new(egui::Id::new("ucal-palette"))
        .order(Order::Foreground)
        .anchor(egui::Align2::CENTER_TOP, Vec2::new(0.0, 64.0))
        .show(ctx, |ui| {
            Frame::new()
                .fill(MODAL_BG())
                .stroke(Stroke::new(1.0_f32, MODAL_LINE()))
                .corner_radius(cr(12))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 18],
                    blur: 60,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(0xa0),
                })
                .show(ui, |ui| {
                    ui.set_width(480.0);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;

                    crate::widgets::pad(ui, 11, 9, |ui| {
                        let field = egui::TextEdit::singleline(query)
                            .hint_text("Type a command or destination…")
                            .desired_width(f32::INFINITY);
                        let response = ui.add(field);
                        response.request_focus();
                    });
                    hline(ui, LINE());

                    egui::ScrollArea::vertical()
                        .max_height(420.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            for (index, entry) in filtered.iter().enumerate() {
                                let height = 30.0;
                                let (rect, response) = ui.allocate_exact_size(
                                    Vec2::new(ui.available_width(), height),
                                    egui::Sense::click(),
                                );
                                let picked = *selected == index;
                                // Checklist G2: palette rows speak their label.
                                response.widget_info(|| {
                                    eframe::egui::WidgetInfo::selected(
                                        eframe::egui::WidgetType::SelectableLabel,
                                        true,
                                        picked,
                                        entry.label.clone(),
                                    )
                                });
                                let ink = if picked { TEXT() } else { MUTED() };
                                if picked {
                                    ui.painter().rect_filled(rect, 0, PANEL2());
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(
                                            rect.left_top(),
                                            Vec2::new(2.0, height),
                                        ),
                                        0,
                                        GREEN(),
                                    );
                                }
                                let label = ui.painter().layout_no_wrap(
                                    entry.label.clone(),
                                    crate::theme::sans(12.5),
                                    ink,
                                );
                                ui.painter().galley(
                                    egui::pos2(
                                        rect.left() + 12.0,
                                        rect.center().y - label.size().y / 2.0,
                                    ),
                                    label,
                                    ink,
                                );
                                let hint = ui.painter().layout_no_wrap(
                                    entry.hint.to_string(),
                                    crate::theme::mono(8.5),
                                    DIM(),
                                );
                                ui.painter().galley(
                                    egui::pos2(
                                        rect.right() - 12.0 - hint.size().x,
                                        rect.center().y - hint.size().y / 2.0,
                                    ),
                                    hint,
                                    DIM(),
                                );
                                if response.hovered() {
                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if response.clicked() {
                                    run = Some(index);
                                }
                            }
                            if filtered.is_empty() {
                                crate::widgets::pad(ui, 14, 10, |ui| {
                                    text(
                                        ui,
                                        "Nothing matches that query.",
                                        crate::theme::sans(12.0),
                                        MUTED(),
                                    );
                                });
                            }
                        });
                    hline(ui, LINE());

                    crate::widgets::pad(ui, 12, 9, |ui| {
                        text(
                            ui,
                            "\u{2191}\u{2193} select \u{b7} Enter run \u{b7} Esc close",
                            crate::theme::mono(9.0),
                            DIM(),
                        );
                    });
                });
        });

    let clicked_outside = !fresh
        && ctx.input(|input| {
            input
                .pointer
                .any_click()
                .then(|| input.pointer.interact_pos())
                .flatten()
                .is_some_and(|position| !area.response.rect.contains(position))
        });
    if clicked_outside {
        close = true;
    }

    // Keyboard-first: the arrows move the selection, Enter runs it. The global
    // Enter-confirm in `main` skips the palette so it cannot double-fire.
    ctx.input_mut(|input| {
        if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) && !filtered.is_empty() {
            *selected = (*selected + 1) % filtered.len();
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) && !filtered.is_empty() {
            *selected = (*selected + filtered.len() - 1) % filtered.len();
        }
        if input.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
            run = Some(*selected);
        }
    });

    if let Some(index) = run {
        if let Some(entry) = filtered.get(index) {
            actions.push(entry.action.clone());
            close = true;
        }
    }
    close
}

/// `.toast`: bottom-right notice, visible for 2.4 s.
pub fn toast(app: &AppState, ctx: &egui::Context) {
    let Some(toast) = &app.toast else {
        return;
    };
    let age = toast.shown_at.elapsed().as_secs_f32();
    if age > 2.4 {
        return;
    }
    let screen = ctx.content_rect();
    let opacity = if age > 2.1 {
        ((2.4 - age) / 0.3).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut toast_text = toast.message.clone();
    egui::Area::new(egui::Id::new("ucal-toast"))
        .order(Order::Foreground)
        .fixed_pos(egui::pos2(screen.right() - 14.0, screen.bottom() - 40.0))
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .show(ctx, |ui| {
            let alpha = |color: egui::Color32| {
                egui::Color32::from_rgba_unmultiplied(
                    color.r(),
                    color.g(),
                    color.b(),
                    (f32::from(color.a()) * opacity) as u8,
                )
            };
            // Schema v2 `.toast`: panel fill, 1px line2 border, a 3px left
            // edge in the notice's status colour, radius 3.
            let edge = if toast.message.contains("needs you") || toast.message.contains("approval")
            {
                ACCENT()
            } else if toast.message.contains("not available")
                || toast.message.contains("failed")
                || toast.message.contains("Error")
            {
                RED()
            } else {
                GREEN()
            };
            Frame::new()
                .fill(alpha(PANEL()))
                .stroke(Stroke::new(1.0_f32, alpha(LINE2())))
                .corner_radius(cr(3))
                .inner_margin(Margin::symmetric(12, 9))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        // The 3px status edge, drawn as a filled strip.
                        let (rect, _) = ui
                            .allocate_exact_size(egui::Vec2::new(3.0, 26.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 0, alpha(edge));
                        ui.add_space(9.0);
                        text(
                            ui,
                            std::mem::take(&mut toast_text),
                            sans(11.5),
                            alpha(TEXT()),
                        );
                    });
                });
        });
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
}
