// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Key events (sections 16.2 and 16.9 of the design): what a key means,
//! where it is on the keyboard, the phase of its life, and the keys held
//! at that moment.
//!
//! A [`KeyCode`] names a key by its place, as the web's
//! `KeyboardEvent.code` does, so a game's W, A, S and D are the same four
//! keys on every layout. The platform gives the place as Linux's evdev
//! code (radix-input(2)); [`KeyCode::from_evdev`] reads it.

use std::collections::BTreeSet;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use dukui_platform::{Key, Modifiers, Named};

use crate::window_tree::env::Direction;

pub(crate) mod label;

macro_rules! key_codes {
    ($($name:ident = $evdev:literal,)*) => {
        /// Names a key's place on the keyboard, as the web's `KeyboardEvent.code` names it,
        /// whatever the person's layout.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[non_exhaustive]
        pub enum KeyCode {
            $(
                #[doc = concat!("The key the web calls `", stringify!($name), "`.")]
                $name,
            )*
            /// A key this list has no name for, by its evdev code.
            Unidentified(u32),
        }

        /// Each named key with its evdev code.
        const EVDEV: &[(u32, KeyCode)] = &[$(($evdev, KeyCode::$name),)*];

        /// The web's name of each, in the order of [`EVDEV`].
        const NAMES: &[&str] = &[$(stringify!($name),)*];
    };
}

key_codes! {
    Escape = 1,
    Digit1 = 2,
    Digit2 = 3,
    Digit3 = 4,
    Digit4 = 5,
    Digit5 = 6,
    Digit6 = 7,
    Digit7 = 8,
    Digit8 = 9,
    Digit9 = 10,
    Digit0 = 11,
    Minus = 12,
    Equal = 13,
    Backspace = 14,
    Tab = 15,
    KeyQ = 16,
    KeyW = 17,
    KeyE = 18,
    KeyR = 19,
    KeyT = 20,
    KeyY = 21,
    KeyU = 22,
    KeyI = 23,
    KeyO = 24,
    KeyP = 25,
    BracketLeft = 26,
    BracketRight = 27,
    Enter = 28,
    ControlLeft = 29,
    KeyA = 30,
    KeyS = 31,
    KeyD = 32,
    KeyF = 33,
    KeyG = 34,
    KeyH = 35,
    KeyJ = 36,
    KeyK = 37,
    KeyL = 38,
    Semicolon = 39,
    Quote = 40,
    Backquote = 41,
    ShiftLeft = 42,
    Backslash = 43,
    KeyZ = 44,
    KeyX = 45,
    KeyC = 46,
    KeyV = 47,
    KeyB = 48,
    KeyN = 49,
    KeyM = 50,
    Comma = 51,
    Period = 52,
    Slash = 53,
    ShiftRight = 54,
    NumpadMultiply = 55,
    AltLeft = 56,
    Space = 57,
    CapsLock = 58,
    F1 = 59,
    F2 = 60,
    F3 = 61,
    F4 = 62,
    F5 = 63,
    F6 = 64,
    F7 = 65,
    F8 = 66,
    F9 = 67,
    F10 = 68,
    NumLock = 69,
    ScrollLock = 70,
    Numpad7 = 71,
    Numpad8 = 72,
    Numpad9 = 73,
    NumpadSubtract = 74,
    Numpad4 = 75,
    Numpad5 = 76,
    Numpad6 = 77,
    NumpadAdd = 78,
    Numpad1 = 79,
    Numpad2 = 80,
    Numpad3 = 81,
    Numpad0 = 82,
    NumpadDecimal = 83,
    IntlBackslash = 86,
    F11 = 87,
    F12 = 88,
    IntlRo = 89,
    NumpadEnter = 96,
    ControlRight = 97,
    NumpadDivide = 98,
    PrintScreen = 99,
    AltRight = 100,
    Home = 102,
    ArrowUp = 103,
    PageUp = 104,
    ArrowLeft = 105,
    ArrowRight = 106,
    End = 107,
    ArrowDown = 108,
    PageDown = 109,
    Insert = 110,
    Delete = 111,
    AudioVolumeMute = 113,
    AudioVolumeDown = 114,
    AudioVolumeUp = 115,
    Power = 116,
    NumpadEqual = 117,
    Pause = 119,
    NumpadComma = 121,
    IntlYen = 124,
    MetaLeft = 125,
    MetaRight = 126,
    ContextMenu = 127,
    F13 = 183,
    F14 = 184,
    F15 = 185,
    F16 = 186,
    F17 = 187,
    F18 = 188,
    F19 = 189,
    F20 = 190,
    F21 = 191,
    F22 = 192,
    F23 = 193,
    F24 = 194,
    MediaTrackNext = 163,
    MediaPlayPause = 164,
    MediaTrackPrevious = 165,
    MediaStop = 166,
}

impl KeyCode {
    /// The key of Linux's evdev code `code`. The Menu key (139) is the
    /// context menu key, as the web has it.
    #[must_use]
    pub fn from_evdev(code: u32) -> KeyCode {
        if code == 139 {
            return KeyCode::ContextMenu;
        }
        EVDEV
            .iter()
            .find_map(|&(evdev, key)| (evdev == code).then_some(key))
            .unwrap_or(KeyCode::Unidentified(code))
    }

    /// The evdev code of the key, which [`KeyCode::from_evdev`] reads.
    pub(crate) fn evdev(self) -> u32 {
        match self {
            KeyCode::Unidentified(code) => code,
            key => EVDEV.iter().find_map(|&(evdev, at)| (at == key).then_some(evdev)).unwrap_or(0),
        }
    }
}

/// Names the phase of a key's life: every `Down` is followed by an `Up`, or by a `Cancel` when the
/// element loses the focus while the key is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum KeyPhase {
    /// The key went down.
    Down,
    /// The key is held, at the person's repeat rate.
    Repeat,
    /// The key went up.
    Up,
    /// The element lost the focus while the key was held, so a game never
    /// keeps walking after the person switched windows.
    Cancel,
}

/// Holds the keys held at one moment, by place.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeySet(BTreeSet<KeyCode>);

impl KeySet {
    /// Whether the key `code` is held.
    #[must_use]
    pub fn contains(&self, code: KeyCode) -> bool {
        self.0.contains(&code)
    }

    /// The keys held, in no promised order.
    pub fn iter(&self) -> impl Iterator<Item = KeyCode> + '_ {
        self.0.iter().copied()
    }

    /// Records that `code` went down.
    pub(crate) fn press(&mut self, code: KeyCode) {
        self.0.insert(code);
    }

    /// Records that `code` went up.
    pub(crate) fn release(&mut self, code: KeyCode) {
        self.0.remove(&code);
    }
}

/// Holds a key event, read through methods so it can grow without breaking an app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    key: Key,
    code: KeyCode,
    text: Option<String>,
    latin: Option<char>,
    phase: KeyPhase,
    modifiers: Modifiers,
    time: Duration,
    keys_down: KeySet,
}

impl KeyEvent {
    /// The platform's key event, with `keys_down`, the set the host keeps
    /// of the keys held.
    pub(crate) fn new(event: &dukui_platform::KeyEvent, keys_down: KeySet) -> KeyEvent {
        let phase = match (event.pressed, event.repeat) {
            (true, false) => KeyPhase::Down,
            (true, true) => KeyPhase::Repeat,
            (false, _) => KeyPhase::Up,
        };
        KeyEvent {
            key: event.key.clone(),
            code: KeyCode::from_evdev(event.code),
            text: event.text.clone(),
            latin: event.latin,
            phase,
            modifiers: event.modifiers,
            time: event.time,
            keys_down,
        }
    }

    /// The end of the life of the held key `code`, for an element that
    /// lost the focus. It means no key and types nothing.
    pub(crate) fn cancel(code: KeyCode, keys_down: KeySet, time: Duration) -> KeyEvent {
        KeyEvent {
            // Keysym 0 is xkbcommon's "no symbol".
            key: Key::Other(0),
            code,
            text: None,
            latin: None,
            phase: KeyPhase::Cancel,
            modifiers: Modifiers::default(),
            time,
            keys_down,
        }
    }

    /// The same event at `time`, for a test whose clock is another.
    #[cfg(feature = "testing")]
    pub(crate) fn stamped(self, time: Duration) -> KeyEvent {
        KeyEvent { time, ..self }
    }

    /// The same event with `keys_down` held, for a test that has no window
    /// to say so.
    #[cfg(feature = "testing")]
    pub(crate) fn holding(self, keys_down: KeySet) -> KeyEvent {
        KeyEvent { keys_down, ..self }
    }

    /// The platform's key event that this one is of, for a widget that
    /// hands it on to another program: a key whose life was cut short went
    /// up there. It names no window of this app's.
    #[must_use]
    pub fn to_platform(&self) -> dukui_platform::KeyEvent {
        dukui_platform::KeyEvent {
            window: dukui_platform::WindowId(0),
            key: self.key.clone(),
            code: self.code.evdev(),
            text: self.text.clone(),
            latin: self.latin,
            pressed: matches!(self.phase, KeyPhase::Down | KeyPhase::Repeat),
            repeat: self.phase == KeyPhase::Repeat,
            modifiers: self.modifiers,
            time: self.time,
        }
    }

    /// What the key means, as the person's layout has it.
    #[must_use]
    pub fn key(&self) -> &Key {
        &self.key
    }

    /// Where the key is on the keyboard, whatever the layout.
    #[must_use]
    pub fn code(&self) -> KeyCode {
        self.code
    }

    /// The text the key types, if it types any.
    #[must_use]
    pub fn text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    /// The letter or digit the key types on the US layout, if it types one
    /// there: what a shortcut is called by where the person's layout types
    /// no Latin letters.
    #[must_use]
    pub fn latin(&self) -> Option<char> {
        self.latin
    }

    /// Where in its life the key is.
    #[must_use]
    pub fn phase(&self) -> KeyPhase {
        self.phase
    }

    /// The modifiers held.
    #[must_use]
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// When it happened, on the monotonic clock.
    #[must_use]
    pub fn time(&self) -> Duration {
        self.time
    }

    /// The keys held at that moment.
    #[must_use]
    pub fn keys_down(&self) -> &KeySet {
        &self.keys_down
    }

    /// Whether this is the arrow key toward the end of a line of text
    /// reading `direction`, going down or repeating: Right where text
    /// reads from the left, Left where it reads from the right. A widget
    /// whose parts run the way its text does steps forward on it.
    #[must_use]
    pub fn is_forward(&self, direction: Direction) -> bool {
        let forward = match direction {
            Direction::LeftToRight => Named::Right,
            Direction::RightToLeft => Named::Left,
        };
        self.is_arrow(forward)
    }

    /// Whether this is the arrow key toward the start of a line of text
    /// reading `direction`, going down or repeating.
    #[must_use]
    pub fn is_backward(&self, direction: Direction) -> bool {
        let backward = match direction {
            Direction::LeftToRight => Named::Left,
            Direction::RightToLeft => Named::Right,
        };
        self.is_arrow(backward)
    }

    fn is_arrow(&self, arrow: Named) -> bool {
        matches!(self.phase, KeyPhase::Down | KeyPhase::Repeat)
            && matches!(&self.key, Key::Named(named) if *named == arrow)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dukui_platform::{Key, Modifiers, Named, WindowId};

    use super::{EVDEV, KeyCode, KeyEvent, KeyPhase, KeySet};

    fn platform(pressed: bool, repeat: bool) -> dukui_platform::KeyEvent {
        dukui_platform::KeyEvent {
            window: WindowId(1),
            key: Key::Named(Named::Space),
            code: 57,
            text: Some(" ".to_owned()),
            latin: None,
            pressed,
            repeat,
            modifiers: Modifiers { shift: true, ..Modifiers::default() },
            time: Duration::from_millis(9),
        }
    }

    #[test]
    fn a_key_goes_down_repeats_and_goes_up() {
        let phase =
            |pressed, repeat| KeyEvent::new(&platform(pressed, repeat), KeySet::default()).phase();
        assert_eq!(phase(true, false), KeyPhase::Down);
        assert_eq!(phase(true, true), KeyPhase::Repeat);
        assert_eq!(phase(false, false), KeyPhase::Up);
    }

    #[test]
    fn an_event_reads_what_the_platform_says() {
        let mut held = KeySet::default();
        held.press(KeyCode::Space);
        let event = KeyEvent::new(&platform(true, false), held);
        assert_eq!(event.key(), &Key::Named(Named::Space));
        assert_eq!(event.code(), KeyCode::Space);
        assert_eq!(event.text(), Some(" "));
        assert!(event.modifiers().shift);
        assert_eq!(event.time(), Duration::from_millis(9));
        assert!(event.keys_down().contains(KeyCode::Space));
    }

    #[test]
    fn a_key_handed_on_is_the_platforms_and_one_cut_short_went_up() {
        for (pressed, repeat) in [(true, false), (true, true), (false, false)] {
            let from = platform(pressed, repeat);
            let handed = KeyEvent::new(&from, KeySet::default()).to_platform();
            assert_eq!(handed, dukui_platform::KeyEvent { window: WindowId(0), ..from });
        }
        let cut = KeyEvent::cancel(KeyCode::KeyW, KeySet::default(), Duration::ZERO).to_platform();
        assert_eq!((cut.code, cut.pressed), (17, false));
    }

    #[test]
    fn a_canceled_key_has_no_meaning_and_types_nothing() {
        let event = KeyEvent::cancel(KeyCode::KeyW, KeySet::default(), Duration::from_secs(2));
        assert_eq!(event.phase(), KeyPhase::Cancel);
        assert_eq!(event.code(), KeyCode::KeyW);
        assert_eq!(event.text(), None);
        assert_eq!(event.key(), &Key::Other(0));
        assert_eq!(event.time(), Duration::from_secs(2));
    }

    #[test]
    fn keys_are_named_by_place_from_the_evdev_code() {
        // Codes of linux/input-event-codes.h: KEY_W, KEY_A, KEY_LEFTSHIFT,
        // KEY_KP7, KEY_SYSRQ, KEY_COMPOSE and KEY_MENU.
        assert_eq!(KeyCode::from_evdev(17), KeyCode::KeyW);
        assert_eq!(KeyCode::from_evdev(30), KeyCode::KeyA);
        assert_eq!(KeyCode::from_evdev(42), KeyCode::ShiftLeft);
        assert_eq!(KeyCode::from_evdev(71), KeyCode::Numpad7);
        assert_eq!(KeyCode::from_evdev(99), KeyCode::PrintScreen);
        assert_eq!(KeyCode::from_evdev(127), KeyCode::ContextMenu);
        assert_eq!(KeyCode::from_evdev(139), KeyCode::ContextMenu);
        assert_eq!(KeyCode::from_evdev(0x2ff), KeyCode::Unidentified(0x2ff));
        for code in (0..200).chain([0x2ff]) {
            let key = KeyCode::from_evdev(code);
            assert_eq!(KeyCode::from_evdev(key.evdev()), key, "{code}");
        }
    }

    #[test]
    fn no_evdev_code_names_two_keys() {
        for (at, (code, key)) in EVDEV.iter().enumerate() {
            let twin = EVDEV.iter().skip(at + 1).find(|(other, _)| other == code);
            assert!(twin.is_none(), "{key:?} and {twin:?} share code {code}");
        }
    }

    #[test]
    fn a_set_holds_a_key_once_until_it_is_released() {
        let mut held = KeySet::default();
        held.press(KeyCode::KeyW);
        held.press(KeyCode::KeyW);
        held.press(KeyCode::Space);
        assert_eq!(held.iter().count(), 2);
        held.release(KeyCode::KeyW);
        assert!(!held.contains(KeyCode::KeyW));
        assert_eq!(held.iter().collect::<Vec<_>>(), [KeyCode::Space]);
    }
}
