// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program that asked for the mouse is sent, as xterm sends it.
//!
//! A program asks for presses and releases (mode 1000), for moves with
//! a button held too (1002), or for every move (1003), and says how
//! the reports are written: xterm's first form, three bytes that cannot
//! name a column past 223; the same with UTF-8 for larger numbers
//! (1005); or SGR's (1006), which every program of today asks for.

use alacritty_terminal::term::TermMode;

use crate::keys::Mods;

/// A button of the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// The left button.
    Left,
    /// The middle button, the wheel's.
    Middle,
    /// The right button.
    Right,
}

/// What the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    /// A button went down.
    Pressed(Button),
    /// A button went up.
    Released(Button),
    /// It moved to another cell, with this button held or none.
    Moved(Option<Button>),
    /// The wheel turned a notch, up (away from the person) or down.
    Wheel {
        /// Up.
        up: bool,
    },
}

/// The report of `did` at the cell `column`, `line` of the screen, both
/// from 0, with `mods` held, for a program whose modes are `mode`;
/// `None` when the program did not ask for it, or the form it asked for
/// cannot name the cell.
pub fn report(
    mode: TermMode,
    did: Did,
    (column, line): (usize, usize),
    mods: Mods,
) -> Option<Vec<u8>> {
    let asked = match did {
        Did::Pressed(_) | Did::Released(_) | Did::Wheel { .. } => {
            mode.intersects(TermMode::MOUSE_MODE)
        }
        Did::Moved(Some(_)) => mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION),
        Did::Moved(None) => mode.contains(TermMode::MOUSE_MOTION),
    };
    if !asked {
        return None;
    }
    let number = |button: Button| match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
    };
    let sgr = mode.contains(TermMode::SGR_MOUSE);
    let button = match did {
        Did::Pressed(button) => number(button),
        // Only SGR's form says which button went up.
        Did::Released(button) => {
            if sgr {
                number(button)
            } else {
                3
            }
        }
        Did::Moved(held) => 32 + held.map_or(3, number),
        Did::Wheel { up } => 64 + u32::from(!up),
    };
    let code =
        button | u32::from(mods.shift) << 2 | u32::from(mods.alt) << 3 | u32::from(mods.ctrl) << 4;
    let (column, line) = (column as u32 + 1, line as u32 + 1);
    if sgr {
        let end = if matches!(did, Did::Released(_)) { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{column};{line}{end}").into_bytes());
    }
    let mut report = b"\x1b[M".to_vec();
    for value in [code, column, line] {
        let value = value + 32;
        if mode.contains(TermMode::UTF8_MOUSE) {
            let mut bytes = [0; 4];
            report.extend(char::from_u32(value)?.encode_utf8(&mut bytes).bytes());
        } else {
            report.push(u8::try_from(value).ok()?);
        }
    }
    Some(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, logo: false };

    #[test]
    fn nothing_is_sent_that_the_program_did_not_ask_for() {
        let pressed = Did::Pressed(Button::Left);
        assert_eq!(report(TermMode::empty(), pressed, (0, 0), NONE), None);
        let clicks = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert!(report(clicks, pressed, (0, 0), NONE).is_some());
        assert_eq!(report(clicks, Did::Moved(Some(Button::Left)), (0, 0), NONE), None);
        let drags = TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE;
        assert!(report(drags, Did::Moved(Some(Button::Left)), (0, 0), NONE).is_some());
        assert_eq!(report(drags, Did::Moved(None), (0, 0), NONE), None);
        let moves = TermMode::MOUSE_MOTION | TermMode::SGR_MOUSE;
        assert!(report(moves, Did::Moved(None), (0, 0), NONE).is_some());
    }

    #[test]
    fn sgr_reports_name_the_button_the_cell_from_one_and_the_release() {
        let mode = TermMode::MOUSE_MOTION | TermMode::SGR_MOUSE;
        let sent = |did, mods| String::from_utf8(report(mode, did, (9, 4), mods).unwrap()).unwrap();
        assert_eq!(sent(Did::Pressed(Button::Left), NONE), "\x1b[<0;10;5M");
        assert_eq!(sent(Did::Released(Button::Right), NONE), "\x1b[<2;10;5m");
        assert_eq!(sent(Did::Moved(Some(Button::Middle)), NONE), "\x1b[<33;10;5M");
        assert_eq!(sent(Did::Moved(None), NONE), "\x1b[<35;10;5M");
        assert_eq!(sent(Did::Wheel { up: true }, NONE), "\x1b[<64;10;5M");
        assert_eq!(sent(Did::Wheel { up: false }, NONE), "\x1b[<65;10;5M");
        let held = Mods { ctrl: true, shift: true, alt: true, logo: false };
        assert_eq!(sent(Did::Pressed(Button::Left), held), "\x1b[<28;10;5M");
    }

    #[test]
    fn the_first_form_is_three_bytes_and_cannot_name_a_far_cell() {
        let mode = TermMode::MOUSE_REPORT_CLICK;
        let pressed = Did::Pressed(Button::Left);
        assert_eq!(report(mode, pressed, (0, 0), NONE).unwrap(), b"\x1b[M\x20\x21\x21");
        assert_eq!(report(mode, Did::Released(Button::Left), (1, 2), NONE).unwrap(), b"\x1b[M#\"#");
        assert_eq!(report(mode, pressed, (222, 0), NONE).unwrap()[4], 255);
        assert_eq!(report(mode, pressed, (223, 0), NONE), None);
        // With UTF-8 a far cell is a character of two bytes.
        let wide = mode | TermMode::UTF8_MOUSE;
        assert_eq!(report(wide, pressed, (223, 0), NONE).unwrap(), "\x1b[M \u{100}!".as_bytes());
    }
}
