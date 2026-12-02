//! Cell-accurate terminal surface.
//!
//! Paints a [`TerminalGrid`] into an arbitrary rect using measured monospace
//! metrics, so column alignment survives at every zoom level and tile size.
//! The caller owns layout: it measures first (to tell the engine how many cells
//! fit), then paints. DM Mono has a single weight, so `bold` cells are rendered
//! in their foreground colour without extra weight; the mock transcripts use
//! colour, not weight, for emphasis.

use crate::engine::{TerminalCell, TerminalGrid};
use crate::theme::{self, LIVE_CANVAS};
use eframe::egui::{self, Align2, Color32, Rect, Ui};

/// Cell font size; ~8×16 device pixels at the default scale.
const TERMINAL_FONT: f32 = 10.0;
const MIN_COLUMNS: u16 = 8;
const MIN_ROWS: u16 = 2;

/// Advance width and line height of one cell.
#[derive(Clone, Copy, Debug)]
pub struct CellMetrics {
    pub advance: f32,
    pub line_height: f32,
}

impl CellMetrics {
    pub fn measure(ui: &Ui) -> Self {
        let font = theme::mono(TERMINAL_FONT);
        // Measured from a rendered galley: one API for advance and line height,
        // and it tracks whatever font actually resolved for a glyph.
        let galley = ui.fonts_mut(|fonts| {
            fonts.layout_no_wrap("MMMMMMMM".to_owned(), font.clone(), Color32::WHITE)
        });
        let advance = galley.size().x / 8.0;
        let line_height = galley.size().y * 1.12;
        Self {
            advance: advance.max(1.0),
            line_height: line_height.max(1.0),
        }
    }

    /// Whole cells that fit in `rect`.
    pub fn cells(&self, rect: Rect) -> (u16, u16) {
        let columns = (rect.width() / self.advance).floor();
        let rows = (rect.height() / self.line_height).floor();
        let columns = columns.clamp(0.0, f32::from(u16::MAX)) as u16;
        let rows = rows.clamp(0.0, f32::from(u16::MAX)) as u16;
        (rows.max(MIN_ROWS), columns.max(MIN_COLUMNS))
    }
}

fn cell_color(cell: &TerminalCell, fallback: Color32) -> Color32 {
    match cell.foreground {
        Some([red, green, blue]) => Color32::from_rgb(red, green, blue),
        None => fallback,
    }
}

fn background_color(cell: &TerminalCell) -> Option<Color32> {
    cell.background
        .map(|[red, green, blue]| Color32::from_rgb(red, green, blue))
}

/// Paints `grid` clipped to `rect`, top-left aligned.
pub fn render(ui: &Ui, rect: Rect, grid: &TerminalGrid) {
    let metrics = CellMetrics::measure(ui);
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0, LIVE_CANVAS());

    let rows = grid.rows.min(metrics.cells(rect).0.max(1));
    let cols = grid.cols.min(metrics.cells(rect).1.max(1));
    let font = theme::mono(TERMINAL_FONT);

    // Backgrounds first (cell background, then the cursor block), so text is
    // never overdrawn by a rect. The cursor only exists on the live screen.
    if let Some((row, col)) = grid.cursor.filter(|_| grid.scroll == 0) {
        if row < rows && col < cols {
            let cell = Rect::from_min_size(
                egui::pos2(
                    rect.left() + f32::from(col) * metrics.advance,
                    rect.top() + f32::from(row) * metrics.line_height,
                ),
                egui::vec2(metrics.advance, metrics.line_height),
            );
            painter.rect_filled(cell, 0, theme::TERM_GREEN);
        }
    }

    let mut row = 0;
    while row < rows {
        let mut col = 0;
        let mut run = String::new();
        let mut run_start = 0;
        let mut run_color = theme::TEXT();
        let flush =
            |col: u16, start: u16, text: &mut String, color: Color32, painter: &egui::Painter| {
                if text.is_empty() {
                    return;
                }
                let position = egui::pos2(
                    rect.left() + f32::from(start) * metrics.advance,
                    rect.top() + f32::from(row) * metrics.line_height,
                );
                painter.text(
                    position,
                    Align2::LEFT_TOP,
                    text.as_str(),
                    font.clone(),
                    color,
                );
                text.clear();
                let _ = col;
            };

        while col < cols {
            let Some(cell) = grid.cell(row, col) else {
                break;
            };
            if let Some(background) = background_color(cell) {
                painter.rect_filled(
                    Rect::from_min_size(
                        egui::pos2(
                            rect.left() + f32::from(col) * metrics.advance,
                            rect.top() + f32::from(row) * metrics.line_height,
                        ),
                        egui::vec2(metrics.advance, metrics.line_height),
                    ),
                    0,
                    background,
                );
            }
            let is_cursor = grid.scroll == 0 && grid.cursor == Some((row, col));
            let color = if is_cursor {
                LIVE_CANVAS()
            } else {
                cell_color(cell, theme::TERM_TEXT)
            };
            let glyph = if cell.text.is_empty() {
                " "
            } else {
                cell.text.as_str()
            };
            if color != run_color || run.is_empty() {
                flush(col, run_start, &mut run, run_color, &painter);
                run_start = col;
                run_color = color;
            }
            run.push_str(glyph);
            col += 1;
        }
        flush(cols, run_start, &mut run, run_color, &painter);
        row += 1;
    }

    // Scrolling into history hides the cursor, so say where the view is and how
    // to get back; otherwise the tile looks frozen.
    if grid.scroll > 0 {
        let label = format!(
            "SCROLLBACK {}/{} · type to live",
            grid.scroll, grid.scroll_max
        );
        let galley = painter.layout_no_wrap(label, theme::mono(9.0), theme::TEXT());
        let padding = egui::vec2(7.0, 3.0);
        let size = galley.size() + padding * 2.0;
        // Right-aligned, but never pushed off the left edge of a narrow tile.
        let left = (rect.right() - size.x - 6.0).max(rect.left() + 6.0);
        let chip = Rect::from_min_size(egui::pos2(left, rect.top() + 6.0), size);
        painter.rect_filled(chip, 3, theme::PANEL());
        painter.galley(chip.min + padding, galley, theme::TEXT());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> CellMetrics {
        CellMetrics {
            advance: 8.0,
            line_height: 16.0,
        }
    }

    #[test]
    fn cells_round_down_and_respect_the_minimum() {
        assert_eq!(
            metrics().cells(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(640.0, 320.0)
            )),
            (20, 80)
        );
        assert_eq!(
            metrics().cells(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(4.0, 1.0))),
            (MIN_ROWS, MIN_COLUMNS)
        );
    }

    #[test]
    fn backgrounds_and_colors_round_trip() {
        let cell = TerminalCell {
            text: "x".into(),
            foreground: Some([1, 2, 3]),
            background: Some([4, 5, 6]),
            ..TerminalCell::default()
        };
        assert_eq!(cell_color(&cell, theme::TEXT()), Color32::from_rgb(1, 2, 3));
        assert_eq!(background_color(&cell), Some(Color32::from_rgb(4, 5, 6)));
        assert_eq!(
            cell_color(&TerminalCell::default(), theme::MUTED()),
            theme::MUTED()
        );
    }
}
