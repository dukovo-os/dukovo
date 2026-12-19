// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test's input: the pointer and the keyboard as the platform reports
//! them, aimed at elements found as the screen reader finds them.
//!
//! Each call finds its element, sends the platform's events for the
//! person's act at the middle of the element's place on screen, and
//! then lets the window handle them, run the commands they send and
//! show the result, so the next line of the test reads what a person
//! would see.

use std::ops::BitOr;
use std::time::Duration;

use dukui_platform::{Button, Event, Key, KeyEvent, Named, PointerEvent, PointerKind};

use super::TestApp;
use crate::access::Role;
use crate::keymap;
use crate::layout::Vector;

/// Keys held down while the pointer acts: `Modifiers::CTRL | Modifiers::SHIFT`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers(u8);

impl Modifiers {
    /// No key held.
    pub const NONE: Modifiers = Modifiers(0);
    /// Ctrl.
    pub const CTRL: Modifiers = Modifiers(1);
    /// Shift.
    pub const SHIFT: Modifiers = Modifiers(2);
    /// Alt.
    pub const ALT: Modifiers = Modifiers(4);
    /// Super, the key with the system's logo.
    pub const SUPER: Modifiers = Modifiers(8);

    /// Whether every key of `other` is held in these.
    #[must_use]
    pub const fn contains(self, other: Modifiers) -> bool {
        self.0 & other.0 == other.0
    }

    /// The platform's modifiers for these.
    fn platform(self) -> dukui_platform::Modifiers {
        dukui_platform::Modifiers {
            control: self.contains(Modifiers::CTRL),
            shift: self.contains(Modifiers::SHIFT),
            alt: self.contains(Modifiers::ALT),
            logo: self.contains(Modifiers::SUPER),
            ..dukui_platform::Modifiers::default()
        }
    }
}

impl BitOr for Modifiers {
    type Output = Modifiers;

    fn bitor(self, other: Modifiers) -> Modifiers {
        Modifiers(self.0 | other.0)
    }
}

/// A chord as `press` takes it, `Ctrl+Shift+Z`: the modifiers, and the
/// key with the text it types.
#[derive(Debug, PartialEq)]
pub(super) struct Chord {
    pub(super) modifiers: dukui_platform::Modifiers,
    pub(super) key: Key,
    pub(super) text: Option<String>,
}

/// The chord `keys` names, in the words of a command's shortcut: the
/// modifiers Ctrl (or Control), Alt, Shift and Super (or Meta), then one
/// key, by its name or by the character it types. `None` when it does
/// not parse.
pub(super) fn chord(keys: &str) -> Option<Chord> {
    let keys = keys.replace(' ', "");
    // `Ctrl++` presses the `+` key.
    let (held, key) = match keys.strip_suffix("++") {
        Some(held) => (held, "+"),
        None => keys.rsplit_once('+').unwrap_or(("", keys.as_str())),
    };
    let mut modifiers = dukui_platform::Modifiers::default();
    for modifier in held.split('+').filter(|modifier| !modifier.is_empty()) {
        match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers.control = true,
            "alt" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "super" | "meta" => modifiers.logo = true,
            _ => return None,
        }
    }
    let commands = modifiers.control || modifiers.alt || modifiers.logo;
    if let Some(named) = keymap::named_key(key) {
        let text = (named == Named::Space && !commands).then(|| " ".to_owned());
        return Some(Chord { modifiers, key: Key::Named(named), text });
    }
    let mut characters = key.chars();
    let (Some(character), None) = (characters.next(), characters.next()) else { return None };
    // The key is the character it types, as the keyboard reports it.
    let typed: String = if modifiers.shift {
        character.to_uppercase().collect()
    } else {
        character.to_lowercase().collect()
    };
    let text = (!commands).then(|| typed.clone());
    Some(Chord { modifiers, key: Key::Character(typed), text })
}

impl TestApp {
    /// Clicks the element of `role` named `name` with the primary button.
    ///
    /// # Panics
    ///
    /// As [`TestApp::find`], and when the element has no place on screen.
    pub fn click(&mut self, role: Role, name: &str) {
        self.click_with(role, name, Modifiers::NONE);
    }

    /// Clicks the element of `role` named `name` while `modifiers` are
    /// held: `Modifiers::CTRL` adds a row to a selection.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn click_with(&mut self, role: Role, name: &str, modifiers: Modifiers) {
        let at = self.middle_of(role, name);
        self.press_button(at, Button::Primary, modifiers);
    }

    /// Clicks the element of `role` named `name` twice.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn double_click(&mut self, role: Role, name: &str) {
        let at = self.middle_of(role, name);
        self.press_button(at, Button::Primary, Modifiers::NONE);
        self.press_button(at, Button::Primary, Modifiers::NONE);
    }

    /// Clicks the element of `role` named `name` with the secondary
    /// button, which opens a context menu.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn right_click(&mut self, role: Role, name: &str) {
        let at = self.middle_of(role, name);
        self.press_button(at, Button::Secondary, Modifiers::NONE);
    }

    /// Moves the pointer over the element of `role` named `name`.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn hover(&mut self, role: Role, name: &str) {
        let (x, y) = self.middle_of(role, name);
        self.pointer(PointerKind::Move, (x, y), Modifiers::NONE);
        self.show();
    }

    /// Scrolls the element of `role` named `name`, or the scroll area
    /// around it, by `by` logical pixels, as a touchpad does:
    /// `Vector::new(0.0, 4_000.0)` scrolls down.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn scroll(&mut self, role: Role, name: &str, by: Vector) {
        let at = self.middle_of(role, name);
        let text_size = self.text_size();
        let (x, y) = (by.x * text_size, by.y * text_size);
        self.pointer(PointerKind::Move, at, Modifiers::NONE);
        self.pointer(PointerKind::Scroll { x, y, steps: false }, at, Modifiers::NONE);
        self.show();
    }

    /// Presses the chord `keys` and lets it go, as the person does:
    /// `"Delete"`, `"Ctrl+Z"`, `"Ctrl+Shift+Up"`, `"Ctrl++"`. The window
    /// gives it to the element with the focus, then to the shortcuts of
    /// the commands it shows.
    ///
    /// # Panics
    ///
    /// When `keys` names no chord.
    pub fn press(&mut self, keys: &str) {
        let Some(Chord { modifiers, key, text }) = chord(keys) else {
            panic!(
                "{keys:?} names no key: a chord is Ctrl, Alt, Shift or Super, each followed by \
                 `+`, then one key's name or the character it types"
            );
        };
        self.start();
        let time = self.input_time();
        let engine = self.engine_mut();
        let window = engine.window;
        for pressed in [true, false] {
            let text = if pressed { text.clone() } else { None };
            let key = KeyEvent {
                window,
                key: key.clone(),
                code: 0,
                text,
                latin: None,
                pressed,
                repeat: false,
                modifiers,
                time,
            };
            engine.host.platform_mut().push(Event::Key(key));
        }
        self.show();
    }

    /// The middle of the element of `role` named `name` on screen, in
    /// points.
    fn middle_of(&mut self, role: Role, name: &str) -> (f64, f64) {
        let found = self.find(role, name);
        let what = found.what().to_owned();
        let id = found.id();
        let place = self.tree().node(id).and_then(|node| node.at);
        let Some([x, y, width, height]) = place else {
            panic!("{what} has no place on screen to point at");
        };
        let middle = |at: i32, across: i32| f64::from(at) + f64::from(across) / 2.0;
        (middle(x, width), middle(y, height))
    }

    /// Presses `button` at `at` and lets it go.
    fn press_button(&mut self, at: (f64, f64), button: Button, modifiers: Modifiers) {
        self.pointer(PointerKind::Move, at, modifiers);
        self.pointer(PointerKind::Button { button, pressed: true }, at, modifiers);
        self.pointer(PointerKind::Button { button, pressed: false }, at, modifiers);
        self.show();
    }

    /// Has the platform report the pointer's `kind` at `at`, in points.
    fn pointer(&mut self, kind: PointerKind, (x, y): (f64, f64), modifiers: Modifiers) {
        self.start();
        let time = self.input_time();
        let engine = self.engine_mut();
        let window = engine.window;
        let modifiers = modifiers.platform();
        let event = PointerEvent { window, kind, x, y, modifiers, time };
        engine.host.platform_mut().push(Event::Pointer(event));
    }

    /// When input comes, on the frames' clock, as the platform stamps it.
    pub(super) fn input_time(&mut self) -> Duration {
        Duration::from_nanos(self.engine_mut().now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(control: bool, shift: bool, alt: bool, logo: bool) -> dukui_platform::Modifiers {
        dukui_platform::Modifiers {
            control,
            shift,
            alt,
            logo,
            ..dukui_platform::Modifiers::default()
        }
    }

    #[test]
    fn a_chord_is_its_modifiers_and_one_key() {
        let undo = chord("Ctrl+Z").expect("a chord");
        assert_eq!(undo.modifiers, held(true, false, false, false));
        assert_eq!(undo.key, Key::Character("z".to_owned()));
        assert_eq!(undo.text, None);
        let redo = chord("Control + Shift + z").expect("a chord");
        assert_eq!(redo.modifiers, held(true, true, false, false));
        assert_eq!(redo.key, Key::Character("Z".to_owned()));
        let up = chord("Super+Alt+Up").expect("a chord");
        assert_eq!(up.modifiers, held(false, false, true, true));
        assert_eq!(up.key, Key::Named(Named::Up));
        let bigger = chord("Ctrl++").expect("a chord");
        assert_eq!(bigger.key, Key::Character("+".to_owned()));
        assert_eq!(chord("F5").map(|chord| chord.key), Some(Key::Named(Named::F(5))));
        assert_eq!(chord("Meta+Delete").map(|chord| chord.key), Some(Key::Named(Named::Delete)));
    }

    #[test]
    fn a_chord_without_a_command_key_types_its_text() {
        assert_eq!(chord("a").and_then(|chord| chord.text).as_deref(), Some("a"));
        assert_eq!(chord("Shift+a").and_then(|chord| chord.text).as_deref(), Some("A"));
        assert_eq!(chord("Space").and_then(|chord| chord.text).as_deref(), Some(" "));
        assert_eq!(chord("Ctrl+Space").and_then(|chord| chord.text), None);
        assert_eq!(chord("Enter").and_then(|chord| chord.text), None);
    }

    #[test]
    fn a_chord_that_does_not_parse_is_none() {
        assert_eq!(chord("Hyper+A"), None);
        assert_eq!(chord("Ctrl+Plans"), None);
        assert_eq!(chord(""), None);
    }

    #[test]
    fn modifiers_combine_into_the_platforms() {
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        assert!(both.contains(Modifiers::CTRL));
        assert!(!both.contains(Modifiers::ALT));
        assert_eq!(both.platform(), held(true, true, false, false));
        assert_eq!((Modifiers::ALT | Modifiers::SUPER).platform(), held(false, false, true, true));
        assert_eq!(Modifiers::NONE.platform(), dukui_platform::Modifiers::default());
    }
}
