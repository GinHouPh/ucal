//! Custom window chrome for the undecorated window.
//!
//! The OS frame is gone, so the interface owns what it used to get for free:
//! a draggable title area, double-click to maximise, the window buttons, and
//! resizable edges. Everything here talks to the window through
//! [`egui::ViewportCommand`], so it behaves the same on every platform.

use eframe::egui::{
    self, Align, Context, CursorIcon, Id, Layout, Rect, Sense, Ui, Vec2, ViewportCommand,
};
use egui::ResizeDirection;

/// How thick the invisible resize strips are, in points.
const EDGE: f32 = 5.0;
/// Corners get a little more room than the flat edges.
const CORNER: f32 = 14.0;

/// Two clicks within this window count as a double-click. Wider than egui's
/// built-in 0.3 s so the gesture survives slower input paths.
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(500);

/// Registers `rect` as a draggable, double-clickable title area. Call it before
/// the area's buttons so they stay on top of it in the hit test.
pub fn title_drag(ui: &mut Ui, id: &str, rect: Rect, ctx: &Context) {
    // Click *and* drag: `Sense::click` alone never reports `dragged()`.
    let response = ui.interact(rect, Id::new(id), Sense::click_and_drag());
    if response.dragged() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if response.clicked() {
        // Own the double-click timing: egui's built-in window is 0.3 s between
        // releases, which scripted and slower input can miss.
        let click_id = Id::new((id, "last-click"));
        let now = std::time::Instant::now();
        let last = ctx.memory(|memory| memory.data.get_temp::<std::time::Instant>(click_id));
        if last.is_some_and(|previous| now.duration_since(previous) <= DOUBLE_CLICK) {
            // Consume the pair so a third click starts a new count.
            ctx.memory_mut(|memory| {
                memory.data.insert_temp(
                    click_id,
                    now - DOUBLE_CLICK - std::time::Duration::from_millis(1),
                )
            });
            toggle_maximize(ctx);
        } else {
            ctx.memory_mut(|memory| memory.data.insert_temp(click_id, now));
        }
    }
}

pub fn toggle_maximize(ctx: &egui::Context) {
    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
}

/// Minimise, maximise/restore and close, in right-to-left order.
pub fn window_buttons(ui: &mut Ui, ctx: &Context) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if crate::widgets::button(ui, "✕", crate::widgets::BtnKind::Icon).clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
        if crate::widgets::button(
            ui,
            if maximized { "❐" } else { "▢" },
            crate::widgets::BtnKind::Icon,
        )
        .clicked()
        {
            toggle_maximize(ctx);
        }
        if crate::widgets::button(ui, "—", crate::widgets::BtnKind::Icon).clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
        }
    });
}

/// The strips around the window that resize it. Call once per frame after the
/// panels; each strip is a real widget so it wins the hit test at the very edge.
pub fn resize_edges(ctx: &Context) {
    let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
    if maximized {
        // A maximised window is already as big as it can get, and the strips
        // would sit over screen edges the window does not own.
        return;
    }
    for (direction, rect) in edge_rects(ctx.content_rect()) {
        let id = Id::new(("ucal-resize-edge", direction_name(direction)));
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                ui.set_clip_rect(rect);
                // Allocate at the exact strip rect: the area's own layout and
                // default margin must not nudge the hit box off the edge.
                let response = ui.allocate_rect(rect, Sense::drag());
                if response.dragged() {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
                }
                if response.hovered() {
                    ctx.set_cursor_icon(cursor_for(direction));
                }
            });
    }
}

fn direction_name(direction: ResizeDirection) -> &'static str {
    match direction {
        ResizeDirection::North => "north",
        ResizeDirection::South => "south",
        ResizeDirection::East => "east",
        ResizeDirection::West => "west",
        ResizeDirection::NorthEast => "north-east",
        ResizeDirection::NorthWest => "north-west",
        ResizeDirection::SouthEast => "south-east",
        ResizeDirection::SouthWest => "south-west",
    }
}

fn cursor_for(direction: ResizeDirection) -> CursorIcon {
    match direction {
        ResizeDirection::North => CursorIcon::ResizeNorth,
        ResizeDirection::South => CursorIcon::ResizeSouth,
        ResizeDirection::East => CursorIcon::ResizeEast,
        ResizeDirection::West => CursorIcon::ResizeWest,
        ResizeDirection::NorthEast => CursorIcon::ResizeNorthEast,
        ResizeDirection::NorthWest => CursorIcon::ResizeNorthWest,
        ResizeDirection::SouthEast => CursorIcon::ResizeSouthEast,
        ResizeDirection::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

/// The eight strips, exposed for tests.
pub fn edge_rects(screen: Rect) -> Vec<(ResizeDirection, Rect)> {
    let width = screen.width();
    let height = screen.height();
    vec![
        (
            ResizeDirection::North,
            Rect::from_min_size(screen.left_top(), Vec2::new(width, EDGE)),
        ),
        (
            ResizeDirection::South,
            Rect::from_min_size(
                egui::pos2(screen.left(), screen.bottom() - EDGE),
                Vec2::new(width, EDGE),
            ),
        ),
        (
            ResizeDirection::West,
            Rect::from_min_size(screen.left_top(), Vec2::new(EDGE, height)),
        ),
        (
            ResizeDirection::East,
            Rect::from_min_size(
                egui::pos2(screen.right() - EDGE, screen.top()),
                Vec2::new(EDGE, height),
            ),
        ),
        (
            ResizeDirection::NorthWest,
            Rect::from_min_size(screen.left_top(), Vec2::splat(CORNER)),
        ),
        (
            ResizeDirection::NorthEast,
            Rect::from_min_size(
                egui::pos2(screen.right() - CORNER, screen.top()),
                Vec2::splat(CORNER),
            ),
        ),
        (
            ResizeDirection::SouthWest,
            Rect::from_min_size(
                egui::pos2(screen.left(), screen.bottom() - CORNER),
                Vec2::splat(CORNER),
            ),
        ),
        (
            ResizeDirection::SouthEast,
            Rect::from_min_size(
                egui::pos2(screen.right() - CORNER, screen.bottom() - CORNER),
                Vec2::splat(CORNER),
            ),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eight_strips_cover_the_window_edges_without_gaps() {
        let screen = Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(1000.0, 800.0));
        let strips = edge_rects(screen);
        assert_eq!(strips.len(), 8);
        for (direction, rect) in &strips {
            assert!(
                screen.contains_rect(*rect),
                "{direction:?} strip must sit inside the window: {rect:?}"
            );
        }
        // The north strip spans the full width at the very top.
        let (north, rect) = strips
            .iter()
            .find(|(d, _)| *d == ResizeDirection::North)
            .unwrap();
        assert_eq!(
            (rect.top(), rect.height()),
            (screen.top(), EDGE),
            "{north:?}"
        );
        assert_eq!(rect.width(), screen.width());
        // Corners are deeper than flat edges, so diagonal grabs are easy.
        let corner = strips
            .iter()
            .find(|(d, _)| *d == ResizeDirection::SouthEast)
            .unwrap()
            .1
            .width();
        assert!(corner > EDGE);
    }
}
