// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys as an app sees them: what the person's layout makes of each
//! (through xkbcommon on the window server's platform), and the key's
//! place on the keyboard, which no layout changes.

use std::time::Duration;

use keymap::Dead;

use crate::WindowId;

/// A key that names no character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Named {
    /// Enter, or Return.
    Enter,
    /// Tab.
    Tab,
    /// The space bar.
    Space,
    /// Backspace.
    Backspace,
    /// Delete, forward.
    Delete,
    /// Escape.
    Escape,
    /// An arrow left.
    Left,
    /// An arrow right.
    Right,
    /// An arrow up.
    Up,
    /// An arrow down.
    Down,
    /// Home.
    Home,
    /// End.
    End,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Insert.
    Insert,
    /// The context menu key.
    ContextMenu,
    /// A function key, F1 to F24.
    F(u8),
    /// Shift.
    Shift,
    /// Control.
    Control,
    /// Alt.
    Alt,
    /// AltGr, the third level's key.
    AltGraph,
    /// The Super key, with the system's logo.
    Super,
    /// Caps Lock.
    CapsLock,
    /// Num Lock.
    NumLock,
    /// Print Screen.
    PrintScreen,
    /// Pause, or Break.
    Pause,
}

/// What a key means, as the person's layout has it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Key {
    /// It types this, as the layout and the modifiers held make it:
    /// "a", "A", "é", "€".
    Character(String),
    /// It names no character.
    Named(Named),
    /// Neither: a key this version names nothing for, by the keysym
    /// xkbcommon gives it. A dead key is one ([`KeyEvent::dead`]).
    Other(u32),
}

/// The modifiers held, and the locks on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Modifiers {
    /// Shift.
    pub shift: bool,
    /// Control.
    pub control: bool,
    /// Alt.
    pub alt: bool,
    /// Super.
    pub logo: bool,
    /// AltGr.
    pub alt_graph: bool,
    /// Caps Lock is on.
    pub caps_lock: bool,
    /// Num Lock is on.
    pub num_lock: bool,
}

/// A key went down, repeated, or went up, for the window with the
/// keyboard.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct KeyEvent {
    /// The window.
    pub window: WindowId,
    /// What the key means.
    pub key: Key,
    /// Where it is on the keyboard: its code (radix-input(2)), which is
    /// Linux's evdev code, whatever the layout.
    pub code: u32,
    /// The text it types, if it types any: none for a key with Control
    /// or Alt held, or for a key that names no character.
    pub text: Option<String>,
    /// The letter or digit the key types on the US layout, if it types
    /// one there: what a shortcut matches on a layout without Latin
    /// letters (ADR 1033).
    pub latin: Option<char>,
    /// Whether it went down, or repeated; otherwise it went up.
    pub pressed: bool,
    /// Whether this is a repeat of a key held down.
    pub repeat: bool,
    /// The modifiers held as it went.
    pub modifiers: Modifiers,
    /// When it went, on the monotonic clock, as finely as the window
    /// server says.
    pub time: Duration,
}

impl KeyEvent {
    /// The accent the key puts on the next letter, if it is a dead key.
    /// A dead key has no text of its own: composing it with the letter
    /// that follows ([`keymap::compose`]) is the app's.
    #[must_use]
    pub fn dead(&self) -> Option<Dead> {
        let Key::Other(keysym) = self.key else { return None };
        dead_of(keysym)
    }

    /// Whether it is the Paste key, which some keyboards have and which the
    /// desktop presses where the person picks one of their copies.
    #[must_use]
    pub fn pastes(&self) -> bool {
        self.key == Key::Other(PASTE)
    }
}

/// What each key that prints a character shows on the person's layout, by
/// its code (radix-input(2)): the character it types with no modifier held,
/// and the accent of a dead key. A key that types none has no entry.
pub type KeyPrints = std::collections::BTreeMap<u32, char>;

/// The codes of the keys a layout prints a character on: the rows of the
/// main block, and the three keys that only some keyboards have.
pub const PRINTING: [std::ops::RangeInclusive<u32>; 7] =
    [2..=13, 16..=27, 30..=41, 43..=53, 86..=86, 89..=89, 124..=124];

/// What a key prints whose first keysym is `keysym`, if it prints anything.
#[must_use]
pub fn print_of(keysym: u32, character: Option<char>) -> Option<char> {
    dead_of(keysym)
        .map(Dead::spacing)
        .or(character)
        .filter(|character| !character.is_control() && !character.is_whitespace())
}

/// The keysym of the Paste key (`XF86XK_Paste` of XF86keysym.h).
const PASTE: u32 = 0x1008_ff6d;

/// The keysyms of the dead keys, as X11 numbers them (`XK_dead_grave` and
/// the rest of keysymdef.h).
const DEAD: [(u32, Dead); 18] = [
    (0xfe50, Dead::Grave),
    (0xfe51, Dead::Acute),
    (0xfe52, Dead::Circumflex),
    (0xfe53, Dead::Tilde),
    (0xfe54, Dead::Macron),
    (0xfe55, Dead::Breve),
    (0xfe56, Dead::AboveDot),
    (0xfe57, Dead::Diaeresis),
    (0xfe58, Dead::AboveRing),
    (0xfe59, Dead::DoubleAcute),
    (0xfe5a, Dead::Caron),
    (0xfe5b, Dead::Cedilla),
    (0xfe5c, Dead::Ogonek),
    (0xfe60, Dead::BelowDot),
    (0xfe61, Dead::Hook),
    (0xfe62, Dead::Horn),
    (0xfe68, Dead::BelowMacron),
    (0xfe6e, Dead::BelowComma),
];

/// The dead key the keysym `keysym` is, if it is one.
fn dead_of(keysym: u32) -> Option<Dead> {
    DEAD.iter().find(|(number, _)| *number == keysym).map(|(_, dead)| *dead)
}

/// The keysym of the dead key `dead`, which [`Key::Other`] holds, if it has
/// one.
#[must_use]
pub fn keysym_of(dead: Dead) -> Option<u32> {
    DEAD.iter().find(|(_, named)| *named == dead).map(|(keysym, _)| *keysym)
}

/// The letter or digit the key of Linux code `code` types on the US
/// layout. The codes of the letters and digits are where the US layout
/// puts them on every keyboard, so no layout data is read.
#[must_use]
pub fn us_latin(code: u32) -> Option<char> {
    const ROWS: [(u32, &str); 4] =
        [(2, "1234567890"), (16, "qwertyuiop"), (30, "asdfghjkl"), (44, "zxcvbnm")];
    ROWS.iter().find_map(|(first, row)| {
        let at = usize::try_from(code.checked_sub(*first)?).ok()?;
        row.chars().nth(at)
    })
}

#[cfg(test)]
mod tests {
    use xkbcommon::xkb::keysyms as sym;

    use super::*;

    fn key(key: Key) -> KeyEvent {
        KeyEvent {
            window: WindowId(1),
            key,
            code: 0,
            text: None,
            latin: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            time: Duration::ZERO,
        }
    }

    #[test]
    fn every_dead_key_of_the_keymap_crate_has_its_keysym() {
        let keysyms = [
            (sym::KEY_dead_grave, Dead::Grave),
            (sym::KEY_dead_acute, Dead::Acute),
            (sym::KEY_dead_circumflex, Dead::Circumflex),
            (sym::KEY_dead_tilde, Dead::Tilde),
            (sym::KEY_dead_macron, Dead::Macron),
            (sym::KEY_dead_breve, Dead::Breve),
            (sym::KEY_dead_abovedot, Dead::AboveDot),
            (sym::KEY_dead_diaeresis, Dead::Diaeresis),
            (sym::KEY_dead_hook, Dead::Hook),
            (sym::KEY_dead_abovering, Dead::AboveRing),
            (sym::KEY_dead_doubleacute, Dead::DoubleAcute),
            (sym::KEY_dead_caron, Dead::Caron),
            (sym::KEY_dead_horn, Dead::Horn),
            (sym::KEY_dead_belowdot, Dead::BelowDot),
            (sym::KEY_dead_belowcomma, Dead::BelowComma),
            (sym::KEY_dead_cedilla, Dead::Cedilla),
            (sym::KEY_dead_ogonek, Dead::Ogonek),
            (sym::KEY_dead_belowmacron, Dead::BelowMacron),
        ];
        for (keysym, dead) in keysyms {
            assert_eq!(key(Key::Other(keysym)).dead(), Some(dead));
            assert_eq!(keysym_of(dead), Some(keysym));
        }
        for dead in Dead::ALL {
            assert!(keysyms.iter().any(|(_, named)| *named == dead), "{dead:?} has no keysym");
        }
    }

    #[test]
    fn a_key_that_is_not_dead_is_no_accent() {
        assert_eq!(key(Key::Other(sym::KEY_XF86AudioMute)).dead(), None);
        assert_eq!(key(Key::Other(sym::KEY_dead_greek)).dead(), None);
        assert_eq!(key(Key::Character("´".into())).dead(), None);
        assert_eq!(key(Key::Named(Named::Space)).dead(), None);
    }

    #[test]
    fn the_paste_key_is_none_of_the_others() {
        assert!(key(Key::Other(PASTE)).pastes());
        assert!(!key(Key::Other(PASTE - 1)).pastes());
        assert!(!key(Key::Character("v".into())).pastes());
    }

    #[test]
    fn a_dead_key_composes_with_the_letter_after_it_as_the_keymap_crate_has_it() {
        let accent = key(Key::Other(sym::KEY_dead_acute)).dead().unwrap();
        assert_eq!(keymap::compose(accent, 'e'), Some('é'));
    }
}
