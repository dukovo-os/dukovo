// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a key press does: one of the terminal's own actions, or bytes
//! for the program in the tab (ADR 0863).
//!
//! The terminal's own keys are Windows Terminal's, and come first: a
//! program in a tab never gets them. Every other key is sent as xterm
//! sends it, which is what `TERM=xterm-256color` promises the program:
//! the text the key types, with ESC before it when Alt is held, and
//! xterm's sequences for the keys that type nothing.
//!
//! A key is known three ways. Its keysym is what the layout makes of
//! it with the modifiers held; a letter of the terminal's own keys is
//! found by the key's Latin letter instead, so that Ctrl+Shift+T is
//! the same key on a Greek layout; and the digits of Ctrl+Alt+1 to 9
//! by the key's place on the keyboard, since a French layout types
//! `&` there.

use xkbcommon::xkb::keysyms as sym;

/// The modifiers held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    /// Ctrl.
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
    /// Alt.
    pub alt: bool,
    /// The Super key, which is windowd's: a key held with it does
    /// nothing here.
    pub logo: bool,
}

impl Mods {
    /// The number xterm names the modifiers by in a sequence, when any
    /// is held: one more than Shift 1, Alt 2 and Ctrl 4 together.
    fn number(self) -> Option<u8> {
        let held = u8::from(self.shift) | u8::from(self.alt) << 1 | u8::from(self.ctrl) << 2;
        (held != 0).then_some(held + 1)
    }
}

/// A key press.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Press<'a> {
    /// The key's keysym with the modifiers held.
    pub sym: u32,
    /// The key's place on the keyboard: its number in the input
    /// layer's events (radix-input(2)), as Linux numbers keys.
    pub code: u32,
    /// The lowercase Latin letter the key types in a layout of the
    /// keyboard, if it types one in any.
    pub latin: Option<char>,
    /// The text the key types with the modifiers held, a control
    /// character with Ctrl; empty for a key that types nothing.
    pub text: &'a str,
    /// The modifiers held.
    pub mods: Mods,
}

/// What of the tab's state decides what a key does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tab {
    /// The program asked for the cursor keys' application mode
    /// (DECCKM).
    pub app_cursor: bool,
    /// The program asked for the keypad's application mode (DECKPAM).
    pub app_keypad: bool,
    /// Text is selected.
    pub selected: bool,
}

/// One of the terminal's own actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A new tab, after the last.
    NewTab,
    /// Close the tab in front.
    CloseTab,
    /// A new window.
    NewWindow,
    /// The next tab to the front, the first after the last.
    NextTab,
    /// The tab before to the front, the last before the first.
    TabBefore,
    /// The tab at this place to the front: 0 to 7, and 8 for the last.
    TabAt(usize),
    /// Move the tab in front a place towards the first.
    MoveTabEarlier,
    /// Move the tab in front a place towards the last.
    MoveTabLater,
    /// Copy what is selected.
    Copy,
    /// Paste the clipboard.
    Paste,
    /// Show a page further back.
    PageBack,
    /// Show a page further on.
    PageOn,
    /// Show the first line kept.
    ToFirst,
    /// Show the end.
    ToEnd,
    /// Larger text.
    Larger,
    /// Smaller text.
    Smaller,
    /// Text at the size it starts with.
    OwnSize,
}

/// What a key press does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// One of the terminal's own actions.
    Does(Action),
    /// The program in the tab gets these bytes.
    Types(Vec<u8>),
    /// Nothing: a modifier alone, or a key held with Super.
    Nothing,
}

/// The first of the digit keys above the letters, `1`, in the input
/// layer's numbering (radix-input(2)'s `KEY_1`): `2` to `9` follow it.
const KEY_1: u32 = 2;

const ESC: u8 = 0x1b;

/// The terminal's own action for `press`, if it is one of its keys.
fn own(press: &Press<'_>, tab: Tab) -> Option<Action> {
    let Mods { ctrl, shift, alt, .. } = press.mods;
    let only_ctrl = ctrl && !shift && !alt;
    let ctrl_shift = ctrl && shift && !alt;
    let only_shift = shift && !ctrl && !alt;
    if ctrl && alt && !shift && (KEY_1..KEY_1 + 9).contains(&press.code) {
        return Some(Action::TabAt((press.code - KEY_1) as usize));
    }
    let by_key = match press.sym {
        sym::KEY_Tab | sym::KEY_ISO_Left_Tab if ctrl_shift => Some(Action::TabBefore),
        sym::KEY_Tab if only_ctrl => Some(Action::NextTab),
        sym::KEY_Page_Up | sym::KEY_KP_Page_Up if ctrl_shift => Some(Action::MoveTabEarlier),
        sym::KEY_Page_Down | sym::KEY_KP_Page_Down if ctrl_shift => Some(Action::MoveTabLater),
        sym::KEY_Page_Up | sym::KEY_KP_Page_Up if only_shift => Some(Action::PageBack),
        sym::KEY_Page_Down | sym::KEY_KP_Page_Down if only_shift => Some(Action::PageOn),
        sym::KEY_Home | sym::KEY_KP_Home if ctrl_shift => Some(Action::ToFirst),
        sym::KEY_End | sym::KEY_KP_End if ctrl_shift => Some(Action::ToEnd),
        sym::KEY_Insert | sym::KEY_KP_Insert if only_shift => Some(Action::Paste),
        sym::KEY_Insert | sym::KEY_KP_Insert if only_ctrl => Some(Action::Copy),
        // A key of its own on some keyboards, which the desktop presses
        // where the person picks one of their copies.
        sym::KEY_XF86Paste => Some(Action::Paste),
        // Ctrl with `+` is Ctrl+Shift+`=` on the layouts that have
        // `+` over `=`, so Shift is not asked about.
        sym::KEY_plus | sym::KEY_equal | sym::KEY_KP_Add if ctrl && !alt => Some(Action::Larger),
        sym::KEY_minus | sym::KEY_KP_Subtract if only_ctrl => Some(Action::Smaller),
        sym::KEY_0 | sym::KEY_KP_0 if only_ctrl => Some(Action::OwnSize),
        _ => None,
    };
    if by_key.is_some() {
        return by_key;
    }
    match press.latin? {
        't' if ctrl_shift => Some(Action::NewTab),
        'w' if ctrl_shift => Some(Action::CloseTab),
        'n' if ctrl_shift => Some(Action::NewWindow),
        'c' if ctrl_shift => Some(Action::Copy),
        'v' if ctrl_shift || only_ctrl => Some(Action::Paste),
        // With nothing selected Ctrl+C is the program's, which it
        // interrupts.
        'c' if only_ctrl && tab.selected => Some(Action::Copy),
        _ => None,
    }
}

/// A key that types nothing, as xterm sends it.
#[derive(Clone, Copy)]
enum Named {
    /// `ESC [ letter`, or `ESC O letter` in the cursor keys'
    /// application mode: the arrows, Home and End.
    Cursor(u8),
    /// `ESC O letter`: F1 to F4.
    Function(u8),
    /// `ESC [ number ~`: the editing keys, and F5 and up.
    Numbered(u8),
}

/// The key of `sym` that types nothing, if xterm has a sequence for
/// it. The keypad's keys with Num Lock off are the keys they are
/// marked as.
fn named(sym: u32) -> Option<Named> {
    Some(match sym {
        sym::KEY_Up | sym::KEY_KP_Up => Named::Cursor(b'A'),
        sym::KEY_Down | sym::KEY_KP_Down => Named::Cursor(b'B'),
        sym::KEY_Right | sym::KEY_KP_Right => Named::Cursor(b'C'),
        sym::KEY_Left | sym::KEY_KP_Left => Named::Cursor(b'D'),
        sym::KEY_Home | sym::KEY_KP_Home => Named::Cursor(b'H'),
        sym::KEY_End | sym::KEY_KP_End => Named::Cursor(b'F'),
        sym::KEY_KP_Begin => Named::Cursor(b'E'),
        sym::KEY_F1 | sym::KEY_KP_F1 => Named::Function(b'P'),
        sym::KEY_F2 | sym::KEY_KP_F2 => Named::Function(b'Q'),
        sym::KEY_F3 | sym::KEY_KP_F3 => Named::Function(b'R'),
        sym::KEY_F4 | sym::KEY_KP_F4 => Named::Function(b'S'),
        sym::KEY_Insert | sym::KEY_KP_Insert => Named::Numbered(2),
        sym::KEY_Delete | sym::KEY_KP_Delete => Named::Numbered(3),
        sym::KEY_Page_Up | sym::KEY_KP_Page_Up => Named::Numbered(5),
        sym::KEY_Page_Down | sym::KEY_KP_Page_Down => Named::Numbered(6),
        sym::KEY_F5 => Named::Numbered(15),
        sym::KEY_F6 => Named::Numbered(17),
        sym::KEY_F7 => Named::Numbered(18),
        sym::KEY_F8 => Named::Numbered(19),
        sym::KEY_F9 => Named::Numbered(20),
        sym::KEY_F10 => Named::Numbered(21),
        sym::KEY_F11 => Named::Numbered(23),
        sym::KEY_F12 => Named::Numbered(24),
        _ => return None,
    })
}

/// The sequence of `key` with `mods` held.
fn sequence(key: Named, mods: Mods, app_cursor: bool) -> Vec<u8> {
    match (key, mods.number()) {
        (Named::Cursor(letter), None) if app_cursor => vec![ESC, b'O', letter],
        (Named::Cursor(letter), None) => vec![ESC, b'[', letter],
        (Named::Function(letter), None) => vec![ESC, b'O', letter],
        (Named::Cursor(letter) | Named::Function(letter), Some(held)) => {
            format!("\x1b[1;{held}{}", char::from(letter)).into_bytes()
        }
        (Named::Numbered(number), None) => format!("\x1b[{number}~").into_bytes(),
        (Named::Numbered(number), Some(held)) => format!("\x1b[{number};{held}~").into_bytes(),
    }
}

/// The bytes a program gets for `press`: empty for a key that sends
/// nothing.
fn typed(press: &Press<'_>, tab: Tab) -> Vec<u8> {
    let Mods { ctrl, shift, alt, .. } = press.mods;
    let with_alt = |bytes: &[u8]| {
        let mut sent = Vec::with_capacity(bytes.len() + 1);
        if alt {
            sent.push(ESC);
        }
        sent.extend_from_slice(bytes);
        sent
    };
    match press.sym {
        sym::KEY_Return => with_alt(b"\r"),
        sym::KEY_KP_Enter if tab.app_keypad => vec![ESC, b'O', b'M'],
        sym::KEY_KP_Enter => with_alt(b"\r"),
        // Backspace is DEL, and with Ctrl the backspace character,
        // as xterm has them.
        sym::KEY_BackSpace if ctrl => with_alt(&[0x08]),
        sym::KEY_BackSpace => with_alt(&[0x7f]),
        sym::KEY_ISO_Left_Tab => vec![ESC, b'[', b'Z'],
        sym::KEY_Tab if shift => vec![ESC, b'[', b'Z'],
        sym::KEY_Tab => with_alt(b"\t"),
        sym::KEY_Escape => with_alt(&[ESC]),
        // The layout gives Delete a text too, the DEL character, which
        // is Backspace's here: a key xterm has a sequence for sends
        // the sequence. A keypad key that types a digit is none of them.
        _ => match named(press.sym) {
            Some(key) => sequence(key, press.mods, tab.app_cursor),
            // A key that types nothing sends nothing, with Alt too.
            None if press.text.is_empty() => Vec::new(),
            None => with_alt(press.text.as_bytes()),
        },
    }
}

/// The serial to tell the window server of, for a key of the symbol
/// `sym` whose press goes to the program in a tab: that of an Enter's
/// own key event. `serial` is none for a repeat, and nothing else a
/// tab is sent has one.
pub fn enter(sym: u32, serial: Option<u32>) -> Option<u32> {
    serial.filter(|_| matches!(sym, sym::KEY_Return | sym::KEY_KP_Enter))
}

/// What `press` does in a tab in the state `tab`.
pub fn pressed(press: &Press<'_>, tab: Tab) -> Pressed {
    if press.mods.logo {
        return Pressed::Nothing;
    }
    if let Some(action) = own(press, tab) {
        return Pressed::Does(action);
    }
    let bytes = typed(press, tab);
    if bytes.is_empty() { Pressed::Nothing } else { Pressed::Types(bytes) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_enter_s_own_key_event_is_told_to_the_window_server() {
        assert_eq!(enter(sym::KEY_Return, Some(7)), Some(7));
        assert_eq!(enter(sym::KEY_KP_Enter, Some(7)), Some(7));
        // A repeat has no event of its own.
        assert_eq!(enter(sym::KEY_Return, None), None);
        for other in [sym::KEY_Tab, sym::KEY_space, sym::KEY_j, sym::KEY_m] {
            assert_eq!(enter(other, Some(7)), None, "{other:#x}");
        }
    }

    const CTRL: Mods = Mods { ctrl: true, shift: false, alt: false, logo: false };
    const SHIFT: Mods = Mods { ctrl: false, shift: true, alt: false, logo: false };
    const ALT: Mods = Mods { ctrl: false, shift: false, alt: true, logo: false };
    const CTRL_SHIFT: Mods = Mods { shift: true, ..CTRL };
    const CTRL_ALT: Mods = Mods { alt: true, ..CTRL };
    const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, logo: false };

    fn key(sym: u32, mods: Mods) -> Press<'static> {
        Press { sym, mods, ..Press::default() }
    }

    fn letter(latin: char, text: &'static str, mods: Mods) -> Press<'static> {
        Press { sym: u32::from(latin), latin: Some(latin), text, mods, ..Press::default() }
    }

    fn does(press: &Press<'_>) -> Pressed {
        pressed(press, Tab::default())
    }

    fn types(bytes: &[u8]) -> Pressed {
        Pressed::Types(bytes.to_vec())
    }

    #[test]
    fn the_terminals_own_keys_are_windows_terminals() {
        let own = [
            (letter('t', "\x14", CTRL_SHIFT), Action::NewTab),
            (letter('w', "\x17", CTRL_SHIFT), Action::CloseTab),
            (letter('n', "\x0e", CTRL_SHIFT), Action::NewWindow),
            (letter('c', "\x03", CTRL_SHIFT), Action::Copy),
            (letter('v', "\x16", CTRL_SHIFT), Action::Paste),
            (letter('v', "\x16", CTRL), Action::Paste),
            (key(sym::KEY_Tab, CTRL), Action::NextTab),
            (key(sym::KEY_ISO_Left_Tab, CTRL_SHIFT), Action::TabBefore),
            (key(sym::KEY_Tab, CTRL_SHIFT), Action::TabBefore),
            (key(sym::KEY_Page_Up, CTRL_SHIFT), Action::MoveTabEarlier),
            (key(sym::KEY_Page_Down, CTRL_SHIFT), Action::MoveTabLater),
            (key(sym::KEY_Page_Up, SHIFT), Action::PageBack),
            (key(sym::KEY_Page_Down, SHIFT), Action::PageOn),
            (key(sym::KEY_Home, CTRL_SHIFT), Action::ToFirst),
            (key(sym::KEY_End, CTRL_SHIFT), Action::ToEnd),
            (key(sym::KEY_Insert, SHIFT), Action::Paste),
            (key(sym::KEY_Insert, CTRL), Action::Copy),
            (key(sym::KEY_XF86Paste, NONE), Action::Paste),
            (key(sym::KEY_plus, CTRL_SHIFT), Action::Larger),
            (key(sym::KEY_equal, CTRL), Action::Larger),
            (key(sym::KEY_KP_Add, CTRL), Action::Larger),
            (key(sym::KEY_minus, CTRL), Action::Smaller),
            (key(sym::KEY_0, CTRL), Action::OwnSize),
        ];
        for (press, action) in own {
            assert_eq!(does(&press), Pressed::Does(action), "{press:?}");
        }
    }

    #[test]
    fn a_letter_of_the_terminals_keys_is_the_keys_latin_letter() {
        // Ctrl+Shift with the key that types tau on a Greek layout and
        // t on the keyboard's other one.
        let tau = Press {
            sym: sym::KEY_Greek_TAU,
            latin: Some('t'),
            mods: CTRL_SHIFT,
            ..Press::default()
        };
        assert_eq!(does(&tau), Pressed::Does(Action::NewTab));
        // A key with no Latin letter is none of the terminal's.
        let none = Press { sym: sym::KEY_Greek_TAU, mods: CTRL_SHIFT, ..Press::default() };
        assert_eq!(does(&none), Pressed::Nothing);
    }

    #[test]
    fn the_tabs_places_are_the_digit_keys_wherever_the_layout_puts_the_digits() {
        // The French layout types an ampersand on the key of 1.
        let first = Press { sym: sym::KEY_ampersand, code: 2, mods: CTRL_ALT, ..Press::default() };
        assert_eq!(does(&first), Pressed::Does(Action::TabAt(0)));
        let last = Press { sym: sym::KEY_9, code: 10, mods: CTRL_ALT, ..Press::default() };
        assert_eq!(does(&last), Pressed::Does(Action::TabAt(8)));
        // The key of 0 is no tab's.
        let zero = Press { sym: sym::KEY_0, code: 11, mods: CTRL_ALT, ..Press::default() };
        assert_eq!(does(&zero), Pressed::Nothing);
    }

    #[test]
    fn ctrl_c_copies_only_when_text_is_selected() {
        let press = letter('c', "\x03", CTRL);
        assert_eq!(does(&press), types(b"\x03"));
        let selected = Tab { selected: true, ..Tab::default() };
        assert_eq!(pressed(&press, selected), Pressed::Does(Action::Copy));
    }

    #[test]
    fn a_key_that_types_sends_its_text_with_escape_before_it_for_alt() {
        assert_eq!(does(&letter('a', "a", NONE)), types(b"a"));
        assert_eq!(does(&letter('a', "A", SHIFT)), types(b"A"));
        assert_eq!(does(&letter('a', "\x01", CTRL)), types(b"\x01"));
        assert_eq!(does(&letter('a', "a", ALT)), types(b"\x1ba"));
        let e_acute = Press { sym: sym::KEY_eacute, text: "é", ..Press::default() };
        assert_eq!(does(&e_acute), types("é".as_bytes()));
        // A modifier alone types nothing, and Super is windowd's.
        assert_eq!(does(&key(sym::KEY_Shift_L, SHIFT)), Pressed::Nothing);
        let logo = Mods { logo: true, ..NONE };
        assert_eq!(does(&letter('a', "a", logo)), Pressed::Nothing);
    }

    #[test]
    fn the_keys_that_type_nothing_are_sent_as_xterm_sends_them() {
        let sent = [
            (key(sym::KEY_Return, NONE), &b"\r"[..]),
            (key(sym::KEY_Return, ALT), b"\x1b\r"),
            (key(sym::KEY_BackSpace, NONE), b"\x7f"),
            (key(sym::KEY_BackSpace, CTRL), b"\x08"),
            (key(sym::KEY_BackSpace, ALT), b"\x1b\x7f"),
            (key(sym::KEY_Tab, NONE), b"\t"),
            (key(sym::KEY_Tab, SHIFT), b"\x1b[Z"),
            (key(sym::KEY_ISO_Left_Tab, SHIFT), b"\x1b[Z"),
            (key(sym::KEY_Escape, NONE), b"\x1b"),
            (key(sym::KEY_Up, NONE), b"\x1b[A"),
            (key(sym::KEY_Left, CTRL), b"\x1b[1;5D"),
            (key(sym::KEY_Right, CTRL_SHIFT), b"\x1b[1;6C"),
            (key(sym::KEY_Home, NONE), b"\x1b[H"),
            (key(sym::KEY_End, SHIFT), b"\x1b[1;2F"),
            (key(sym::KEY_Insert, NONE), b"\x1b[2~"),
            (Press { text: "\x7f", ..key(sym::KEY_Delete, NONE) }, b"\x1b[3~"),
            (key(sym::KEY_Delete, CTRL), b"\x1b[3;5~"),
            (key(sym::KEY_Page_Up, NONE), b"\x1b[5~"),
            (key(sym::KEY_Page_Down, ALT), b"\x1b[6;3~"),
            (key(sym::KEY_F1, NONE), b"\x1bOP"),
            (key(sym::KEY_F4, SHIFT), b"\x1b[1;2S"),
            (key(sym::KEY_F5, NONE), b"\x1b[15~"),
            (key(sym::KEY_F12, CTRL), b"\x1b[24;5~"),
            (key(sym::KEY_KP_Enter, NONE), b"\r"),
            (key(sym::KEY_KP_Home, NONE), b"\x1b[H"),
        ];
        for (press, bytes) in sent {
            assert_eq!(does(&press), types(bytes), "{press:?}");
        }
    }

    #[test]
    fn a_programs_modes_change_the_cursor_keys_and_the_keypads_enter() {
        let app = Tab { app_cursor: true, app_keypad: true, selected: false };
        assert_eq!(pressed(&key(sym::KEY_Up, NONE), app), types(b"\x1bOA"));
        assert_eq!(pressed(&key(sym::KEY_Home, NONE), app), types(b"\x1bOH"));
        // With a modifier the sequence is the same in both modes.
        assert_eq!(pressed(&key(sym::KEY_Up, SHIFT), app), types(b"\x1b[1;2A"));
        assert_eq!(pressed(&key(sym::KEY_KP_Enter, NONE), app), types(b"\x1bOM"));
        // A keypad key that types a digit, with Num Lock on, is a digit.
        let seven = Press { sym: sym::KEY_KP_7, text: "7", ..Press::default() };
        assert_eq!(pressed(&seven, app), types(b"7"));
    }
}
