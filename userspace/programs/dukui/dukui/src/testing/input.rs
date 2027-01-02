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

use dukui_platform::keys::us_latin;
use dukui_platform::{
    Button, Event, Key, KeyEvent, Named, PointerEvent, PointerKind, ScrollPhase, WindowId,
};

use super::TestApp;
use super::keyboard::{self, KeyboardLayout};
use crate::access::Role;
use crate::host::LONG_PRESS;
use crate::keymap;
use crate::layout::Vector;

/// Names the keys held down while the pointer acts: `Modifiers::CTRL | Modifiers::SHIFT`.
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
    pub(super) fn platform(self) -> dukui_platform::Modifiers {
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

/// A key as the keyboard reports it.
struct Pressed {
    key: Key,
    text: Option<String>,
    code: u32,
    latin: Option<char>,
}

/// The key the person presses for `key` on `layout`: what it types
/// there, its code, and the letter it types on the US layout.
fn pressed(key: Key, text: Option<String>, layout: KeyboardLayout) -> Pressed {
    let (key, text, code) = match key {
        Key::Named(named) => (Key::Named(named), text, keyboard::named_code(named)),
        Key::Character(typed) => {
            let character = typed.chars().next().unwrap_or_default();
            let code = layout.code_for(character).unwrap_or(0);
            let Some(letter) = layout.typed_at(code).filter(|_| character.is_alphabetic()) else {
                return Pressed { key: Key::Character(typed), text, code, latin: us_latin(code) };
            };
            let letter: String = if character.is_uppercase() {
                letter.to_uppercase().collect()
            } else {
                letter.to_string()
            };
            (Key::Character(letter.clone()), text.map(|_| letter), code)
        }
        Key::Other(_) => (key, text, 0),
    };
    Pressed { key, text, code, latin: us_latin(code) }
}

/// The chord of the character `character`, as the person types it.
fn typed(character: char) -> Chord {
    let no_modifiers = dukui_platform::Modifiers::default();
    let named = match character {
        ' ' => Some(Named::Space),
        '\n' => Some(Named::Enter),
        '\t' => Some(Named::Tab),
        _ => None,
    };
    if let Some(named) = named {
        let text = (named == Named::Space).then(|| " ".to_owned());
        return Chord { modifiers: no_modifiers, key: Key::Named(named), text };
    }
    let shift = character.is_uppercase() || "~!@#$%^&*()_+{}|:\"<>?".contains(character);
    let modifiers = dukui_platform::Modifiers { shift, ..no_modifiers };
    Chord {
        modifiers,
        key: Key::Character(character.to_string()),
        text: Some(character.to_string()),
    }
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

    /// Clicks the element of `role` named `name` twice, the second time as
    /// soon as the first: a double click however slow the machine is. Two
    /// clicks with [`TestApp::advance`] between them are two single ones once
    /// it is longer than a double click may take.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn double_click(&mut self, role: Role, name: &str) {
        let at = self.middle_of(role, name);
        // Both presses come at one time: whether they are a double click
        // does not hang on how fast the machine is.
        let time = self.input_time();
        self.press_button_at(time, at, Button::Primary, Modifiers::NONE);
        self.press_button_at(time, at, Button::Primary, Modifiers::NONE);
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

    /// The same while `modifiers` are held.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn right_click_with(&mut self, role: Role, name: &str, modifiers: Modifiers) {
        let at = self.middle_of(role, name);
        self.press_button(at, Button::Secondary, modifiers);
    }

    /// Clicks the element of `role` named `name` with the middle button:
    /// on a text control, while middle-click paste is on, it pastes the
    /// primary selection where it lands.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn middle_click(&mut self, role: Role, name: &str) {
        let at = self.middle_of(role, name);
        self.press_button(at, Button::Middle, Modifiers::NONE);
    }

    /// Presses `key` alone, at the evdev code `code`, and lets it go, with
    /// no text and no modifier held: a dead key, whose accent goes on the
    /// letter typed next, or a modifier pressed by itself.
    #[cfg(test)]
    pub(crate) fn press_key(&mut self, key: &Key, code: u32) {
        self.start();
        let window = self.engine_mut().window();
        self.press_key_in(window, key, code);
    }

    /// Presses `key` as [`TestApp::press_key`] does, with both its press
    /// and its release sent to `window`, the app's window or a popup.
    #[cfg(test)]
    pub(crate) fn press_key_in(&mut self, window: WindowId, key: &Key, code: u32) {
        self.start();
        let time = self.input_time();
        let engine = self.engine_mut();
        for pressed in [true, false] {
            let key = KeyEvent {
                window,
                key: key.clone(),
                code,
                text: None,
                latin: None,
                pressed,
                repeat: false,
                modifiers: dukui_platform::Modifiers::default(),
                time,
            };
            engine.host.platform_mut().push(Event::Key(key));
        }
        self.show();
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
        let phase = ScrollPhase::Update;
        self.pointer(PointerKind::Scroll { x, y, precise: true, phase }, at, Modifiers::NONE);
        self.show();
    }

    /// Turns the wheel by `notches`, down above zero, over the element of
    /// `role` named `name`, with `modifiers` held: Ctrl zooms what zooms, and
    /// Shift scrolls sideways.
    ///
    /// # Panics
    ///
    /// As [`TestApp::click`].
    pub fn turn_wheel(&mut self, role: Role, name: &str, notches: f64, modifiers: Modifiers) {
        let at = self.middle_of(role, name);
        self.turn_wheel_at(at, notches, modifiers);
    }

    /// Turns the wheel with the pointer at the place `at` of the window.
    pub(crate) fn turn_wheel_at(&mut self, at: (f64, f64), notches: f64, modifiers: Modifiers) {
        self.pointer(PointerKind::Move, at, modifiers);
        let phase = ScrollPhase::Update;
        let turn = PointerKind::Scroll { x: 0.0, y: notches, precise: false, phase };
        self.pointer(turn, at, modifiers);
        self.show();
    }

    /// Presses the chords `keys` and lets each go, as the person does:
    /// `"Delete"`, `"Ctrl+Z"`, `"Ctrl+Shift+Up"`, `"Ctrl++"`, and a
    /// sequence of chords written with a space, `"Ctrl+K Ctrl+C"`. The
    /// window gives each to the element with the focus, then to the
    /// shortcuts of the commands it shows. The key is the one that types
    /// the character on the test's layout (`set_layout`), with its code
    /// and its US letter as the keyboard reports them.
    ///
    /// # Panics
    ///
    /// When `keys` names no chord.
    pub fn press(&mut self, keys: &str) {
        let spaced = keys.replace(" +", "+").replace("+ ", "+");
        let mut chords = Vec::new();
        for written in spaced.split_whitespace() {
            let Some(chord) = chord(written) else {
                panic!(
                    "{written:?} names no key: a chord is Ctrl, Alt, Shift or Super, each \
                     followed by `+`, then one key's name or the character it types; chords \
                     one after another are written with a space between them"
                );
            };
            chords.push(chord);
        }
        assert!(!chords.is_empty(), "{keys:?} names no key: it is empty");
        for chord in chords {
            self.send_chord(chord);
        }
        self.show();
    }

    /// Presses the Alt key and lets it go with no other key between.
    #[cfg(test)]
    pub(crate) fn tap_alt(&mut self) {
        self.start();
        let time = self.input_time();
        let engine = self.engine_mut();
        let window = engine.window();
        for pressed in [true, false] {
            let key = KeyEvent {
                window,
                key: Key::Named(Named::Alt),
                code: 56,
                text: None,
                latin: None,
                pressed,
                repeat: false,
                modifiers: dukui_platform::Modifiers {
                    alt: pressed,
                    ..dukui_platform::Modifiers::default()
                },
                time,
            };
            engine.host.platform_mut().push(Event::Key(key));
        }
        self.show();
    }

    /// Types `text` as the person does, one character after another: each
    /// is the key that types it on the test's layout, with Shift held
    /// for a capital letter or a mark above a digit, and the window
    /// handles each before the next comes.
    pub fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            self.send_chord(typed(character));
            self.show();
        }
    }

    /// Sets the layout of the keyboard the test types on, over the US
    /// layout's, so a test reaches `Ctrl+Z` by the key a Russian or a
    /// French person presses (ADR 1033), and a view's
    /// [`KeyCode::label`](crate::widget::KeyCode::label) is that layout's.
    pub fn set_layout(&mut self, layout: KeyboardLayout) {
        self.layout = layout;
        self.give_prints();
        self.settle_if_started();
    }

    /// Sends the key of `chord` down and up, with the modifiers held.
    fn send_chord(&mut self, chord: Chord) {
        self.send_held(chord, 0);
    }

    /// Sends the key of `chord` down, `repeats` times again as it repeats
    /// while held, and up, with the modifiers held.
    fn send_held(&mut self, chord: Chord, repeats: usize) {
        let presses = std::iter::once((true, false))
            .chain(std::iter::repeat_n((true, true), repeats))
            .chain([(false, false)]);
        self.send_presses(chord, presses);
    }

    /// Sends the key of `chord` as each of `presses` says: down or up, and
    /// whether it is a repeat.
    fn send_presses(&mut self, chord: Chord, presses: impl IntoIterator<Item = (bool, bool)>) {
        self.start();
        let time = self.input_time();
        let layout = self.layout;
        let engine = self.engine_mut();
        let window = engine.window();
        let Pressed { key, text, code, latin } = pressed(chord.key, chord.text, layout);
        for (pressed, repeat) in presses {
            let key = KeyEvent {
                window,
                key: key.clone(),
                code,
                text: if pressed { text.clone() } else { None },
                latin,
                pressed,
                repeat,
                modifiers: chord.modifiers,
                time,
            };
            engine.host.platform_mut().push(Event::Key(key));
        }
    }

    /// Presses the chord `keys` and keeps it down, as a person holds a
    /// button that must be held: the test moves the clock on and then lets
    /// it go with [`TestApp::key_up`].
    ///
    /// # Panics
    ///
    /// When `keys` names no one chord.
    pub fn key_down(&mut self, keys: &str) {
        let Some(chord) = chord(keys) else { panic!("{keys:?} names no chord") };
        self.send_presses(chord, [(true, false)]);
        self.show();
    }

    /// Lets go of the chord `keys` that [`TestApp::key_down`] holds.
    ///
    /// # Panics
    ///
    /// When `keys` names no one chord.
    pub fn key_up(&mut self, keys: &str) {
        let Some(chord) = chord(keys) else { panic!("{keys:?} names no chord") };
        self.send_presses(chord, [(false, false)]);
        self.show();
    }

    /// Holds the chord `keys` down long enough for it to repeat `repeats`
    /// times, then lets it go.
    ///
    /// # Panics
    ///
    /// When `keys` names no one chord.
    pub fn hold(&mut self, keys: &str, repeats: usize) {
        let Some(chord) = chord(keys) else { panic!("{keys:?} names no chord") };
        self.send_held(chord, repeats);
        self.show();
    }

    /// Has a finger tap the element of `role` named `name`, at its
    /// middle.
    ///
    /// # Panics
    ///
    /// When no one element of `role` is named `name`.
    pub fn tap(&mut self, role: Role, name: &str) {
        let at = self.middle_of(role, name);
        self.tap_at(at);
    }

    /// Has a finger tap the element of `role` named `name` twice, the second
    /// time as soon as the first, as [`TestApp::double_click`] clicks it.
    ///
    /// # Panics
    ///
    /// When no one element of `role` is named `name`.
    pub fn double_tap(&mut self, role: Role, name: &str) {
        let at = self.middle_of(role, name);
        self.tap_at(at);
        self.tap_at(at);
    }

    /// Has a finger tap the window at `at`, in points. A tap beside a small
    /// control is the nearest control's. A tap where a popup that takes the
    /// pointer is lands on the popup.
    pub fn tap_at(&mut self, at: (f64, f64)) {
        self.start();
        for down in [true, false] {
            self.touch(at, down);
        }
        self.show();
    }

    /// Has a finger hold the element of `role` named `name`, at its
    /// middle, for as long as a [`long_press`](crate::long_press) of it takes
    /// or its context menu to open, and lift.
    ///
    /// # Panics
    ///
    /// When no one element of `role` is named `name`.
    pub fn long_press(&mut self, role: Role, name: &str) {
        let at = self.middle_of(role, name);
        let from = self.touch(at, true);
        self.advance(crate::system::accessibility().timeout(LONG_PRESS));
        self.touch_surface(from, at, false);
        self.show();
    }

    /// Has a finger touch or lift at `at`, in the window's points, and
    /// gives the surface it was on, with its corner.
    pub(super) fn touch(&mut self, at: (f64, f64), down: bool) -> (WindowId, (f64, f64)) {
        let engine = self.engine_mut();
        let on = engine.host.shown().surface_at(at).unwrap_or((engine.window(), (0.0, 0.0)));
        self.touch_surface(on, at, down);
        on
    }

    /// Has a finger touch, or lift, at `(x, y)` in the window's points, on
    /// the surface `window` whose corner is at `(left, top)`.
    fn touch_surface(
        &mut self,
        (window, (left, top)): (WindowId, (f64, f64)),
        (x, y): (f64, f64),
        down: bool,
    ) {
        if down {
            self.press_brings_the_window();
            self.turn();
        }
        let time = self.input_time();
        self.engine_mut().host.touch(window, (x - left, y - top), down, time);
    }

    /// Presses the primary button at `from`, in points, moves the pointer
    /// `by` logical pixels with the button down, and lets it go, as a
    /// person drags a column's edge.
    pub fn drag_by(&mut self, from: (f64, f64), by: Vector) {
        let text_size = self.text_size();
        let to = (from.0 + by.x * text_size, from.1 + by.y * text_size);
        let held = Modifiers::NONE;
        self.pointer(PointerKind::Move, from, held);
        self.pointer(PointerKind::Button { button: Button::Primary, pressed: true }, from, held);
        self.pointer(PointerKind::Move, to, held);
        self.pointer(PointerKind::Button { button: Button::Primary, pressed: false }, to, held);
        self.show();
    }

    /// Presses the primary button at `at`, in points, and holds it down,
    /// for a drag a test follows with [`TestApp::drag_to`] and
    /// [`TestApp::release_at`].
    pub fn press_at(&mut self, at: (f64, f64)) {
        self.pointer(PointerKind::Move, at, Modifiers::NONE);
        self.pointer(
            PointerKind::Button { button: Button::Primary, pressed: true },
            at,
            Modifiers::NONE,
        );
        self.show();
    }

    /// Moves the pointer to `at`, in points, with the button held.
    pub fn drag_to(&mut self, at: (f64, f64)) {
        self.pointer(PointerKind::Move, at, Modifiers::NONE);
        self.show();
    }

    /// Presses the secondary button at `at`, in points, and lets it go, for
    /// the menu of a part that has no name.
    pub fn right_click_at(&mut self, at: (f64, f64)) {
        self.press_button(at, Button::Secondary, Modifiers::NONE);
    }

    /// Has the pointer leave the window from `at`, in points, with the
    /// button held, as it does when something takes it mid-press.
    #[cfg(test)]
    pub(crate) fn leave_at(&mut self, at: (f64, f64)) {
        self.pointer(PointerKind::Leave, at, Modifiers::NONE);
        self.show();
    }

    /// Lets the primary button go at `at`, in points.
    pub fn release_at(&mut self, at: (f64, f64)) {
        self.pointer(
            PointerKind::Button { button: Button::Primary, pressed: false },
            at,
            Modifiers::NONE,
        );
        self.show();
    }

    /// The middle of the element of `role` named `name` on screen, in
    /// points.
    pub(crate) fn middle_of(&mut self, role: Role, name: &str) -> (f64, f64) {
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
        self.start();
        let time = self.input_time();
        self.press_button_at(time, at, button, modifiers);
    }

    /// Presses `button` at `at` and lets it go, all at `time` on the
    /// frames' clock.
    fn press_button_at(
        &mut self,
        time: Duration,
        at: (f64, f64),
        button: Button,
        modifiers: Modifiers,
    ) {
        self.pointer_at(time, PointerKind::Move, at, modifiers);
        self.pointer_at(time, PointerKind::Button { button, pressed: true }, at, modifiers);
        self.pointer_at(time, PointerKind::Button { button, pressed: false }, at, modifiers);
        self.show();
    }

    /// Has the platform report the pointer's `kind` at `at`, in the
    /// window's points: to the surface that takes input there, from that
    /// surface's corner, as windowd reports it, else to the window. While
    /// the window server carries a drag of the app's, it reports that in
    /// place of the pointer.
    pub(crate) fn pointer(&mut self, kind: PointerKind, at: (f64, f64), modifiers: Modifiers) {
        self.start();
        let time = self.input_time();
        self.pointer_at(time, kind, at, modifiers);
    }

    /// [`TestApp::pointer`] of what came at `time` on the frames' clock.
    fn pointer_at(
        &mut self,
        time: Duration,
        kind: PointerKind,
        (x, y): (f64, f64),
        modifiers: Modifiers,
    ) {
        if self.engine().host.platform().dragging().is_some() {
            return self.carry_drag(kind, (x, y), modifiers);
        }
        if let PointerKind::Button { pressed, .. } = kind {
            self.button_down = pressed;
            if pressed {
                self.press_brings_the_window();
            }
        }
        let engine = self.engine_mut();
        let (window, (left, top)) =
            engine.host.shown().surface_at((x, y)).unwrap_or((engine.window(), (0.0, 0.0)));
        let held = modifiers;
        let modifiers = modifiers.platform();
        let event = PointerEvent { window, kind, x: x - left, y: y - top, modifiers, time };
        engine.host.platform_mut().push(Event::Pointer(event));
        // A drag begins as the pointer moves with a button down.
        if kind != PointerKind::Move || !self.button_down {
            return;
        }
        self.turn();
        let platform = self.engine_mut().host.platform_mut();
        if platform.dragging().is_some() {
            let left = PointerEvent { kind: PointerKind::Leave, ..event };
            platform.push(Event::Pointer(left));
            self.carry_drag(PointerKind::Move, (x, y), held);
        }
    }

    /// Gives the window the keyboard that another program's has, as windowd
    /// does before it tells the window of a press.
    fn press_brings_the_window(&mut self) {
        let engine = self.engine_mut();
        let window = engine.window();
        if engine.host.shown().is_without_keyboard() {
            engine.host.platform_mut().push(Event::Focus { window, focused: true });
        }
    }

    /// Moves two fingers on a touchpad with the pointer at `(x, y)`, up or
    /// down by each of `moves` ten milliseconds apart, and lifts them, all
    /// before the app draws again: how fast they were does not hang on how
    /// fast the machine is.
    #[cfg(test)]
    pub(crate) fn flick(&mut self, (x, y): (f64, f64), moves: &[f64]) {
        const APART: Duration = Duration::from_millis(10);
        let lifted = self.input_time();
        let window = self.engine().window();
        let steps =
            moves.iter().map(|by| (*by, ScrollPhase::Update)).chain([(0.0, ScrollPhase::End)]);
        let last = moves.len();
        for (at, (by, phase)) in steps.enumerate() {
            let phase = if at == 0 { ScrollPhase::Begin } else { phase };
            let kind = PointerKind::Scroll { x: 0.0, y: by, precise: true, phase };
            let time = lifted - APART * u32::try_from(last - at).expect("a few moves");
            let event =
                PointerEvent { window, kind, x, y, modifiers: Modifiers::NONE.platform(), time };
            self.engine_mut().host.platform_mut().push(Event::Pointer(event));
        }
        self.settle();
    }

    /// When input comes, on the frames' clock, as the platform stamps it: by
    /// the test's clock, so that two presses are a double press or not at
    /// every run alike. Where the frames wait for a screen
    /// ([`TestApp::frames`]), it comes as they do, by the machine's.
    pub(super) fn input_time(&self) -> Duration {
        let engine = self.engine();
        Duration::from_nanos(if self.real_frames { engine.now() } else { engine.input_time() })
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

    fn key_of(keys: &str, layout: KeyboardLayout) -> Pressed {
        let chord = chord(keys).expect("a chord");
        pressed(chord.key, chord.text, layout)
    }

    #[test]
    fn a_pressed_key_carries_its_evdev_code_and_its_us_letter() {
        let undo = key_of("Ctrl+Z", KeyboardLayout::Us);
        assert_eq!((undo.code, undo.latin), (44, Some('z')));
        assert_eq!(undo.key, Key::Character("z".to_owned()));
        let enter = key_of("Enter", KeyboardLayout::Us);
        assert_eq!((enter.code, enter.latin), (28, None));
        let five = key_of("5", KeyboardLayout::Us);
        assert_eq!((five.code, five.latin), (6, Some('5')));
    }

    #[test]
    fn a_russian_z_is_the_cyrillic_the_key_types_with_the_us_letter_beside_it() {
        let undo = key_of("Ctrl+Z", KeyboardLayout::Russian);
        assert_eq!(undo.key, Key::Character("я".to_owned()));
        assert_eq!((undo.code, undo.latin, undo.text), (44, Some('z'), None));
        let capital = key_of("Shift+Z", KeyboardLayout::Russian);
        assert_eq!(capital.key, Key::Character("Я".to_owned()));
        assert_eq!(capital.text.as_deref(), Some("Я"));
    }

    #[test]
    fn a_french_z_is_the_key_the_us_layout_calls_w() {
        let undo = key_of("Ctrl+Z", KeyboardLayout::French);
        assert_eq!(undo.key, Key::Character("z".to_owned()));
        assert_eq!((undo.code, undo.latin), (17, Some('w')));
    }

    #[test]
    fn a_typed_character_holds_shift_for_a_capital_and_a_mark_above_a_digit() {
        assert_eq!(typed('a').modifiers, held(false, false, false, false));
        assert_eq!(typed('A').modifiers, held(false, true, false, false));
        assert_eq!(typed('!').modifiers, held(false, true, false, false));
        assert_eq!(typed('A').text.as_deref(), Some("A"));
        assert_eq!(typed(' ').key, Key::Named(Named::Space));
        assert_eq!(typed(' ').text.as_deref(), Some(" "));
        assert_eq!(typed('\n').key, Key::Named(Named::Enter));
        assert_eq!(typed('\n').text, None);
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
