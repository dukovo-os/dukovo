// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Shortcut`], the keys a person chooses, as a command carries them: its
//! text is what `#[command(shortcut = ..)]` writes (`Ctrl+Shift+S`). If a
//! chosen shortcut does not act when pressed, compare what `Shortcut::of`
//! records with what `keymap::matches` reads.

use std::fmt;
use std::str::FromStr;

use dukui_platform::{Key, Named};

use crate::encoding::Value;
use crate::folder::{FolderType, TypeRef, Types};
use crate::keymap::{self, written};
use crate::widget::{KeyEvent, Probe};
use crate::{CommandArg, Text};

/// The first character after the Latin scripts. A layout that types past it
/// has no Latin letter to write a key by.
const AFTER_LATIN: char = '\u{370}';

/// A key and what is held with it, such as `Ctrl+Shift+S` or `Super+E`.
///
/// Its text form, from [`FromStr`] and [`Display`](fmt::Display), is the one
/// `#[command(shortcut = ..)]` takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut(written::Shortcut);

/// Why a text is not a [`Shortcut`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotAShortcut(String);

impl fmt::Display for NotAShortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NotAShortcut {}

impl FromStr for Shortcut {
    type Err = NotAShortcut;

    fn from_str(text: &str) -> Result<Shortcut, NotAShortcut> {
        written::Shortcut::parse(text).map(Shortcut).map_err(NotAShortcut)
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&keymap::spelled(&[self.0]))
    }
}

impl Shortcut {
    /// The keys as a screen reader says them, with `Control` whole.
    pub(super) fn spoken(&self) -> String {
        keymap::spoken(&[self.0])
    }

    /// The shortcut that the press `event` makes, or why it can be none: a
    /// key that types, held with nothing but Shift or `AltGr`, would be lost
    /// to every text field, and some keys have no name to write.
    pub(super) fn of(event: &KeyEvent) -> Result<Shortcut, Text> {
        let held = event.modifiers();
        let no_key = || Text::message("dukui-shortcut-no-key");
        let key = match event.key() {
            Key::Named(named) => written::Key::Named(name_of(*named).ok_or_else(no_key)?),
            Key::Character(typed) if typed == " " => written::Key::Named(written::Named::Space),
            Key::Character(typed) => {
                let typed = typed.chars().next().ok_or_else(no_key)?;
                let by = event.latin().filter(|_| typed >= AFTER_LATIN).unwrap_or(typed);
                let mut lower = by.to_lowercase();
                written::Key::Character(match (lower.next(), lower.next()) {
                    (Some(lower), None) => lower,
                    _ => by,
                })
            }
            _ => return Err(no_key()),
        };
        let types =
            matches!(key, written::Key::Character(_) | written::Key::Named(written::Named::Space));
        if types && (held.alt_graph || !(held.control || held.alt || held.logo)) {
            return Err(Text::message("dukui-shortcut-types"));
        }
        let modifiers = written::Modifiers {
            control: held.control,
            alt: held.alt,
            shift: held.shift && key.takes_shift(),
            logo: held.logo,
        };
        let shortcut = Shortcut(written::Shortcut { modifiers, key });
        // A key that its own writing does not give back could not be stored.
        if shortcut.to_string().parse() == Ok(shortcut) { Ok(shortcut) } else { Err(no_key()) }
    }
}

/// The written name of the platform's key `named`.
fn name_of(named: Named) -> Option<written::Named> {
    Some(match named {
        Named::Enter => written::Named::Enter,
        Named::Tab => written::Named::Tab,
        Named::Space => written::Named::Space,
        Named::Backspace => written::Named::Backspace,
        Named::Delete => written::Named::Delete,
        Named::Escape => written::Named::Escape,
        Named::Left => written::Named::Left,
        Named::Right => written::Named::Right,
        Named::Up => written::Named::Up,
        Named::Down => written::Named::Down,
        Named::Home => written::Named::Home,
        Named::End => written::Named::End,
        Named::PageUp => written::Named::PageUp,
        Named::PageDown => written::Named::PageDown,
        Named::Insert => written::Named::Insert,
        Named::F(number @ 1..=24) => written::Named::F(number),
        _ => return None,
    })
}

crate::time::as_text!(Shortcut, "a shortcut (Ctrl+Shift+S)");

impl FolderType for Shortcut {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Builtin("string")
    }
}

impl CommandArg for Shortcut {}

/// Its text is its encoding, as of any string.
impl Value for Shortcut {
    fn write<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(self, to)
    }

    fn read<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Shortcut, D::Error> {
        serde::Deserialize::deserialize(from)
    }
}

/// The field sends none as well as some, so each has another to be told
/// apart from.
impl Probe for Option<Shortcut> {
    fn other(&self) -> Option<Option<Shortcut>> {
        Some(match self {
            Some(_) => None,
            None => "F1".parse().ok(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_reads_back_from_its_own_writing() {
        for written in ["Ctrl+Shift+S", "Super+`", "F5", "Ctrl++", "Alt+PageDown", "Super+Space"] {
            let shortcut: Shortcut = written.parse().expect("a shortcut");
            assert_eq!(shortcut.to_string(), written);
        }
    }

    /// What a client sends comes as a text, so the text is what refuses it.
    #[test]
    fn a_text_that_is_no_shortcut_is_refused_with_what_is_wrong() {
        for (sent, why) in [
            ("Hyper+A", "`Hyper`, which is no modifier: Ctrl, Alt, Shift or Super"),
            ("Ctrl+Save", "`Save` is neither a key's name"),
            ("Ctrl+Ctrl+S", "holds `Ctrl` twice"),
            ("", "names no key"),
        ] {
            let read = serde_json::from_value::<Shortcut>(sent.into());
            let refused = read.expect_err("no shortcut").to_string();
            assert!(refused.contains(why), "{sent:?}: {refused}");
        }
        let read = serde_json::from_value::<Shortcut>(7.into());
        let refused = read.expect_err("no text").to_string();
        assert!(refused.contains("expected a shortcut (Ctrl+Shift+S)"), "{refused}");
    }
}
