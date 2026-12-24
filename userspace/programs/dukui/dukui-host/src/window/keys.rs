// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys of the developer's own system, told as Dukovo's window server
//! tells them.
//!
//! What a key means is the system's layout's to say, and so is what an
//! accent makes of the letter after it: an accent by itself is told as a
//! key with no name. A Mac alone leaves both to the app where its input
//! method is off, as for a password, and there an accent is told as
//! Dukovo's. The keys that are down are kept, since each system has its own
//! idea of what is told at the edges: a key that was down before the window
//! had the keyboard is not told, nor is one let go after the window lost it.

use std::time::Duration;

use dukui_platform::keys::{keysym_of, us_latin};
use dukui_platform::{Key, KeyEvent, Modifiers, Named, WindowId};
use keymap::Dead;
use winit::keyboard::{Key as Meaning, ModifiersState, NamedKey, PhysicalKey};

use super::System;

mod codes;

/// How many keys are down at once at most: more than there are fingers, and
/// than a keyboard tells apart.
const HELD_MOST: usize = 32;

/// The keys F1 to F24.
const FUNCTION: [NamedKey; 24] = {
    use NamedKey::*;
    [
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18, F19, F20,
        F21, F22, F23, F24,
    ]
};

/// What winit tells of a key.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stroke<'a> {
    /// Its place on the keyboard.
    pub place: PhysicalKey,
    /// What the layout makes of it.
    pub meaning: &'a Meaning,
    /// What it types.
    pub typed: Option<&'a str>,
    /// It went down, and not up.
    pub pressed: bool,
    /// It is down for so long that it counts once more.
    pub repeat: bool,
}

impl Stroke<'_> {
    /// Whether it types a letter or a sign, or an accent for one.
    fn types(&self) -> bool {
        self.typed.is_some_and(is_text) || matches!(self.meaning, Meaning::Dead(_))
    }
}

impl<'a> From<&'a winit::event::KeyEvent> for Stroke<'a> {
    fn from(event: &'a winit::event::KeyEvent) -> Stroke<'a> {
        Stroke {
            place: event.physical_key,
            meaning: &event.logical_key,
            typed: event.text.as_deref(),
            pressed: event.state.is_pressed(),
            repeat: event.repeat,
        }
    }
}

/// The keyboard.
#[derive(Debug)]
pub(super) struct Keys {
    system: System,
    /// The keys that are down and were told, and what they meant then.
    held: Vec<(PhysicalKey, Key)>,
    /// The keys that say nothing until they are let go: those that were down
    /// before the window had the keyboard, which some systems repeat to it.
    silent: Vec<PhysicalKey>,
    state: ModifiersState,
    /// A Mac's Option key types accents and signs, as in a field, and is no
    /// Alt.
    option_types: bool,
    /// Read off the letters, as no system tells it.
    caps_lock: bool,
}

impl Keys {
    pub fn new(system: System) -> Keys {
        Keys {
            system,
            held: Vec::new(),
            silent: Vec::new(),
            state: ModifiersState::empty(),
            option_types: false,
            caps_lock: false,
        }
    }

    /// The modifiers held are these now.
    pub fn set_modifiers(&mut self, state: ModifiersState) {
        self.state = state;
    }

    /// Whether a Mac's Option key types now.
    pub fn set_option_types(&mut self, types: bool) {
        self.option_types = types;
    }

    /// The modifiers held, as Dukovo has them: a Mac's Command is its Ctrl.
    pub fn modifiers(&self) -> Modifiers {
        let mac = self.system == System::Mac;
        let third = self.held.iter().any(|(_, key)| *key == Key::Named(Named::AltGraph));
        Modifiers {
            shift: self.state.shift_key(),
            control: self.state.control_key() || (mac && self.state.super_key()),
            alt: self.state.alt_key(),
            logo: self.state.super_key() && !mac,
            alt_graph: third && !mac,
            caps_lock: self.caps_lock,
            num_lock: false,
        }
    }

    /// The modifiers held as a key types something. What the layout took for
    /// its third level is AltGr: Windows takes Ctrl and Alt together too, and
    /// a Mac its Option.
    fn modifiers_typing(&self) -> Modifiers {
        let held = self.modifiers();
        let third = match self.system {
            System::Linux => false,
            System::Mac => held.alt && self.option_is_third(),
            System::Windows => held.alt && held.control,
        };
        if third { Modifiers { control: false, alt: false, alt_graph: true, ..held } } else { held }
    }

    /// Whether a Mac's Option key types now: with Command or Control it is a
    /// part of a shortcut.
    fn option_is_third(&self) -> bool {
        let shortcut = self.state.super_key() || self.state.control_key();
        self.system == System::Mac && self.option_types && !shortcut
    }

    /// Whether Control itself is held, and not a Mac's Command.
    pub fn holds_control(&self) -> bool {
        self.state.control_key()
    }

    /// Whether the stroke is the Mac's way to quit, which its menu bar
    /// takes in an app that has one. On a layout without Latin letters it is
    /// the key in Q's place.
    pub fn quits(&self, stroke: &Stroke<'_>) -> bool {
        let place = us_latin(codes::code_of(stroke.place));
        let quits = match stroke.meaning {
            Meaning::Character(letter) if letter.is_ascii() => letter == "q",
            Meaning::Character(_) => place == Some('q'),
            _ => false,
        };
        let command = self.system == System::Mac && self.state == ModifiersState::SUPER;
        command && quits && stroke.pressed && !stroke.repeat
    }

    /// The key at `place` was down before the window got the keyboard.
    pub fn was_down(&mut self, place: PhysicalKey) {
        if self.silent.len() < HELD_MOST {
            self.silent.push(place);
        }
    }

    /// Has the keys that are down say nothing more. Gives whether any are.
    pub fn silence(&mut self) -> bool {
        let any = !self.held.is_empty();
        self.silent.extend(self.held.drain(..).map(|(place, _)| place));
        self.silent.truncate(HELD_MOST);
        any
    }

    /// Forgets what is down: the window lost the keyboard, and hears of no
    /// release.
    pub fn forget(&mut self) {
        self.held.clear();
        self.silent.clear();
        self.state = ModifiersState::empty();
    }

    /// What the app is told of the stroke, if anything.
    pub fn stroke(&mut self, stroke: &Stroke<'_>) -> Option<KeyEvent> {
        if self.silent.contains(&stroke.place) {
            self.silent.retain(|place| stroke.pressed || *place != stroke.place);
            return None;
        }
        let at = self.held.iter().position(|(place, _)| *place == stroke.place);
        let key = self.key_of(stroke.meaning);
        if !stroke.pressed {
            // What took the key's press for itself told of no press.
            let (_, was) = &self.held[at?];
            // A modifier is let go as what it was pressed as, whichever are
            // held beside it by now.
            let key = key.filter(|_| !is_modifier(was)).unwrap_or_else(|| was.clone());
            // As its press, it is told with what was held before it.
            let told = self.event(stroke.place, key, false);
            self.held.swap_remove(at?);
            return Some(told);
        }
        let key = key?;
        let modifier = is_modifier(&key);
        if stroke.repeat && (modifier || at.is_none()) {
            return None;
        }
        // The system closes the window at Alt+F4 itself.
        let closes = self.system == System::Windows && key == Key::Named(Named::F(4));
        if (closes && self.state.alt_key()) || (at.is_none() && self.held.len() == HELD_MOST) {
            return None;
        }
        self.watch_caps_lock(&key);
        let mut event = self.event(stroke.place, key.clone(), true);
        event.repeat = stroke.repeat;
        if stroke.types() {
            event.modifiers = self.modifiers_typing();
        }
        event.text = text_of(stroke, event.modifiers);
        if key == Key::Named(Named::CapsLock) {
            // Its own press is told with what was before it.
            self.caps_lock = !self.caps_lock;
        }
        match at {
            Some(at) => self.held[at].1 = key,
            None => self.held.push((stroke.place, key)),
        }
        Some(event)
    }

    /// What the layout's meaning is on Dukovo; none for a key that the
    /// input method took.
    fn key_of(&self, meaning: &Meaning) -> Option<Key> {
        Some(match meaning {
            Meaning::Named(NamedKey::Process) => return None,
            Meaning::Named(NamedKey::Super) if self.system == System::Mac => {
                Key::Named(Named::Control)
            }
            Meaning::Named(NamedKey::Alt) if self.option_is_third() => Key::Named(Named::AltGraph),
            Meaning::Named(named) => named_of(*named).map_or(Key::Other(0), Key::Named),
            Meaning::Character(text) if !text.chars().any(char::is_control) => {
                Key::Character(text.to_string())
            }
            Meaning::Dead(Some(accent)) if self.system == System::Mac => {
                Key::Other(accent_of(*accent).unwrap_or(0))
            }
            Meaning::Character(_) | Meaning::Dead(_) | Meaning::Unidentified(_) => Key::Other(0),
        })
    }

    /// The event of a key. The stage gives it its window and its time.
    fn event(&self, place: PhysicalKey, key: Key, pressed: bool) -> KeyEvent {
        let code = codes::code_of(place);
        KeyEvent {
            window: WindowId(0),
            key,
            code,
            text: None,
            latin: us_latin(code),
            pressed,
            repeat: false,
            modifiers: self.modifiers(),
            time: Duration::ZERO,
        }
    }

    /// Whether Caps Lock is on shows in a letter typed without Shift.
    fn watch_caps_lock(&mut self, key: &Key) {
        let Key::Character(text) = key else { return };
        let Some(letter) = text.chars().next() else { return };
        if !self.state.shift_key() && letter.is_lowercase() != letter.is_uppercase() {
            self.caps_lock = letter.is_uppercase();
        }
    }
}

/// Whether the key event asks for what was copied: the system's copy is
/// read first.
pub(super) fn pastes(event: &KeyEvent) -> bool {
    let held = event.modifiers;
    let letter = |key: &Key| matches!(key, Key::Character(text) if text.eq_ignore_ascii_case("v"));
    let control = held.control && (letter(&event.key) || event.latin == Some('v'));
    let insert = held.shift && event.key == Key::Named(Named::Insert);
    event.pressed && !event.repeat && (control || insert)
}

/// The text a stroke types: none with Control or Alt held, which make a key
/// a shortcut's, and none for what is no text.
fn text_of(stroke: &Stroke<'_>, modifiers: Modifiers) -> Option<String> {
    let typed = stroke.typed.filter(|_| !modifiers.control && !modifiers.alt);
    typed.filter(|typed| is_text(typed)).map(str::to_owned)
}

/// Whether a key that typed this typed text: Enter's carriage return and
/// Ctrl's control characters are none.
fn is_text(typed: &str) -> bool {
    !typed.is_empty() && !typed.chars().any(char::is_control)
}

/// Dukovo's number of the accent that a Mac's layout shows as `shown`.
fn accent_of(shown: char) -> Option<u32> {
    let shown = match shown {
        // The Mac's own signs for these two are not the keyboard's.
        '\u{2c6}' => Dead::Circumflex.spacing(),
        '\u{2dc}' => Dead::Tilde.spacing(),
        other => other,
    };
    Dead::ALL.into_iter().find(|dead| dead.spacing() == shown).and_then(keysym_of)
}

/// Whether the key is held to change what others do. One such never
/// repeats.
fn is_modifier(key: &Key) -> bool {
    use Named::{Alt, AltGraph, CapsLock, Control, NumLock, Shift, Super};
    matches!(key, Key::Named(Shift | Control | Alt | AltGraph | Super | CapsLock | NumLock))
}

/// Dukovo's name of a named key.
fn named_of(key: NamedKey) -> Option<Named> {
    Some(match key {
        NamedKey::Enter => Named::Enter,
        NamedKey::Tab => Named::Tab,
        NamedKey::Space => Named::Space,
        NamedKey::Backspace => Named::Backspace,
        NamedKey::Delete => Named::Delete,
        NamedKey::Escape => Named::Escape,
        NamedKey::ArrowLeft => Named::Left,
        NamedKey::ArrowRight => Named::Right,
        NamedKey::ArrowUp => Named::Up,
        NamedKey::ArrowDown => Named::Down,
        NamedKey::Home => Named::Home,
        NamedKey::End => Named::End,
        NamedKey::PageUp => Named::PageUp,
        NamedKey::PageDown => Named::PageDown,
        NamedKey::Insert => Named::Insert,
        NamedKey::ContextMenu => Named::ContextMenu,
        NamedKey::Shift => Named::Shift,
        NamedKey::Control => Named::Control,
        NamedKey::Alt => Named::Alt,
        NamedKey::AltGraph => Named::AltGraph,
        NamedKey::Super => Named::Super,
        NamedKey::CapsLock => Named::CapsLock,
        NamedKey::NumLock => Named::NumLock,
        NamedKey::PrintScreen => Named::PrintScreen,
        NamedKey::Pause => Named::Pause,
        _ => {
            let at = FUNCTION.iter().position(|function| *function == key)?;
            Named::F(u8::try_from(at + 1).ok()?)
        }
    })
}

#[cfg(test)]
mod tests;
