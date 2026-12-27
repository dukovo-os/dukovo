// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a key is called: [`KeyCode::label`], what it shows on the person's
//! keyboard, and its web name, by which it is written and read back.
//!
//! The window server's layout says what each printing key shows. The
//! platform tells it (`Event::KeyPrints`), [`hold`] keeps it for the
//! process, and every view is built again when it differs and a label was
//! asked for. Until it is told, a key shows what the US layout prints; on a
//! developer's own computer each key tells its print as it is pressed. When
//! a label is wrong, start at the platform's `Keyboard::new_prints`.

use std::fmt;
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};

use dukui_platform::KeyPrints;
use serde::de::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{EVDEV, KeyCode, NAMES};
use crate::Text;

/// What the platform last told that the keys print, for every thread of the
/// process: a game may draw a key's label off the UI thread.
#[cfg(not(any(test, feature = "testing")))]
static PRINTS: std::sync::RwLock<KeyPrints> = std::sync::RwLock::new(KeyPrints::new());

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// What was last told on this thread: the tests of a program run beside
    /// one another, each with a keyboard of its own.
    static PRINTS: std::cell::RefCell<KeyPrints> = const { std::cell::RefCell::new(KeyPrints::new()) };
}

/// Whether a label was asked for, so that a view may show one: an app that
/// names no key builds nothing again for the person's layout, which every
/// app is told as it starts.
static ASKED: AtomicBool = AtomicBool::new(false);

/// What the keys print on the person's layout, as far as it was told.
pub(crate) fn prints() -> KeyPrints {
    #[cfg(not(any(test, feature = "testing")))]
    return PRINTS.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    #[cfg(any(test, feature = "testing"))]
    PRINTS.with_borrow(Clone::clone)
}

/// Keeps what the keys print, and says whether a view may show another by
/// that.
pub(crate) fn hold(prints: &KeyPrints) -> bool {
    let differs = |held: &mut KeyPrints| {
        let differs = *held != *prints;
        if differs {
            held.clone_from(prints);
        }
        differs
    };
    #[cfg(not(any(test, feature = "testing")))]
    let differs = differs(&mut PRINTS.write().unwrap_or_else(std::sync::PoisonError::into_inner));
    #[cfg(any(test, feature = "testing"))]
    let differs = PRINTS.with_borrow_mut(differs);
    differs && ASKED.load(Ordering::SeqCst)
}

/// What the US layout prints on the key of `code`, for a keyboard nothing
/// is told of.
fn us_print(code: u32) -> Option<char> {
    const MARKS: [(u32, char); 14] = [
        (12, '-'),
        (13, '='),
        (26, '['),
        (27, ']'),
        (39, ';'),
        (40, '\''),
        (41, '`'),
        (43, '\\'),
        (51, ','),
        (52, '.'),
        (53, '/'),
        (86, '\\'),
        (89, '\\'),
        (124, '¥'),
    ];
    dukui_platform::keys::us_latin(code)
        .or_else(|| MARKS.iter().find_map(|&(at, mark)| (at == code).then_some(mark)))
}

/// A printing character as a key cap shows it: a letter as its capital,
/// where it has one of a single character.
fn cap(print: char) -> String {
    let mut upper = print.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(capital), None) => capital.into(),
        _ => print.into(),
    }
}

impl KeyCode {
    /// What the key shows on the person's keyboard: `KeyCode::KeyW.label()`
    /// is "Z" on a French one. A key that types nothing to be seen has its
    /// name in words, in the person's language ("Space", "Left Shift").
    /// A view that shows a label is built again when the layout changes.
    #[must_use]
    pub fn label(self) -> Text {
        if let Some(word) = self.word() {
            return Text::message(format!("dukui-key-{word}"));
        }
        if let Some(sign) = self.numpad_sign() {
            return Text::message("dukui-key-numpad").arg("key", sign);
        }
        if let KeyCode::Unidentified(code) = self {
            return Text::message("dukui-key-number").arg("number", code.to_string());
        }
        let code = self.evdev();
        // Before the prints are read: one told in between builds the view again.
        ASKED.store(true, Ordering::SeqCst);
        let print = prints().get(&code).copied().or_else(|| us_print(code));
        // F1 to F24 are printed so on every keyboard.
        Text::data(&print.map_or_else(|| self.web_name(), cap))
    }

    /// The end of the ID of the message that names a key that types nothing
    /// to be seen.
    fn word(self) -> Option<&'static str> {
        Some(match self {
            KeyCode::Escape => "escape",
            KeyCode::Backspace => "backspace",
            KeyCode::Tab => "tab",
            KeyCode::Enter => "enter",
            KeyCode::Space => "space",
            KeyCode::ControlLeft => "control-left",
            KeyCode::ControlRight => "control-right",
            KeyCode::ShiftLeft => "shift-left",
            KeyCode::ShiftRight => "shift-right",
            KeyCode::AltLeft => "alt-left",
            KeyCode::AltRight => "alt-right",
            KeyCode::MetaLeft => "super-left",
            KeyCode::MetaRight => "super-right",
            KeyCode::ContextMenu => "menu",
            KeyCode::CapsLock => "caps-lock",
            KeyCode::NumLock => "num-lock",
            KeyCode::ScrollLock => "scroll-lock",
            KeyCode::PrintScreen => "print-screen",
            KeyCode::Pause => "pause",
            KeyCode::Power => "power",
            KeyCode::Insert => "insert",
            KeyCode::Delete => "delete",
            KeyCode::Home => "home",
            KeyCode::End => "end",
            KeyCode::PageUp => "page-up",
            KeyCode::PageDown => "page-down",
            KeyCode::ArrowUp => "arrow-up",
            KeyCode::ArrowDown => "arrow-down",
            KeyCode::ArrowLeft => "arrow-left",
            KeyCode::ArrowRight => "arrow-right",
            KeyCode::NumpadEnter => "numpad-enter",
            KeyCode::AudioVolumeMute => "mute",
            KeyCode::AudioVolumeDown => "volume-down",
            KeyCode::AudioVolumeUp => "volume-up",
            KeyCode::MediaPlayPause => "play-pause",
            KeyCode::MediaStop => "stop",
            KeyCode::MediaTrackNext => "next-track",
            KeyCode::MediaTrackPrevious => "previous-track",
            _ => return None,
        })
    }

    /// What a key of the number pad types.
    fn numpad_sign(self) -> Option<&'static str> {
        Some(match self {
            KeyCode::Numpad0 => "0",
            KeyCode::Numpad1 => "1",
            KeyCode::Numpad2 => "2",
            KeyCode::Numpad3 => "3",
            KeyCode::Numpad4 => "4",
            KeyCode::Numpad5 => "5",
            KeyCode::Numpad6 => "6",
            KeyCode::Numpad7 => "7",
            KeyCode::Numpad8 => "8",
            KeyCode::Numpad9 => "9",
            KeyCode::NumpadAdd => "+",
            KeyCode::NumpadSubtract => "−",
            KeyCode::NumpadMultiply => "×",
            KeyCode::NumpadDivide => "÷",
            KeyCode::NumpadDecimal => ".",
            KeyCode::NumpadComma => ",",
            KeyCode::NumpadEqual => "=",
            _ => return None,
        })
    }

    /// The name the web's `KeyboardEvent.code` gives the key, which is how
    /// it is written; a key the web has no name for is `Unidentified` and
    /// its evdev code.
    pub(crate) fn web_name(self) -> String {
        if let KeyCode::Unidentified(code) = self {
            return format!("Unidentified{code}");
        }
        let named = NAMES.iter().zip(EVDEV).find(|(_, (_, key))| *key == self);
        named.map_or_else(String::new, |(name, _)| (*name).to_owned())
    }

    /// The key [`KeyCode::web_name`] names `name`, if it names one.
    pub(crate) fn of_web_name(name: &str) -> Option<KeyCode> {
        if let Some(code) = name.strip_prefix("Unidentified") {
            return code.parse().ok().map(KeyCode::Unidentified);
        }
        let named = NAMES.iter().zip(EVDEV).find(|(known, _)| **known == name);
        named.map(|(_, (_, key))| *key)
    }
}

/// The key's web name.
impl fmt::Display for KeyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.web_name())
    }
}

impl FromStr for KeyCode {
    type Err = String;

    fn from_str(name: &str) -> Result<KeyCode, String> {
        KeyCode::of_web_name(name).ok_or_else(|| format!("`{name}` is not a key's name"))
    }
}

impl Serialize for KeyCode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for KeyCode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<KeyCode, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_written_by_its_web_name_and_read_back() {
        for &(_, key) in EVDEV.iter().chain([&(250, KeyCode::Unidentified(250))]) {
            assert_eq!(KeyCode::of_web_name(&key.web_name()), Some(key));
        }
        assert_eq!(KeyCode::ShiftLeft.web_name(), "ShiftLeft");
        assert_eq!(KeyCode::of_web_name("Hyperspace"), None);
    }

    #[test]
    fn every_key_has_a_label_that_says_something() {
        for &(_, key) in EVDEV {
            let label = key.label().in_english();
            assert!(!label.is_empty() && !label.contains("dukui-"), "{key:?}: {label}");
        }
        assert_eq!(KeyCode::Unidentified(250).label().in_english(), "Key \u{2068}250\u{2069}");
    }
}
