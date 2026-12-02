//! Modal shell: backdrop, header, scrollable body and footer.

use crate::app::AppState;
use crate::theme::*;
use crate::widgets::{button, hline, text, BtnKind};
use eframe::egui::{self, Align, Frame, Layout, Margin, Order, Stroke, Vec2};

pub fn ui(app: &mut AppState, ctx: &egui::Context, actions: &mut Vec<crate::actions::Action>) {
    let Some(mut modal) = app.modal.take() else {
        return;
    };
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

    let clicked_outside = ctx.input(|input| {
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
        .fixed_pos(egui::pos2(screen.right() - 22.0, screen.bottom() - 20.0))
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
            Frame::new()
                .fill(alpha(TOAST_BG()))
                .stroke(Stroke::new(1.0_f32, alpha(TOAST_LINE())))
                .corner_radius(cr(9))
                .inner_margin(Margin::symmetric(14, 11))
                .show(ui, |ui| {
                    text(
                        ui,
                        std::mem::take(&mut toast_text),
                        sans(10.0),
                        alpha(TOAST_TEXT()),
                    );
                });
        });
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
}
