// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A shortcut's key as windowd knows it: the keys of the keyboard that
//! make it, and the reasons a key cannot be one.
//!
//! A program writes a key as DukUI's `#[command(shortcut = ..)]` does
//! (`Ctrl+Alt+Space`), by the one file that reads it for the derive, the
//! desktop's own table and here (`desktop_keys::shortcut`), so that a key
//! reads the same wherever it is written. windowd finds the key of the person's layout
//! that types a character, and keeps the Linux code of that key: a press
//! is matched by code and by the modifiers held, never by what it types.
//! [`Chord::refusal`] says why a chord is not to be had: it is typed
//! with, the window server or the desktop keeps it, or another
//! program holds it.

use desktop_keys::shortcut::{self, Key, Named, Shortcut};
use input::abi::{
    KEY_BACKSPACE, KEY_CAPSLOCK, KEY_DELETE, KEY_DOWN, KEY_END, KEY_ENTER, KEY_ESC, KEY_F1,
    KEY_F11, KEY_F12, KEY_F13, KEY_GRAVE, KEY_HOME, KEY_INSERT, KEY_LEFT, KEY_LEFTALT,
    KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_PAGEDOWN, KEY_PAGEUP, KEY_RIGHT, KEY_RIGHTALT, KEY_RIGHTCTRL,
    KEY_RIGHTSHIFT, KEY_SPACE, KEY_TAB, KEY_UP,
};
use keymap::{Keymap, Sym};
use smithay::input::keyboard::ModifiersState;
use window_protocols::global_shortcuts::Reason;

use crate::keys;

/// The keys of the keyboard that make a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    /// Linux's code of the key that is pressed with the modifiers.
    pub code: u16,
    /// Whether Ctrl is held.
    pub ctrl: bool,
    /// Whether Alt is held.
    pub alt: bool,
    /// Whether Super is held.
    pub logo: bool,
    /// Whether Shift is held; `None` for a character with no case,
    /// which the layout types with Shift or without.
    pub shift: Option<bool>,
}

/// A key as it was written, and the keys it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    /// The key as windowd keeps and tells it: modifiers in the order
    /// Ctrl, Alt, Shift, Super, then the key.
    pub written: String,
    /// The keys.
    pub chord: Chord,
}

/// The code of the key a named key is.
pub fn code_of(named: Named) -> u16 {
    match named {
        Named::Enter => KEY_ENTER,
        Named::Tab => KEY_TAB,
        Named::Space => KEY_SPACE,
        Named::Backspace => KEY_BACKSPACE,
        Named::Delete => KEY_DELETE,
        Named::Escape => KEY_ESC,
        Named::Left => KEY_LEFT,
        Named::Right => KEY_RIGHT,
        Named::Up => KEY_UP,
        Named::Down => KEY_DOWN,
        Named::Home => KEY_HOME,
        Named::End => KEY_END,
        Named::PageUp => KEY_PAGEUP,
        Named::PageDown => KEY_PAGEDOWN,
        Named::Insert => KEY_INSERT,
        // F1 to F10 and F13 to F24 are in a row; F11 and F12 are not.
        Named::F(number @ 1..=10) => KEY_F1 + u16::from(number - 1),
        Named::F(11) => KEY_F11,
        Named::F(12) => KEY_F12,
        Named::F(number) => KEY_F13 + u16::from(number - 13),
    }
}

/// The named key of the key with the code `code`.
fn named_of(code: u16) -> Option<Named> {
    let named = [
        Named::Enter,
        Named::Tab,
        Named::Space,
        Named::Backspace,
        Named::Delete,
        Named::Escape,
        Named::Left,
        Named::Right,
        Named::Up,
        Named::Down,
        Named::Home,
        Named::End,
        Named::PageUp,
        Named::PageDown,
        Named::Insert,
    ];
    let functions = (1..=24).map(Named::F);
    named.into_iter().chain(functions).find(|named| code_of(*named) == code)
}

/// The name of a named key as a shortcut writes it.
fn name_of(named: Named) -> String {
    match named {
        Named::Enter => "Enter".to_owned(),
        Named::Tab => "Tab".to_owned(),
        Named::Space => "Space".to_owned(),
        Named::Backspace => "Backspace".to_owned(),
        Named::Delete => "Delete".to_owned(),
        Named::Escape => "Escape".to_owned(),
        Named::Left => "Left".to_owned(),
        Named::Right => "Right".to_owned(),
        Named::Up => "Up".to_owned(),
        Named::Down => "Down".to_owned(),
        Named::Home => "Home".to_owned(),
        Named::End => "End".to_owned(),
        Named::PageUp => "PageUp".to_owned(),
        Named::PageDown => "PageDown".to_owned(),
        Named::Insert => "Insert".to_owned(),
        Named::F(number) => format!("F{number}"),
    }
}

/// `shortcut` as windowd writes a key.
fn spelled(shortcut: &Shortcut) -> String {
    let held = shortcut.modifiers;
    let mut parts: Vec<String> = Vec::new();
    for (on, name) in [(held.control, "Ctrl"), (held.alt, "Alt"), (held.shift, "Shift")] {
        if on {
            parts.push(name.to_owned());
        }
    }
    if held.logo {
        parts.push("Super".to_owned());
    }
    parts.push(match shortcut.key {
        Key::Named(named) => name_of(named),
        Key::Character(character) => character.to_uppercase().collect(),
    });
    parts.join("+")
}

/// Whether `code` is one of the keys that change what other keys mean
/// and that a shortcut holds down: a Ctrl, an Alt or a Shift.
fn is_held_with(chord: Chord, code: u16) -> bool {
    let ctrl = chord.ctrl && matches!(code, KEY_LEFTCTRL | KEY_RIGHTCTRL);
    let alt = chord.alt && matches!(code, KEY_LEFTALT | KEY_RIGHTALT);
    let shift = chord.shift == Some(true) && matches!(code, KEY_LEFTSHIFT | KEY_RIGHTSHIFT);
    let logo = chord.logo && keys::is_super(code);
    ctrl || alt || shift || logo
}

impl Chord {
    /// Whether pressing the key `code` with `held` held down is this
    /// chord.
    pub fn is(self, held: &ModifiersState, code: u16) -> bool {
        self.code == code
            && self.ctrl == held.ctrl
            && self.alt == held.alt
            && self.logo == held.logo
            && self.shift.is_none_or(|shift| shift == held.shift)
    }

    /// Whether letting go of the key `code` ends a press of this chord:
    /// the key itself, or a modifier it needs.
    pub fn ends_with(self, code: u16) -> bool {
        self.code == code || is_held_with(self, code)
    }

    /// Whether the two are the same keys, or one of them takes the
    /// other's whichever way Shift is.
    pub fn clashes(self, other: Chord) -> bool {
        let shift = match (self.shift, other.shift) {
            (Some(one), Some(other)) => one == other,
            _ => true,
        };
        shift
            && self.code == other.code
            && self.ctrl == other.ctrl
            && self.alt == other.alt
            && self.logo == other.logo
    }

    /// The modifiers held with the chord, as one of its two Shifts.
    fn held(self, shift: bool) -> ModifiersState {
        ModifiersState {
            ctrl: self.ctrl,
            alt: self.alt,
            logo: self.logo,
            shift,
            ..ModifiersState::default()
        }
    }

    /// Whether the chord is one windowd or the desktop keeps for
    /// themselves: each of the desktop's `table` as the person has it, the
    /// desktop's Super keys but those a change has left to nothing, Alt and
    /// the key above Tab, the screen reader's keys, and the secure key.
    fn is_kept(self, table: &keys::Table) -> bool {
        let shifts = self.shift.map_or(vec![false, true], |shift| vec![shift]);
        let keyed = shifts.into_iter().any(|shift| {
            let down = |key: u16| {
                (self.ctrl && matches!(key, KEY_LEFTCTRL | KEY_RIGHTCTRL))
                    || (self.alt && matches!(key, KEY_LEFTALT | KEY_RIGHTALT))
            };
            table.keeps(&self.held(shift), self.code) || keys::secure(self.code, down)
        });
        // The reader key is Caps Lock or Insert, and what is pressed
        // with it is the reader's whatever it is (ADR 0884). The
        // desktop's shell keeps every Super key that has no Ctrl or
        // Alt with it (Super+D, Super+Tab, Super+B and the rest), and
        // Alt with the key above Tab switches among one app's windows.
        let reader = matches!(self.code, KEY_CAPSLOCK | KEY_INSERT);
        let shell = self.logo && !self.ctrl && !self.alt && !table.freed(self);
        let same_app = self.alt && !self.ctrl && !self.logo && self.code == KEY_GRAVE;
        keyed || reader || shell || same_app
    }

    /// Why the chord cannot be a shortcut beside the desktop's `table`, if
    /// it cannot, apart from a key another program holds. A key with no
    /// Ctrl, Alt or Super is typed with and would take what a person types
    /// in every program.
    pub fn refusal(self, table: &keys::Table) -> Option<Reason> {
        if !(self.ctrl || self.alt || self.logo) {
            return Some(Reason::Types);
        }
        self.is_kept(table).then_some(Reason::Kept)
    }
}

/// Reads and writes keys for the keys of one keyboard layout.
#[derive(Clone, Debug)]
pub struct Layout {
    typing: Keymap,
}

impl Layout {
    /// The keys of the layout `typing`.
    pub fn new(typing: Keymap) -> Layout {
        Layout { typing }
    }

    /// The key `written` writes, as one chord.
    ///
    /// # Errors
    ///
    /// [`Reason::InvalidKey`] when `written` is no key, is a sequence of
    /// chords, or names a character no key of the layout types without
    /// AltGr.
    pub fn read(&self, written: &str) -> Result<Parsed, Reason> {
        let chords = shortcut::parse_sequence(written).map_err(|_| Reason::InvalidKey)?;
        let [shortcut] = chords[..] else { return Err(Reason::InvalidKey) };
        let code = match shortcut.key {
            Key::Named(named) => code_of(named),
            Key::Character(character) => {
                let typed = keys::key_typing(&self.typing, character, false);
                match typed.ok_or(Reason::InvalidKey)? {
                    (code, _, false) => code,
                    (_, _, true) => return Err(Reason::InvalidKey),
                }
            }
        };
        let held = shortcut.modifiers;
        // A character with no case is typed with Shift or without as
        // the layout has it, and the shortcut does not say which.
        let shift = shortcut.key.takes_shift().then_some(held.shift);
        let chord = Chord { code, ctrl: held.control, alt: held.alt, logo: held.logo, shift };
        Ok(Parsed { written: spelled(&shortcut), chord })
    }

    /// The shortcut the press of the key `code` with `held` held down
    /// is, as the person's layout types it, if a key has one.
    pub fn pressed(&self, held: &ModifiersState, code: u16) -> Option<Parsed> {
        let key = match named_of(code) {
            Some(named) => Key::Named(named),
            None => match self.typing.sym(code, held.shift, false, false) {
                Sym::Char(character) => Key::Character(character.to_lowercase().next()?),
                Sym::None | Sym::Dead(_) => return None,
            },
        };
        let shift = held.shift && key.takes_shift();
        let modifiers =
            shortcut::Modifiers { control: held.ctrl, alt: held.alt, shift, logo: held.logo };
        self.read(&spelled(&Shortcut { modifiers, key })).ok()
    }
}

/// Whether `text` is one chord that reads as a key, whatever the
/// layout: the test of what a settings file holds.
pub fn is_key(text: &str) -> bool {
    shortcut::parse_sequence(text).is_ok_and(|chords| chords.len() == 1)
}

#[cfg(test)]
mod tests {
    use input::abi::KEY_F24;

    use super::*;

    fn layout() -> Layout {
        Layout::new(keys::typing("us"))
    }

    /// The desktop's keys as built.
    fn built() -> keys::Table {
        keys::Table::built(&keys::typing("us"))
    }

    fn held(ctrl: bool, alt: bool, shift: bool, logo: bool) -> ModifiersState {
        ModifiersState { ctrl, alt, shift, logo, ..ModifiersState::default() }
    }

    #[test]
    fn a_key_is_read_to_the_code_of_the_key_and_written_in_one_way() {
        let read = layout().read("alt + ctrl + space").unwrap();
        assert_eq!(read.written, "Ctrl+Alt+Space");
        let chord =
            Chord { code: KEY_SPACE, ctrl: true, alt: true, logo: false, shift: Some(false) };
        assert_eq!(read.chord, chord);
        let read = layout().read("Meta+Shift+s").unwrap();
        assert_eq!(read.written, "Shift+Super+S");
        assert_eq!(read.chord.shift, Some(true));
        assert_eq!(layout().read("F13").unwrap().written, "F13");
        assert_eq!(layout().read("Ctrl+F11").unwrap().chord.code, KEY_F11);
        assert_eq!(layout().read("Ctrl+F24").unwrap().chord.code, KEY_F24);
    }

    #[test]
    fn a_character_with_no_case_is_pressed_with_shift_or_without_as_the_layout_has_it() {
        let plus = layout().read("Ctrl++").unwrap();
        assert_eq!(plus.written, "Ctrl++");
        assert_eq!(plus.chord.shift, None);
        assert!(plus.chord.is(&held(true, false, true, false), plus.chord.code));
        assert!(plus.chord.is(&held(true, false, false, false), plus.chord.code));
        let digit = layout().read("Ctrl+Shift+1").unwrap();
        assert_eq!(digit.written, "Ctrl+1");
    }

    #[test]
    fn what_is_no_key_or_is_more_than_one_chord_is_invalid() {
        for written in ["", "Ctrl+", "Hyper+A", "Ctrl+Foo", "Ctrl+K Ctrl+C", "Ctrl+Control+A"] {
            assert_eq!(layout().read(written), Err(Reason::InvalidKey), "{written}");
        }
        // A character that only AltGr types, in the layout that has
        // one such: the euro sign of US international's AltGr level.
        let intl = Layout::new(keys::typing("us-intl"));
        assert_eq!(intl.read("Ctrl+\u{20ac}"), Err(Reason::InvalidKey));
    }

    #[test]
    fn a_press_is_the_chord_with_the_same_code_and_modifiers_and_no_other() {
        let chord = layout().read("Ctrl+Alt+N").unwrap().chord;
        assert!(chord.is(&held(true, true, false, false), chord.code));
        assert!(!chord.is(&held(true, true, true, false), chord.code));
        assert!(!chord.is(&held(true, false, false, false), chord.code));
        assert!(!chord.is(&held(true, true, false, true), chord.code));
        assert!(!chord.is(&held(true, true, false, false), chord.code + 1));
    }

    #[test]
    fn the_key_and_each_modifier_of_a_chord_let_go_ends_it() {
        let chord = layout().read("Ctrl+Shift+N").unwrap().chord;
        for code in [chord.code, KEY_LEFTCTRL, KEY_RIGHTCTRL, KEY_LEFTSHIFT, KEY_RIGHTSHIFT] {
            assert!(chord.ends_with(code), "{code}");
        }
        assert!(!chord.ends_with(KEY_LEFTALT));
        assert!(!chord.ends_with(KEY_ESC));
        let chord = layout().read("Super+Ctrl+F13").unwrap().chord;
        assert!(chord.ends_with(input::abi::KEY_LEFTMETA));
        assert!(chord.ends_with(input::abi::KEY_RIGHTMETA));
    }

    #[test]
    fn a_key_the_person_pressed_is_written_as_a_program_would() {
        let pressed = |ctrl, shift, code| layout().pressed(&held(ctrl, true, shift, false), code);
        assert_eq!(pressed(true, false, KEY_SPACE).unwrap().written, "Ctrl+Alt+Space");
        assert_eq!(pressed(true, true, input::abi::KEY_A).unwrap().written, "Ctrl+Alt+Shift+A");
        assert_eq!(pressed(false, false, KEY_F12).unwrap().written, "Alt+F12");
        // Shift and the key that types a plus: Shift is the layout's.
        let plus = pressed(true, true, input::abi::KEY_EQUAL).unwrap();
        assert_eq!(plus.written, "Ctrl+Alt++");
        assert_eq!(plus.chord.shift, None);
    }

    #[test]
    fn a_chord_that_is_typed_with_is_refused() {
        let reason = |written: &str| layout().read(written).unwrap().chord.refusal(&built());
        for written in
            ["A", "Shift+A", "F5", "Shift+F1", "F13", "Shift+F24", "Space", "Shift+Up", "1"]
        {
            assert_eq!(reason(written), Some(Reason::Types), "{written}");
        }
        for written in ["Alt+F13", "Ctrl+A", "Alt+F5", "Super+Ctrl+F"] {
            assert_eq!(reason(written), None, "{written}");
        }
    }

    #[test]
    fn a_chord_the_window_server_or_the_desktop_keeps_is_refused() {
        let kept = |written: &str| layout().read(written).unwrap().chord.refusal(&built());
        let chords = [
            // keys.rs's `chord`: consoles, end, lock, terminal.
            "Ctrl+Alt+F1",
            "Ctrl+Alt+F6",
            "Ctrl+Alt+F12",
            "Ctrl+Alt+Backspace",
            "Ctrl+Alt+T",
            "Super+L",
            // The secure key.
            "Ctrl+Alt+Delete",
            "Ctrl+Alt+Shift+Delete",
            // `ask`: the window manager's.
            "Alt+Tab",
            "Alt+Shift+Tab",
            "Alt+F4",
            "Alt+Space",
            "Super+Left",
            "Super+Shift+Right",
            "Super+Ctrl+D",
            "Super+Ctrl+Left",
            // `aid`: the desktop's aids.
            "Super+Ctrl+C",
            "Super++",
            "Super+Escape",
            "Super+N",
            "Ctrl+Alt++",
            // The desktop's own Super keys, and Alt and the key above Tab.
            "Super+D",
            "Super+Tab",
            "Super+B",
            "Super+Shift+S",
            "Alt+`",
            // The screen reader's keys.
            "Ctrl+Insert",
            "Alt+Insert",
        ];
        for written in chords {
            assert_eq!(kept(written), Some(Reason::Kept), "{written}");
        }
    }

    #[test]
    fn a_chord_nothing_keeps_is_not_refused() {
        let kept = |written: &str| layout().read(written).unwrap().chord.refusal(&built());
        for written in [
            "Ctrl+Alt+Space",
            "Ctrl+Alt+N",
            "Ctrl+Shift+Space",
            "Super+Ctrl+X",
            "Ctrl+Alt+Shift+F7",
            "Alt+F13",
        ] {
            assert_eq!(kept(written), None, "{written}");
        }
    }

    #[test]
    fn a_key_a_change_gave_to_the_desktop_is_refused_and_one_it_freed_is_not() {
        let changes = [("lock", "Ctrl+Alt+N"), ("clear", "")];
        let (written, _) = desktop_keys::Table::new(changes);
        let table = keys::Table::new(written, &keys::typing("us"));
        let kept = |written: &str| layout().read(written).unwrap().chord.refusal(&table);
        assert_eq!(kept("Ctrl+Alt+N"), Some(Reason::Kept));
        assert_eq!((kept("Super+L"), kept("Super+D")), (None, None));
        // One that no row is built with is the desktop's still.
        assert_eq!(kept("Super+Tab"), Some(Reason::Kept));
    }

    #[test]
    fn two_chords_clash_when_a_press_could_be_either() {
        let read = |written: &str| layout().read(written).unwrap().chord;
        assert!(read("Ctrl+Alt+N").clashes(read("alt+control+n")));
        assert!(!read("Ctrl+Alt+N").clashes(read("Ctrl+Alt+Shift+N")));
        assert!(!read("Ctrl+Alt+N").clashes(read("Ctrl+Alt+M")));
        assert!(!read("Ctrl+Alt+N").clashes(read("Ctrl+N")));
        // A character with no case is pressed with Shift or without.
        assert!(read("Ctrl++").clashes(read("Ctrl++")));
        assert!(!read("Ctrl++").clashes(read("Ctrl+-")));
    }

    #[test]
    fn a_text_is_a_key_when_it_is_one_chord_that_reads() {
        assert!(is_key("Ctrl+Alt+Space"));
        assert!(!is_key("Ctrl+K Ctrl+C"));
        assert!(!is_key(""));
        assert!(!is_key("Hyper+A"));
    }
}
