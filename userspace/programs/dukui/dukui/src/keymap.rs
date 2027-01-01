// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The keys each command is reached by (section 9.9 of the design, ADRs
//! 1031 and 1033): the desktop style's keys for the standard commands, an
//! app's own shortcuts for the rest, and the person's bindings over both.
//!
//! The style's keys are `interface/keymap.toml`, which this crate reads as
//! it is compiled. A standard command's keys are always the style's, so an
//! app's `#[command(standard = ..)]` takes them; the derive refuses a
//! shortcut beside `standard`. The person's bindings name commands by
//! their IDs and replace every key a command had.
//!
//! A key matches a shortcut by the character it types on the person's
//! layout, as xkbcommon reports it, so `Ctrl+Z` is the key labeled Z on a
//! French or a German keyboard. A layout without Latin letters types none,
//! and the key matches by its Latin letter on the US layout instead, which
//! the platform gives beside it.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use dukui_platform::{Key, KeyEvent, Named};

use crate::command::AnyCommand;

#[path = "../../interface/shortcut.rs"]
pub(crate) mod written;

pub(crate) use written::Shortcut;

/// The ID of the command palette in the keymap.
pub(crate) const PALETTE: &str = "dukui.palette";

/// The keys of the window's commands, by command ID.
#[derive(Clone, Debug, Default)]
pub(crate) struct Keymap {
    /// The person's bindings, each command's whole list of keys.
    bindings: Rc<HashMap<String, Vec<Vec<Shortcut>>>>,
}

impl Keymap {
    /// The keymap with the person's `bindings` over the style's: each
    /// command ID with every shortcut it is reached by. A binding that
    /// does not read is left out, with a line in the log.
    pub(crate) fn with_bindings<'a>(
        bindings: impl IntoIterator<Item = (&'a str, &'a [&'a str])>,
    ) -> Keymap {
        let mut read = HashMap::new();
        for (id, keys) in bindings {
            let parsed: Vec<Vec<Shortcut>> = keys
                .iter()
                .filter_map(|key| match written::parse_sequence(key) {
                    Ok(sequence) => Some(sequence),
                    Err(why) => {
                        crate::log::info(format_args!("the binding of {id} is left out: {why}"));
                        None
                    }
                })
                .collect();
            read.insert(id.to_owned(), parsed);
        }
        Keymap { bindings: Rc::new(read) }
    }

    /// The keys that reach the command `id`, which handles the standard
    /// command `standard` if it names one, and whose own shortcuts are
    /// `own`.
    pub(crate) fn keys(
        &self,
        id: &str,
        standard: Option<&str>,
        own: &[&'static str],
    ) -> Vec<Vec<Shortcut>> {
        if let Some(bound) = self.bindings.get(id) {
            return bound.clone();
        }
        if let Some(standard) = standard {
            if let Some(bound) = self.bindings.get(standard) {
                return bound.clone();
            }
            return style().get(standard).cloned().unwrap_or_default();
        }
        own.iter().filter_map(|written| written::parse_sequence(written).ok()).collect()
    }

    /// The first keys that reach `command`, which a menu, a tip and the
    /// screen reader say: the person's, those of the standard command it
    /// handles, its own, or those that `bind` gives the value it has.
    pub(crate) fn first(&self, command: &dyn AnyCommand) -> Option<Vec<Shortcut>> {
        let (id, attributes) = (command.id(), command.attributes());
        let mut keys = self.keys(id, attributes.standard, attributes.shortcuts);
        // A key of the app's own that the person gave another command is that
        // one's.
        if attributes.standard.is_none() && !self.is_given(id, None) {
            keys.retain(|key| !self.bindings.values().any(|given| given.contains(key)));
        }
        let bound = || written::parse_sequence(command.bound().first()?).ok();
        keys.into_iter().next().or_else(bound)
    }

    /// Whether the person chose the keys of the command `id`, which handles
    /// the standard command `standard` if it names one.
    pub(crate) fn is_given(&self, id: &str, standard: Option<&str>) -> bool {
        self.bindings.contains_key(id)
            || standard.is_some_and(|standard| self.bindings.contains_key(standard))
    }

    /// The keys of one of the style's own entries, such as the palette's.
    pub(crate) fn style_keys(&self, id: &str) -> Vec<Vec<Shortcut>> {
        self.keys(id, Some(id), &[])
    }
}

/// The desktop style's keys, read from `interface/keymap.toml`.
pub(crate) fn style() -> &'static HashMap<String, Vec<Vec<Shortcut>>> {
    static STYLE: OnceLock<HashMap<String, Vec<Vec<Shortcut>>>> = OnceLock::new();
    STYLE.get_or_init(|| {
        read_style(include_str!("../../interface/keymap.toml"))
            .expect("interface/keymap.toml is read by a unit test, so it reads")
    })
}

fn read_style(text: &str) -> Result<HashMap<String, Vec<Vec<Shortcut>>>, String> {
    let file: toml::Table = toml::from_str(text).map_err(|error| error.to_string())?;
    let Some(toml::Value::Table(keys)) = file.get("keys") else {
        return Err("it has no [keys] table".to_owned());
    };
    keys.iter()
        .map(|(id, value)| {
            let written: Vec<&str> = match value {
                toml::Value::String(key) => vec![key.as_str()],
                toml::Value::Array(keys) => keys.iter().filter_map(toml::Value::as_str).collect(),
                _ => return Err(format!("{id}: a key is a string or a list of strings")),
            };
            let read = written
                .iter()
                .map(|key| written::parse_sequence(key).map_err(|why| format!("{id}: {why}")))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((id.clone(), read))
        })
        .collect()
}

/// Whether the key `pressed` is the chord `shortcut`. Caps Lock, Num Lock
/// and AltGr never stop a match, and Shift is no part of a shortcut whose
/// key is a character with no case, such as `Ctrl++`: the layout says
/// whether that character takes Shift.
pub(crate) fn matches(shortcut: &Shortcut, pressed: &KeyEvent) -> bool {
    let held = pressed.modifiers;
    let wanted = shortcut.modifiers;
    let shift = held.shift && shortcut.key.takes_shift();
    let same_modifiers = (held.control, held.alt, shift, held.logo)
        == (wanted.control, wanted.alt, wanted.shift, wanted.logo);
    same_modifiers && names(shortcut.key, pressed)
}

/// Whether the key of a shortcut, `key`, is `pressed`: by the character
/// it types on the person's layout, or, on a layout that types no Latin
/// letter there, by the letter it types on the US layout (ADR 1033).
fn names(key: written::Key, pressed: &KeyEvent) -> bool {
    match (key, &pressed.key) {
        (written::Key::Named(named), Key::Named(pressed)) => platform(named) == *pressed,
        (written::Key::Character(character), Key::Character(typed)) => {
            let lower = character.to_lowercase().collect::<String>();
            if typed.to_lowercase() == lower {
                return true;
            }
            let latin = typed.is_ascii();
            !latin && pressed.latin.is_some_and(|us| us.to_lowercase().collect::<String>() == lower)
        }
        _ => false,
    }
}

/// The named key `name` stands for.
pub(crate) fn named_key(name: &str) -> Option<Named> {
    written::named(name).map(platform)
}

/// The platform's key of a shortcut's named key.
fn platform(named: written::Named) -> Named {
    match named {
        written::Named::Enter => Named::Enter,
        written::Named::Tab => Named::Tab,
        written::Named::Space => Named::Space,
        written::Named::Backspace => Named::Backspace,
        written::Named::Delete => Named::Delete,
        written::Named::Escape => Named::Escape,
        written::Named::Left => Named::Left,
        written::Named::Right => Named::Right,
        written::Named::Up => Named::Up,
        written::Named::Down => Named::Down,
        written::Named::Home => Named::Home,
        written::Named::End => Named::End,
        written::Named::PageUp => Named::PageUp,
        written::Named::PageDown => Named::PageDown,
        written::Named::Insert => Named::Insert,
        written::Named::F(number) => Named::F(number),
    }
}

/// The keys a menu shows beside an item.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Keys {
    /// Keys that are pressed.
    Pressed(Vec<Shortcut>),
    /// Modifiers that are held down while something else is done, as Ctrl is
    /// in a drag that copies.
    Held(written::Modifiers),
}

impl Keys {
    /// The keys that `written` names, as `Super+E` or `Ctrl` does: none if it
    /// names none.
    pub(crate) fn read(written: &str) -> Option<Keys> {
        if let Ok(sequence) = written::parse_sequence(written) {
            return Some(Keys::Pressed(sequence));
        }
        // Modifiers alone are read as those of some letter.
        let held = Shortcut::parse(&format!("{written}+a")).ok()?.modifiers;
        (held != written::Modifiers::default()).then_some(Keys::Held(held))
    }

    /// How they read: `Ctrl+Shift+S`.
    pub(crate) fn spelled(&self) -> String {
        match self {
            Keys::Pressed(sequence) => spelled(sequence),
            Keys::Held(modifiers) => spell_held(*modifiers, "Ctrl").join("+"),
        }
    }

    /// How the screen reader says them: `Control+Shift+S`.
    pub(crate) fn spoken(&self) -> String {
        match self {
            Keys::Pressed(sequence) => spoken(sequence),
            Keys::Held(modifiers) => spell_held(*modifiers, "Control").join("+"),
        }
    }
}

/// How a shortcut reads in a menu, a tooltip and the palette: `Ctrl+Shift+S`.
pub(crate) fn spelled(sequence: &[Shortcut]) -> String {
    sequence.iter().map(|chord| spell_chord(chord, "Ctrl")).collect::<Vec<_>>().join(" ")
}

/// How the screen reader says it: `Control+Shift+S`.
pub(crate) fn spoken(sequence: &[Shortcut]) -> String {
    sequence.iter().map(|chord| spell_chord(chord, "Control")).collect::<Vec<_>>().join(" ")
}

/// The modifiers `held` in the order that the desktop's own list of shortcuts
/// has them, so that a menu and Settings write the same keys alike.
fn spell_held(held: written::Modifiers, control: &str) -> Vec<String> {
    let all =
        [(held.logo, "Super"), (held.control, control), (held.alt, "Alt"), (held.shift, "Shift")];
    all.into_iter().filter(|(on, _)| *on).map(|(_, name)| name.to_owned()).collect()
}

fn spell_chord(chord: &Shortcut, control: &str) -> String {
    let mut parts = spell_held(chord.modifiers, control);
    parts.push(match chord.key {
        written::Key::Named(written::Named::F(number)) => format!("F{number}"),
        written::Key::Named(named) => format!("{named:?}"),
        written::Key::Character(character) => character.to_uppercase().collect(),
    });
    parts.join("+")
}

#[cfg(test)]
mod tests;
