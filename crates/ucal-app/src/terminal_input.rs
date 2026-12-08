//! Terminal input layer: turns egui events into the byte stream a PTY expects.
//!
//! Restored from the pre-port application (`HEAD`) and adapted to the seam: the
//! translation is pure, so it is unit-tested without a window, and the caller
//! routes the resulting bytes through `Command::WriteInput` to the focused tile
//! only. Terminal modes (application cursor keys, bracketed paste, mouse
//! reporting) come from the engine grid, never from guesswork.

use crate::engine::{MouseEncoding, MouseMode, TerminalGrid, TerminalModes};
use eframe::egui;

/// What one batch of events means for the terminal.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct InputActions {
    pub bytes: Vec<u8>,
    pub copy_screen: bool,
}

/// Mouse reports produced by one batch of events, plus the state that has to
/// carry over between frames (held buttons, fractional wheel steps).
#[derive(Debug, Default, PartialEq)]
pub struct MouseActions {
    pub reports: Vec<Vec<u8>>,
    pub buttons_down: u8,
    pub wheel_remainder: f32,
    /// Lines to scroll the local view. Only filled when the application has not
    /// asked for mouse reporting, because then the wheel belongs to UCAL and
    /// reveals scrollback instead of being forwarded.
    pub scroll: i32,
}

/// Plain text of the visible screen, trailing blanks removed per row. This is
/// what Ctrl+Shift+C puts on the clipboard.
pub fn screen_text(grid: &TerminalGrid) -> String {
    (0..grid.rows)
        .map(|row| grid.row_text(row))
        .collect::<Vec<_>>()
        .join("\n")
}

fn modifier_number(modifiers: egui::Modifiers) -> u8 {
    1 + u8::from(modifiers.shift) + 2 * u8::from(modifiers.alt) + 4 * u8::from(modifiers.ctrl)
}

fn command_modifier(modifiers: egui::Modifiers) -> bool {
    modifiers.ctrl || modifiers.command || modifiers.mac_cmd
}

fn cursor_sequence(
    final_byte: char,
    modifiers: egui::Modifiers,
    application_cursor: bool,
) -> Vec<u8> {
    let modifier = modifier_number(modifiers);
    if modifier == 1 && application_cursor {
        format!("\x1bO{final_byte}")
    } else if modifier == 1 {
        format!("\x1b[{final_byte}")
    } else {
        format!("\x1b[1;{modifier}{final_byte}")
    }
    .into_bytes()
}

fn function_sequence(final_byte: char, modifiers: egui::Modifiers) -> Vec<u8> {
    let modifier = modifier_number(modifiers);
    if modifier == 1 {
        format!("\x1bO{final_byte}")
    } else {
        format!("\x1b[1;{modifier}{final_byte}")
    }
    .into_bytes()
}

fn tilde_sequence(number: u8, modifiers: egui::Modifiers) -> Vec<u8> {
    let modifier = modifier_number(modifiers);
    if modifier == 1 {
        format!("\x1b[{number}~")
    } else {
        format!("\x1b[{number};{modifier}~")
    }
    .into_bytes()
}

fn control_byte(key: egui::Key) -> Option<u8> {
    use egui::Key;

    let byte = match key {
        Key::A => b'a',
        Key::B => b'b',
        Key::C => b'c',
        Key::D => b'd',
        Key::E => b'e',
        Key::F => b'f',
        Key::G => b'g',
        Key::H => b'h',
        Key::I => b'i',
        Key::J => b'j',
        Key::K => b'k',
        Key::L => b'l',
        Key::M => b'm',
        Key::N => b'n',
        Key::O => b'o',
        Key::P => b'p',
        Key::Q => b'q',
        Key::R => b'r',
        Key::S => b's',
        Key::T => b't',
        Key::U => b'u',
        Key::V => b'v',
        Key::W => b'w',
        Key::X => b'x',
        Key::Y => b'y',
        Key::Z => b'z',
        Key::Space | Key::Num2 => return Some(0),
        Key::Num3 | Key::OpenBracket => return Some(0x1b),
        Key::Num4 | Key::Backslash => return Some(0x1c),
        Key::Num5 | Key::CloseBracket => return Some(0x1d),
        Key::Num6 => return Some(0x1e),
        Key::Num7 | Key::Slash => return Some(0x1f),
        Key::Num8 | Key::Questionmark => return Some(0x7f),
        _ => return None,
    };
    Some(byte & 0x1f)
}

fn is_textual_key(key: egui::Key) -> bool {
    use egui::Key;

    matches!(
        key,
        Key::A
            | Key::B
            | Key::C
            | Key::D
            | Key::E
            | Key::F
            | Key::G
            | Key::H
            | Key::I
            | Key::J
            | Key::K
            | Key::L
            | Key::M
            | Key::N
            | Key::O
            | Key::P
            | Key::Q
            | Key::R
            | Key::S
            | Key::T
            | Key::U
            | Key::V
            | Key::W
            | Key::X
            | Key::Y
            | Key::Z
            | Key::Num0
            | Key::Num1
            | Key::Num2
            | Key::Num3
            | Key::Num4
            | Key::Num5
            | Key::Num6
            | Key::Num7
            | Key::Num8
            | Key::Num9
            | Key::Space
            | Key::Colon
            | Key::Comma
            | Key::Backslash
            | Key::Slash
            | Key::Pipe
            | Key::Questionmark
            | Key::Exclamationmark
            | Key::OpenBracket
            | Key::CloseBracket
            | Key::OpenCurlyBracket
            | Key::CloseCurlyBracket
            | Key::Backtick
            | Key::Minus
            | Key::Period
            | Key::Plus
            | Key::Equals
            | Key::Semicolon
            | Key::Quote
    )
}

/// Bytes for one non-text key, or `None` when the key only produces text.
pub fn key_bytes(
    key: egui::Key,
    modifiers: egui::Modifiers,
    application_cursor: bool,
) -> Option<Vec<u8>> {
    use egui::Key;

    if modifiers.ctrl {
        if let Some(byte) = control_byte(key) {
            let mut bytes = Vec::new();
            if modifiers.alt {
                bytes.push(0x1b);
            }
            bytes.push(byte);
            return Some(bytes);
        }
    }

    let bytes = match key {
        Key::ArrowUp => cursor_sequence('A', modifiers, application_cursor),
        Key::ArrowDown => cursor_sequence('B', modifiers, application_cursor),
        Key::ArrowRight => cursor_sequence('C', modifiers, application_cursor),
        Key::ArrowLeft => cursor_sequence('D', modifiers, application_cursor),
        Key::Home => cursor_sequence('H', modifiers, false),
        Key::End => cursor_sequence('F', modifiers, false),
        Key::Insert => tilde_sequence(2, modifiers),
        Key::Delete => tilde_sequence(3, modifiers),
        Key::PageUp => tilde_sequence(5, modifiers),
        Key::PageDown => tilde_sequence(6, modifiers),
        Key::F1 => function_sequence('P', modifiers),
        Key::F2 => function_sequence('Q', modifiers),
        Key::F3 => function_sequence('R', modifiers),
        Key::F4 => function_sequence('S', modifiers),
        Key::F5 => tilde_sequence(15, modifiers),
        Key::F6 => tilde_sequence(17, modifiers),
        Key::F7 => tilde_sequence(18, modifiers),
        Key::F8 => tilde_sequence(19, modifiers),
        Key::F9 => tilde_sequence(20, modifiers),
        Key::F10 => tilde_sequence(21, modifiers),
        Key::F11 => tilde_sequence(23, modifiers),
        Key::F12 => tilde_sequence(24, modifiers),
        Key::Escape => vec![0x1b],
        Key::Tab if modifiers.shift => {
            if modifier_number(modifiers) == 2 {
                b"\x1b[Z".to_vec()
            } else {
                cursor_sequence('Z', modifiers, false)
            }
        }
        Key::Tab => vec![b'\t'],
        Key::Backspace => vec![0x7f],
        Key::Enter => vec![b'\r'],
        _ => return None,
    };

    let already_encoded = matches!(
        key,
        Key::ArrowUp
            | Key::ArrowDown
            | Key::ArrowLeft
            | Key::ArrowRight
            | Key::Home
            | Key::End
            | Key::Insert
            | Key::Delete
            | Key::PageUp
            | Key::PageDown
            | Key::F1
            | Key::F2
            | Key::F3
            | Key::F4
            | Key::F5
            | Key::F6
            | Key::F7
            | Key::F8
            | Key::F9
            | Key::F10
            | Key::F11
            | Key::F12
            | Key::Tab
    );
    if modifiers.alt && !already_encoded {
        let mut prefixed = vec![0x1b];
        prefixed.extend(bytes);
        Some(prefixed)
    } else {
        Some(bytes)
    }
}

/// Translates a frame's events into stdin bytes, copy requests and mouse state.
pub fn translate(
    events: &[egui::Event],
    modes: TerminalModes,
    current_modifiers: egui::Modifiers,
) -> InputActions {
    let mut actions = InputActions::default();
    let mut suppress_text = false;
    let mut prefix_next_text = false;

    for event in events {
        match event {
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                suppress_text = false;
                prefix_next_text = false;
                let command = command_modifier(*modifiers);
                if *key == egui::Key::Copy || (*key == egui::Key::C && modifiers.shift && command) {
                    actions.copy_screen = true;
                    suppress_text = true;
                } else if *key == egui::Key::Paste || (*key == egui::Key::V && command) {
                    suppress_text = true;
                } else {
                    let is_control_text = modifiers.ctrl && control_byte(*key).is_some();
                    if let Some(bytes) = key_bytes(*key, *modifiers, modes.application_cursor) {
                        actions.bytes.extend(bytes);
                        suppress_text = is_control_text;
                    } else if modifiers.alt && is_textual_key(*key) {
                        prefix_next_text = true;
                    }
                }
            }
            egui::Event::Text(text) => {
                if suppress_text {
                    suppress_text = false;
                    prefix_next_text = false;
                    continue;
                }
                if prefix_next_text {
                    actions.bytes.push(0x1b);
                }
                actions.bytes.extend_from_slice(text.as_bytes());
                prefix_next_text = false;
            }
            // Checklist NFR-10/G3: IME composition arrives only as
            // Event::Ime(Commit) - egui-winit emits no Text companion - so a
            // dropped event is silent data loss for CJK and other IME users.
            // A commit is final text: encode it like typed text. Preedit is
            // deliberately ignored: the composition is local until committed.
            egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                if suppress_text {
                    suppress_text = false;
                }
                if prefix_next_text {
                    actions.bytes.push(0x1b);
                    prefix_next_text = false;
                }
                actions.bytes.extend_from_slice(text.as_bytes());
            }
            egui::Event::Ime(_) => {}
            egui::Event::Paste(text) => {
                suppress_text = false;
                prefix_next_text = false;
                if modes.bracketed_paste {
                    actions.bytes.extend_from_slice(b"\x1b[200~");
                }
                actions.bytes.extend_from_slice(text.as_bytes());
                if modes.bracketed_paste {
                    actions.bytes.extend_from_slice(b"\x1b[201~");
                }
            }
            egui::Event::Copy => {
                suppress_text = false;
                prefix_next_text = false;
                if current_modifiers.ctrl && !current_modifiers.shift && !current_modifiers.mac_cmd
                {
                    actions.bytes.push(0x03);
                } else {
                    actions.copy_screen = true;
                }
            }
            egui::Event::Cut => {
                suppress_text = false;
                prefix_next_text = false;
                if current_modifiers.ctrl && !current_modifiers.mac_cmd {
                    actions.bytes.push(0x18);
                }
            }
            _ => {
                suppress_text = false;
                prefix_next_text = false;
            }
        }
    }

    actions
}

/// Terminal cell (1-based, like every mouse protocol) under `position`.
pub fn cell_coordinates(
    position: egui::Pos2,
    surface: egui::Rect,
    rows: u16,
    cols: u16,
    advance: f32,
    line_height: f32,
    clamp_to_surface: bool,
) -> Option<(u16, u16)> {
    if rows == 0 || cols == 0 || (!clamp_to_surface && !surface.contains(position)) {
        return None;
    }
    let col = ((position.x - surface.min.x) / advance.max(1.0)).floor() as i32;
    let row = ((position.y - surface.min.y) / line_height.max(1.0)).floor() as i32;
    Some((
        col.clamp(0, i32::from(cols) - 1) as u16 + 1,
        row.clamp(0, i32::from(rows) - 1) as u16 + 1,
    ))
}

fn mouse_modifier_bits(modifiers: egui::Modifiers) -> u8 {
    (u8::from(modifiers.shift) * 4)
        | (u8::from(modifiers.alt) * 8)
        | (u8::from(modifiers.ctrl) * 16)
}

/// Encodes one mouse report in the encoding the program asked for.
pub fn encode_mouse_report(
    encoding: MouseEncoding,
    button_code: u8,
    modifiers: egui::Modifiers,
    col: u16,
    row: u16,
    motion: bool,
    release: bool,
) -> Option<Vec<u8>> {
    let code = button_code | mouse_modifier_bits(modifiers) | if motion { 32 } else { 0 };
    match encoding {
        MouseEncoding::Sgr => Some(
            format!(
                "\x1b[<{code};{col};{row}{}",
                if release { 'm' } else { 'M' }
            )
            .into_bytes(),
        ),
        MouseEncoding::Default => {
            let values = [u16::from(code) + 32, col + 32, row + 32];
            if values.iter().any(|value| *value > u8::MAX as u16) {
                return None;
            }
            Some(vec![
                0x1b,
                b'[',
                b'M',
                values[0] as u8,
                values[1] as u8,
                values[2] as u8,
            ])
        }
        MouseEncoding::Utf8 => {
            let mut bytes = b"\x1b[M".to_vec();
            for value in [
                u32::from(code) + 32,
                u32::from(col) + 32,
                u32::from(row) + 32,
            ] {
                let mut encoded = [0; 4];
                bytes
                    .extend_from_slice(char::from_u32(value)?.encode_utf8(&mut encoded).as_bytes());
            }
            Some(bytes)
        }
    }
}

fn pointer_button_code(button: egui::PointerButton) -> Option<(u8, u8)> {
    match button {
        egui::PointerButton::Primary => Some((0, 1 << 0)),
        egui::PointerButton::Middle => Some((1, 1 << 1)),
        egui::PointerButton::Secondary => Some((2, 1 << 2)),
        egui::PointerButton::Extra1 | egui::PointerButton::Extra2 => None,
    }
}

/// Everything the mouse translation needs for one frame.
pub struct MouseInput<'a> {
    pub events: &'a [egui::Event],
    pub surface: egui::Rect,
    pub rows: u16,
    pub cols: u16,
    pub advance: f32,
    pub line_height: f32,
    pub modes: TerminalModes,
    pub current_modifiers: egui::Modifiers,
    pub pointer_position: Option<egui::Pos2>,
    pub buttons_down: u8,
    pub wheel_remainder: f32,
}

/// A wheel delta as whole scroll steps, whatever unit the platform reported.
fn wheel_steps(unit: egui::MouseWheelUnit, delta: egui::Vec2) -> f32 {
    match unit {
        egui::MouseWheelUnit::Point => delta.y / 40.0,
        egui::MouseWheelUnit::Line => delta.y,
        egui::MouseWheelUnit::Page => delta.y * 3.0,
    }
}

/// Mouse reports for a frame. Held-button and wheel state is returned so the
/// caller can carry it into the next frame.
pub fn translate_mouse(input: MouseInput<'_>) -> MouseActions {
    let MouseInput {
        events,
        surface,
        rows,
        cols,
        advance,
        line_height,
        modes,
        current_modifiers,
        pointer_position: initial_pointer,
        buttons_down,
        wheel_remainder,
    } = input;
    let mut actions = MouseActions {
        reports: Vec::new(),
        buttons_down,
        wheel_remainder,
        scroll: 0,
    };
    if modes.mouse == MouseMode::None {
        // The wheel is ours: turn it into scrollback movement over a tile.
        actions.buttons_down = 0;
        for event in events {
            let egui::Event::MouseWheel { unit, delta, .. } = event else {
                continue;
            };
            let over_tile = initial_pointer.is_some_and(|position| {
                cell_coordinates(position, surface, rows, cols, advance, line_height, false)
                    .is_some()
            });
            if !over_tile {
                continue;
            }
            let steps = wheel_steps(*unit, *delta);
            actions.wheel_remainder += steps;
            let whole = actions.wheel_remainder.trunc() as i32;
            actions.wheel_remainder -= whole as f32;
            actions.scroll += whole;
        }
        return actions;
    }

    let mut pointer_position = initial_pointer;
    for event in events {
        match event {
            egui::Event::PointerMoved(position) => {
                pointer_position = Some(*position);
                let Some((col, row)) =
                    cell_coordinates(*position, surface, rows, cols, advance, line_height, false)
                else {
                    continue;
                };
                let send_motion = match modes.mouse {
                    MouseMode::ButtonMotion => actions.buttons_down != 0,
                    MouseMode::AnyMotion => true,
                    MouseMode::None | MouseMode::Press | MouseMode::PressRelease => false,
                };
                if send_motion {
                    let button = (0..3)
                        .find(|index| actions.buttons_down & (1 << index) != 0)
                        .map_or(3, |index| index as u8);
                    if let Some(report) = encode_mouse_report(
                        modes.mouse_encoding,
                        button,
                        current_modifiers,
                        col,
                        row,
                        true,
                        false,
                    ) {
                        actions.reports.push(report);
                    }
                }
            }
            egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                pointer_position = Some(*pos);
                let Some((button_code, button_mask)) = pointer_button_code(*button) else {
                    continue;
                };
                let is_tracked_release = !pressed && actions.buttons_down & button_mask != 0;
                let Some((col, row)) = cell_coordinates(
                    *pos,
                    surface,
                    rows,
                    cols,
                    advance,
                    line_height,
                    is_tracked_release,
                ) else {
                    continue;
                };
                if *pressed {
                    if let Some(report) = encode_mouse_report(
                        modes.mouse_encoding,
                        button_code,
                        *modifiers,
                        col,
                        row,
                        false,
                        false,
                    ) {
                        actions.reports.push(report);
                    }
                    actions.buttons_down |= button_mask;
                } else {
                    if is_tracked_release && modes.mouse != MouseMode::Press {
                        let release_code = if modes.mouse_encoding == MouseEncoding::Sgr {
                            button_code
                        } else {
                            3
                        };
                        if let Some(report) = encode_mouse_report(
                            modes.mouse_encoding,
                            release_code,
                            *modifiers,
                            col,
                            row,
                            false,
                            true,
                        ) {
                            actions.reports.push(report);
                        }
                    }
                    actions.buttons_down &= !button_mask;
                }
            }
            egui::Event::MouseWheel {
                unit,
                delta,
                modifiers,
            } => {
                let Some(position) = pointer_position else {
                    continue;
                };
                let Some((col, row)) =
                    cell_coordinates(position, surface, rows, cols, advance, line_height, false)
                else {
                    continue;
                };
                let steps = wheel_steps(*unit, *delta);
                if !steps.is_finite() {
                    continue;
                }
                actions.wheel_remainder += steps;
                let whole_steps = actions.wheel_remainder.trunc() as i32;
                actions.wheel_remainder -= whole_steps as f32;
                for _ in 0..whole_steps.unsigned_abs() {
                    let wheel_button = if whole_steps > 0 { 64 } else { 65 };
                    if let Some(report) = encode_mouse_report(
                        modes.mouse_encoding,
                        wheel_button,
                        *modifiers,
                        col,
                        row,
                        false,
                        false,
                    ) {
                        actions.reports.push(report);
                    }
                }
            }
            _ => {}
        }
    }

    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};

    fn key_event(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn navigation_modifiers_and_control_bytes_are_encoded() {
        let events = [key_event(Key::ArrowUp, Modifiers::NONE)];
        let plain = translate(&events, TerminalModes::default(), Modifiers::NONE);
        assert_eq!(plain.bytes, b"\x1b[A");

        let application = translate(
            &events,
            TerminalModes {
                application_cursor: true,
                ..TerminalModes::default()
            },
            Modifiers::NONE,
        );
        assert_eq!(application.bytes, b"\x1bOA");

        let text = [Event::Text("é".into())];
        assert_eq!(
            translate(&text, TerminalModes::default(), Modifiers::NONE).bytes,
            "é".as_bytes()
        );

        let ctrl_c = [key_event(Key::C, Modifiers::CTRL)];
        assert_eq!(
            translate(&ctrl_c, TerminalModes::default(), Modifiers::NONE).bytes,
            vec![0x03]
        );
        // Ctrl+Shift+C means copy, not interrupt.
        let ctrl_shift_c = [key_event(Key::C, Modifiers::CTRL | Modifiers::SHIFT)];
        let copy = translate(&ctrl_shift_c, TerminalModes::default(), Modifiers::NONE);
        assert!(copy.copy_screen);
        assert!(copy.bytes.is_empty());
    }

    #[test]
    fn mouse_reports_follow_the_active_protocol() {
        // Checklist NFR-8: mouse reporting only runs when the agent asked
        // for it, and the bytes follow the negotiated encoding.
        let surface = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(800.0, 400.0));
        let click = [egui::Event::PointerButton {
            pos: egui::Pos2::new(55.0, 35.0),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        }];
        let input = |modes: TerminalModes| MouseInput {
            events: &click,
            surface,
            rows: 24,
            cols: 80,
            advance: 10.0,
            line_height: 20.0,
            modes,
            current_modifiers: egui::Modifiers::NONE,
            pointer_position: None,
            buttons_down: 0,
            wheel_remainder: 0.0,
        };
        // No mouse protocol: the click is the app's business, not the PTY's.
        let none = translate_mouse(input(TerminalModes::default()));
        assert!(
            none.reports.is_empty(),
            "a click reported without a protocol: {:?}",
            none.reports
        );
        // Press mode + SGR: a press report at the clicked cell, 1-based.
        let sgr = translate_mouse(input(TerminalModes {
            mouse: MouseMode::Press,
            mouse_encoding: MouseEncoding::Sgr,
            ..TerminalModes::default()
        }));
        assert_eq!(
            sgr.reports,
            vec![b"[<0;6;2M".to_vec()],
            "the SGR press report carries button, 1-based cell: {:?}",
            sgr.reports
        );
        // Default (X10) encoding: byte-encoded, +32 offset.
        let x10 = translate_mouse(input(TerminalModes {
            mouse: MouseMode::Press,
            mouse_encoding: MouseEncoding::Default,
            ..TerminalModes::default()
        }));
        assert_eq!(
            x10.reports,
            vec![vec![0x1b, b'[', b'M', 0x20, 0x26, 0x22]],
            "the X10 report offsets by 32: {:?}",
            x10.reports
        );
    }

    #[test]
    fn ime_commits_reach_the_terminal_as_utf8() {
        // Checklist NFR-10/G3: IME composition commits are the only channel
        // egui delivers composed text through; they must encode to the PTY
        // like typed text.
        let commit = [egui::Event::Ime(egui::ImeEvent::Commit(
            "こんにちは".into(),
        ))];
        assert_eq!(
            translate(&commit, TerminalModes::default(), Modifiers::NONE).bytes,
            "こんにちは".as_bytes()
        );
        // A commit after a control key is not swallowed by the key's
        // text suppression.
        let after_key = [
            key_event(Key::ArrowRight, Modifiers::NONE),
            egui::Event::Ime(egui::ImeEvent::Commit("日本語".into())),
        ];
        assert_eq!(
            translate(&after_key, TerminalModes::default(), Modifiers::NONE).bytes,
            [b"\x1b[C".as_slice(), "日本語".as_bytes()].concat()
        );
        // Preedit is composition-in-progress: nothing is sent.
        let preedit = [egui::Event::Ime(egui::ImeEvent::Preedit("こん".into()))];
        assert!(
            translate(&preedit, TerminalModes::default(), Modifiers::NONE)
                .bytes
                .is_empty(),
            "uncommitted composition leaked to the PTY"
        );
    }

    #[test]
    fn paste_wraps_only_when_bracketed_paste_is_active() {
        let events = [Event::Paste("ls -la".into())];
        let plain = translate(&events, TerminalModes::default(), Modifiers::NONE);
        assert_eq!(plain.bytes, b"ls -la");
        let bracketed = translate(
            &events,
            TerminalModes {
                bracketed_paste: true,
                ..TerminalModes::default()
            },
            Modifiers::NONE,
        );
        assert_eq!(bracketed.bytes, b"\x1b[200~ls -la\x1b[201~");
    }

    #[test]
    fn copy_shortcuts_request_a_screen_copy() {
        let ctrl_shift_c = [
            key_event(Key::C, Modifiers::CTRL | Modifiers::SHIFT),
            Event::Copy,
        ];
        assert!(translate(&ctrl_shift_c, TerminalModes::default(), Modifiers::NONE).copy_screen);
        // A bare Copy event with no modifiers is a selection copy.
        let plain_copy = translate(&[Event::Copy], TerminalModes::default(), Modifiers::NONE);
        assert!(plain_copy.copy_screen);
        // Ctrl+C is an interrupt, not a copy.
        let ctrl_c = translate(&[Event::Copy], TerminalModes::default(), Modifiers::CTRL);
        assert_eq!(ctrl_c.bytes, vec![0x03]);
        assert!(!ctrl_c.copy_screen);
    }

    #[test]
    fn screen_text_keeps_rows_and_trims_blank_tail_cells() {
        let mut grid = TerminalGrid::new(3, 6);
        grid.write_segment(0, 0, "hello", &Default::default());
        grid.write_segment(2, 0, "bye", &Default::default());
        assert_eq!(screen_text(&grid), "hello\n\nbye");
    }

    #[test]
    fn mouse_coordinates_are_one_based_and_clamped() {
        let surface = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(80.0, 48.0));
        assert_eq!(
            cell_coordinates(egui::pos2(8.0, 16.0), surface, 3, 10, 8.0, 16.0, false),
            Some((2, 2))
        );
        // Outside the surface: rejected unless the release has to be clamped.
        assert_eq!(
            cell_coordinates(egui::pos2(-5.0, -5.0), surface, 3, 10, 8.0, 16.0, false),
            None
        );
        assert_eq!(
            cell_coordinates(egui::pos2(-5.0, -5.0), surface, 3, 10, 8.0, 16.0, true),
            Some((1, 1))
        );
    }

    #[test]
    fn mouse_report_encodings_match_the_protocol() {
        assert_eq!(
            encode_mouse_report(MouseEncoding::Sgr, 0, Modifiers::NONE, 5, 3, false, false),
            Some(b"\x1b[<0;5;3M".to_vec())
        );
        assert_eq!(
            encode_mouse_report(MouseEncoding::Sgr, 0, Modifiers::NONE, 5, 3, false, true),
            Some(b"\x1b[<0;5;3m".to_vec())
        );
        assert_eq!(
            encode_mouse_report(
                MouseEncoding::Default,
                0,
                Modifiers::NONE,
                5,
                3,
                false,
                false
            ),
            Some(vec![0x1b, b'[', b'M', 32, 37, 35])
        );
        // Coordinates above the legacy limit cannot be encoded in Default mode.
        assert_eq!(
            encode_mouse_report(
                MouseEncoding::Default,
                0,
                Modifiers::NONE,
                300,
                3,
                false,
                false
            ),
            None
        );
    }

    #[test]
    fn mouse_reports_only_follow_the_requested_mode() {
        let surface = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(80.0, 48.0));
        let click = [
            Event::PointerButton {
                pos: egui::pos2(10.0, 20.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
            Event::PointerButton {
                pos: egui::pos2(10.0, 20.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ];
        let base = |mouse| MouseInput {
            events: &click,
            surface,
            rows: 3,
            cols: 10,
            advance: 8.0,
            line_height: 16.0,
            modes: TerminalModes {
                mouse,
                mouse_encoding: MouseEncoding::Sgr,
                ..TerminalModes::default()
            },
            current_modifiers: Modifiers::NONE,
            pointer_position: Some(egui::pos2(10.0, 20.0)),
            buttons_down: 0,
            wheel_remainder: 0.0,
        };

        let off = translate_mouse(base(MouseMode::None));
        assert!(off.reports.is_empty());
        assert_eq!(off.buttons_down, 0);

        let press_only = translate_mouse(base(MouseMode::Press));
        assert_eq!(press_only.reports.len(), 1, "press only sends no release");

        let press_release = translate_mouse(base(MouseMode::PressRelease));
        assert_eq!(press_release.reports.len(), 2);
        assert_eq!(press_release.reports[1], b"\x1b[<0;2;2m".to_vec());
        assert_eq!(press_release.buttons_down, 0);
    }

    #[test]
    fn the_wheel_scrolls_history_when_the_application_does_not_own_it() {
        let surface = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(80.0, 48.0));
        let wheel = [Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 3.0),
            modifiers: Modifiers::NONE,
        }];
        let at = |position, mouse| MouseInput {
            events: &wheel,
            surface,
            rows: 3,
            cols: 10,
            advance: 8.0,
            line_height: 16.0,
            modes: TerminalModes {
                mouse,
                ..TerminalModes::default()
            },
            current_modifiers: Modifiers::NONE,
            pointer_position: position,
            buttons_down: 0,
            wheel_remainder: 0.0,
        };

        // No mouse reporting: the wheel is UCAL's, and it moves the view three lines.
        let local = translate_mouse(at(Some(egui::pos2(10.0, 20.0)), MouseMode::None));
        assert_eq!(local.scroll, 3);
        assert!(local.reports.is_empty(), "nothing is forwarded: {local:?}");

        // ...but only over the tile the pointer is on.
        let elsewhere = translate_mouse(at(Some(egui::pos2(400.0, 20.0)), MouseMode::None));
        assert_eq!(elsewhere.scroll, 0);
        let no_pointer = translate_mouse(at(None, MouseMode::None));
        assert_eq!(no_pointer.scroll, 0);

        // When the application asked for mouse reporting, the wheel is its event:
        // it must not also scroll the local view.
        let reported = translate_mouse(at(Some(egui::pos2(10.0, 20.0)), MouseMode::Press));
        assert_eq!(reported.scroll, 0);
        assert_eq!(reported.reports.len(), 3, "{reported:?}");
    }

    #[test]
    fn wheel_steps_carry_fractional_remainders() {
        let surface = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(80.0, 48.0));
        let wheel = [Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 60.0),
            modifiers: Modifiers::NONE,
        }];
        let actions = translate_mouse(MouseInput {
            events: &wheel,
            surface,
            rows: 3,
            cols: 10,
            advance: 8.0,
            line_height: 16.0,
            modes: TerminalModes {
                mouse: MouseMode::Press,
                ..TerminalModes::default()
            },
            current_modifiers: Modifiers::NONE,
            pointer_position: Some(egui::pos2(10.0, 20.0)),
            buttons_down: 0,
            wheel_remainder: 0.0,
        });
        assert_eq!(actions.reports.len(), 1, "60/40 points is one whole step");
        assert!((actions.wheel_remainder - 0.5).abs() < 0.001);
        // Default encoding: ESC [ M followed by code+32, col+32, row+32.
        assert_eq!(actions.reports[0], vec![0x1b, b'[', b'M', 96, 34, 34]);
    }
}
