// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys as an app sees them: what the person's layout makes of each
//! (through xkbcommon on the window server's platform), and the key's
//! place on the keyboard, which no layout changes.

use std::time::Duration;

use crate::WindowId;

/// A key that names no character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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
pub enum Key {
    /// It types this, as the layout and the modifiers held make it:
    /// "a", "A", "é", "€".
    Character(String),
    /// It names no character.
    Named(Named),
    /// Neither: a key this version names nothing for, by the keysym
    /// xkbcommon gives it.
    Other(u32),
}

/// The modifiers held, and the locks on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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
