// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's table of keys by the keys of one keyboard: what a press
//! is, looked up by the Linux code of the key and the modifiers held.
//!
//! A letter is the key that types it in the person's layout, and one that
//! the layout does not type, as in a layout of another script, the key that
//! does in the layout *us*. A digit is the key of its place in the row. Plus
//! and Minus are the keys that type them, those of the number pad and those
//! that do in the layout *us*, which are the consoles' keys for the size of
//! their text (consoled(8)). The key above Tab is that key, whatever it types.

use desktop_keys::{self as written, Held, Special};
use input::abi::{
    KEY_1, KEY_BRIGHTNESS_CYCLE, KEY_BRIGHTNESS_ZERO, KEY_BRIGHTNESSDOWN, KEY_BRIGHTNESSUP,
    KEY_GRAVE, KEY_KPMINUS, KEY_KPPLUS, KEY_MUTE, KEY_NEXTSONG, KEY_NUMLOCK, KEY_PLAYPAUSE,
    KEY_PREVIOUSSONG, KEY_SLEEP, KEY_SYSRQ, KEY_TOUCHPAD_TOGGLE, KEY_VOLUMEDOWN, KEY_VOLUMEUP,
};
use keymap::Keymap;
use smithay::input::keyboard::ModifiersState;
use window_protocols::shell::{Key, Shot};

use super::{Aid, Ask, Chord, Does, does, key_typing};
use crate::global_shortcuts::{Chord as Keys, code_of};

/// The key F21, Linux's code: what most laptops' touchpad key sends,
/// which Linux's keymaps take as the touchpad's key. Kept here, as
/// windowd alone has a use for it.
pub(super) const KEY_F21: u16 = 191;

/// A key that does something.
#[derive(Clone, Copy, Debug)]
struct Entry {
    keys: Keys,
    /// Whether the key does it whatever is held.
    whatever: bool,
    /// Whether nobody changes the key.
    fixed: bool,
    does: Does,
    /// The number of the key in its row, or of the person's own in their
    /// list.
    number: u32,
}

/// The keys of the desktop on one keyboard, in the order in which a press is
/// looked up.
#[derive(Clone, Debug)]
pub struct Table {
    written: written::Table,
    entries: Vec<Entry>,
    /// The keys as built that a change left to nothing.
    freed: Vec<Keys>,
}

/// The codes of the keys that `key` is in the layout `typing`: none for
/// Super alone, and for a character that no key types.
fn codes(key: written::Key, typing: &Keymap) -> Vec<u16> {
    let us = || Keymap::builtin(keymap::DEFAULT).unwrap_or_default();
    let typed = |typing: &Keymap, character| {
        let key = key_typing(typing, character, false);
        key.filter(|(.., altgr)| !altgr).map(|(code, ..)| code)
    };
    match key {
        written::Key::Alone => Vec::new(),
        written::Key::Digit(digit) => vec![KEY_1 + u16::from((digit + 9) % 10)],
        written::Key::AboveTab => vec![KEY_GRAVE],
        written::Key::Named(named) => vec![code_of(named)],
        written::Key::Character(sign @ ('+' | '-')) => {
            let pad = if sign == '+' { KEY_KPPLUS } else { KEY_KPMINUS };
            [typed(typing, sign), typed(&us(), sign), Some(pad)].into_iter().flatten().collect()
        }
        written::Key::Character(character) => {
            typed(typing, character).or_else(|| typed(&us(), character)).into_iter().collect()
        }
        written::Key::Special(special) => match special {
            Special::Print => vec![KEY_SYSRQ],
            Special::NumLock => vec![KEY_NUMLOCK],
            Special::VolumeUp => vec![KEY_VOLUMEUP],
            Special::VolumeDown => vec![KEY_VOLUMEDOWN],
            Special::Mute => vec![KEY_MUTE],
            Special::PlayPause => vec![KEY_PLAYPAUSE],
            Special::NextTrack => vec![KEY_NEXTSONG],
            Special::PreviousTrack => vec![KEY_PREVIOUSSONG],
            Special::BrightnessUp => vec![KEY_BRIGHTNESSUP],
            Special::BrightnessDown => vec![KEY_BRIGHTNESSDOWN],
            Special::BrightnessCycle => vec![KEY_BRIGHTNESS_CYCLE],
            Special::BrightnessZero => vec![KEY_BRIGHTNESS_ZERO],
            Special::Touchpad => vec![KEY_TOUCHPAD_TOGGLE, KEY_F21],
            Special::Sleep => vec![KEY_SLEEP],
        },
    }
}

/// The keys of the keyboard that `keys` are in the layout `typing`.
fn on(typing: &Keymap, keys: written::Keys) -> impl Iterator<Item = Keys> {
    let written::Keys { logo, ctrl, alt, shift, key } = keys;
    codes(key, typing).into_iter().map(move |code| Keys { code, ctrl, alt, logo, shift })
}

impl Table {
    /// The table `written` on a keyboard of the layout `typing`.
    pub fn new(written: written::Table, typing: &Keymap) -> Table {
        let entry = |held: &Held| {
            let does = match held.row {
                None => Does::Desktop(Key::Own),
                Some(row) => match row.does {
                    written::Does::Desktop(key) => Does::Desktop(key),
                    // A test holds each such row to an arm.
                    written::Does::Server => does(row.id)?,
                },
            };
            let written::Keys { logo, ctrl, alt, key, .. } = held.keys;
            let media = matches!(key, written::Key::Special(special) if special.is_media());
            let whatever = media && !(logo || ctrl || alt);
            let fixed = held.row.is_some_and(|row| row.change == written::Change::Never);
            let number = held.number;
            let entry = move |keys| Entry { keys, whatever, fixed, does, number };
            Some(on(typing, held.keys).map(entry))
        };
        let entries = written.held().iter().filter_map(entry).flatten().collect();
        let freed = written.freed().into_iter().flat_map(|keys| on(typing, keys)).collect();
        Table { written, entries, freed }
    }

    /// The table as built.
    pub fn built(typing: &Keymap) -> Table {
        Table::new(written::Table::default(), typing)
    }

    /// Whether it is that of `written`.
    pub fn is_of(&self, written: &written::Table) -> bool {
        self.written == *written
    }

    /// What pressing the key of Linux code `code` is while the modifiers are
    /// `held`, with the number of the key in its row.
    fn pressed(&self, held: &ModifiersState, code: u16) -> Option<(Does, u32)> {
        let exact = self.entries.iter().find(|entry| entry.keys.is(held, code));
        let whatever =
            || self.entries.iter().find(|entry| entry.whatever && entry.keys.code == code);
        exact.or_else(whatever).map(|entry| (entry.does, entry.number))
    }

    /// What pressing the key asks of windowd, if it is a chord.
    pub fn chord(&self, held: &ModifiersState, code: u16) -> Option<Chord> {
        match self.pressed(held, code)? {
            (Does::Chord(Chord::Console(_)), number) => Some(Chord::Console(number)),
            (Does::Chord(chord), _) => Some(chord),
            _ => None,
        }
    }

    /// What pressing the key asks of the desktop's aids, if anything. Mouse
    /// keys are [`Table::turns_mouse_keys`]'s to say.
    pub fn aid(&self, held: &ModifiersState, code: u16) -> Option<Aid> {
        match self.pressed(held, code)? {
            (Does::Aid(aid), _) if aid != Aid::MouseKeys => Some(aid),
            _ => None,
        }
    }

    /// Whether pressing the key turns mouse keys on or off (ADR 0893): as
    /// built Num Lock with Alt and the left Shift, the chord other systems
    /// have for it. `left_shift` is whether that key is down: with the right
    /// one it is another chord there.
    pub fn turns_mouse_keys(&self, held: &ModifiersState, code: u16, left_shift: bool) -> bool {
        let is_its = matches!(self.pressed(held, code), Some((Does::Aid(Aid::MouseKeys), _)));
        is_its && (left_shift || code != KEY_NUMLOCK || !held.shift)
    }

    /// What pressing the key asks of the window manager, if anything.
    pub fn ask(&self, held: &ModifiersState, code: u16) -> Option<Ask> {
        match self.pressed(held, code)? {
            (Does::Ask(ask), _) => Some(ask),
            _ => None,
        }
    }

    /// What pressing the key is to desktopd, if it is one of its keys, with
    /// the number of the button of the taskbar or of the person's own key,
    /// for a switch between the windows how many it goes on, or 0 for a key
    /// that is for none. `rests` is whether no window has the keyboard.
    pub fn desktop(&self, held: &ModifiersState, code: u16, rests: bool) -> Option<(Key, i32)> {
        match self.pressed(held, code)? {
            (Does::Desktop(key), number) => Some((key, number.cast_signed())),
            (Does::Ask(Ask::Next), _) => Some((Key::Switch, 1)),
            (Does::Ask(Ask::Previous), _) => Some((Key::Switch, -1)),
            (Does::SwitchApp { back }, _) => Some((Key::SwitchApp, if back { -1 } else { 1 })),
            // What closes a window asks to leave while there is none.
            (Does::Ask(Ask::Close), _) if rests => Some((Key::Leave, 0)),
            _ => None,
        }
    }

    /// How many windows pressing the key goes on in a switch between them,
    /// of all or of one app's, if it is a key of one.
    pub fn switches(&self, held: &ModifiersState, code: u16) -> Option<i32> {
        match self.desktop(held, code, false)? {
            (Key::Switch | Key::SwitchApp, on) => Some(on),
            _ => None,
        }
    }

    /// Whether pressing the key looks through the windows.
    pub fn looks(&self, held: &ModifiersState, code: u16) -> bool {
        matches!(self.pressed(held, code), Some((Does::Look, _)))
    }

    /// What pressing the key takes a picture of, if it takes one (ADR 1211).
    pub fn picture(&self, held: &ModifiersState, code: u16) -> Option<Shot> {
        match self.pressed(held, code)? {
            (Does::Picture(shot), _) => Some(shot),
            _ => None,
        }
    }

    /// Whether Super pressed and let go alone does something.
    pub fn super_alone(&self) -> bool {
        self.written.shown("super_menu").is_some()
    }

    /// Whether pressing the key is what nobody changes, as a person gets out
    /// of trouble with it: no program has it, whatever it asks for.
    pub fn is_fixed(&self, held: &ModifiersState, code: u16) -> bool {
        self.entries.iter().any(|entry| entry.fixed && entry.keys.is(held, code))
    }

    /// Whether the desktop has a use for pressing the key.
    pub fn keeps(&self, held: &ModifiersState, code: u16) -> bool {
        self.pressed(held, code).is_some()
    }

    /// Whether `keys` are such as the desktop is built with and a change has
    /// left to nothing.
    pub fn freed(&self, keys: Keys) -> bool {
        self.freed.iter().any(|freed| freed.clashes(keys))
    }

    /// The keys of the row `id` in words, `built` for those it is built
    /// with. None for a row that has none now.
    pub fn words(&self, id: &str, built: &str) -> Option<String> {
        let shown = self.written.shown(id)?;
        let as_built = written::row(id).is_some_and(|row| row.keys[0] == shown);
        Some(if as_built { built.to_owned() } else { shown })
    }
}

#[cfg(test)]
mod tests {
    use input::abi::{
        KEY_2, KEY_6, KEY_A, KEY_DELETE, KEY_EQUAL, KEY_ESC, KEY_F1, KEY_F9, KEY_F12, KEY_J, KEY_K,
        KEY_L, KEY_LEFTMETA, KEY_MINUS, KEY_Q, KEY_R, KEY_SPACE, KEY_TAB, KEY_U, KEY_W,
    };

    use super::super::typing;
    use super::*;

    /// Super held alone.
    fn logo() -> ModifiersState {
        ModifiersState { logo: true, ..ModifiersState::default() }
    }

    fn changed(changes: &[(&str, &str)]) -> Table {
        let (written, mistakes) = written::Table::new(changes.iter().copied());
        assert_eq!(mistakes, []);
        Table::new(written, &typing("us"))
    }

    #[test]
    fn windowd_does_something_for_each_row_that_is_its_own() {
        for row in written::TABLE {
            let own = row.does == written::Does::Server;
            assert_eq!(does(row.id).is_some(), own, "{}", row.id);
        }
    }

    #[test]
    fn a_changed_key_does_what_the_row_does_and_the_one_before_nothing() {
        let table = changed(&[("clear", "Super+U"), ("lock", ""), ("app", "Ctrl+Alt+1")]);
        assert_eq!(table.ask(&logo(), KEY_U), Some(Ask::Clear));
        assert!(!table.keeps(&logo(), input::abi::KEY_D) && !table.keeps(&logo(), KEY_L));
        let ctrl_alt = ModifiersState { ctrl: true, alt: true, ..Default::default() };
        assert_eq!(table.desktop(&ctrl_alt, KEY_2, false), Some((Key::App, 2)));
        assert_eq!(table.desktop(&logo(), KEY_2, false), None);
        assert_eq!(table.words("clear", "Super+D").as_deref(), Some("Super+U"));
        assert_eq!(table.words("lock", "Super+L"), None);
        assert_eq!(table.words("mouse_keys", "Alt+Left Shift+Num Lock").unwrap().len(), 23);
    }

    #[test]
    fn what_shows_the_windows_follows_a_changed_key() {
        let table = changed(&[
            ("switch", "Super+J"),
            ("switch_back", "Super+K"),
            ("switch_app", "F9"),
            ("look_through", "Ctrl+Alt+L"),
            ("spread", "F12"),
            ("picture_part", "Super+Q"),
        ]);
        let (logo, none) = (logo(), ModifiersState::default());
        let alt = ModifiersState { alt: true, ..none };
        let at = |held, code| table.desktop(held, code, false);
        assert_eq!(at(&logo, KEY_J), Some((Key::Switch, 1)));
        assert_eq!(at(&logo, KEY_K), Some((Key::Switch, -1)));
        assert_eq!(at(&none, KEY_F9), Some((Key::SwitchApp, 1)));
        assert_eq!(at(&none, KEY_F12), Some((Key::Spread, 0)));
        assert_eq!(
            (table.switches(&logo, KEY_K), table.switches(&none, KEY_F9)),
            (Some(-1), Some(1))
        );
        for (held, code) in [(&alt, KEY_TAB), (&alt, KEY_GRAVE), (&logo, KEY_W)] {
            assert_eq!((at(held, code), table.switches(held, code)), (None, None), "{code}");
        }
        assert!(table.looks(&ModifiersState { ctrl: true, ..alt }, KEY_L));
        assert!(!table.looks(&logo, KEY_SPACE));
        assert_eq!(table.picture(&logo, KEY_Q), Some(Shot::Part));
        assert_eq!(table.picture(&none, KEY_SYSRQ), None);
    }

    #[test]
    fn a_letter_is_the_key_that_types_it_and_a_digit_the_key_of_its_place() {
        let french = Table::built(&typing("fr"));
        assert_eq!(french.aid(&logo(), KEY_Q), Some(Aid::Card));
        assert_eq!(french.aid(&logo(), KEY_A), None);
        assert_eq!(french.desktop(&logo(), KEY_6, false), Some((Key::App, 6)));
        let alt = ModifiersState { alt: true, ..ModifiersState::default() };
        assert_eq!(french.desktop(&alt, KEY_GRAVE, false), Some((Key::SwitchApp, 1)));
        // Minus is the 6 there. The key of the consoles is still one.
        for (code, out) in [(KEY_MINUS, true), (KEY_KPMINUS, true), (KEY_EQUAL, false)] {
            assert_eq!(french.aid(&logo(), code), Some(Aid::Magnify { out }), "{code}");
        }
    }

    #[test]
    fn a_media_key_is_itself_whatever_is_held_unless_the_chord_is_another_row_s() {
        let table = changed(&[("clear", "Super+BrightnessUp"), ("lock", "F9")]);
        let brighter = Some(Chord::Brightness(crate::screen_link::Step::Up));
        assert_eq!(table.chord(&ModifiersState::default(), KEY_BRIGHTNESSUP), brighter);
        let shift = ModifiersState { shift: true, ..Default::default() };
        assert_eq!(table.chord(&shift, KEY_BRIGHTNESSUP), brighter);
        assert_eq!(table.ask(&logo(), KEY_BRIGHTNESSUP), Some(Ask::Clear));
        // A function key is itself alone.
        assert_eq!(table.chord(&ModifiersState::default(), KEY_F9), Some(Chord::Lock));
        assert_eq!(table.chord(&shift, KEY_F9), None);
    }

    #[test]
    fn what_a_person_gets_out_of_trouble_with_is_fixed_and_no_other_key() {
        let table = changed(&[("lock", "Super+Q")]);
        let ctrl_alt = ModifiersState { ctrl: true, alt: true, ..Default::default() };
        let and_shift = ModifiersState { shift: true, ..ctrl_alt };
        assert!(table.is_fixed(&logo(), KEY_ESC) && table.is_fixed(&and_shift, KEY_R));
        for code in [KEY_F1, KEY_F12, KEY_DELETE] {
            assert!(table.is_fixed(&ctrl_alt, code), "{code}");
        }
        assert!(!table.is_fixed(&logo(), KEY_Q) && !table.is_fixed(&ctrl_alt, KEY_R));
    }

    #[test]
    fn super_alone_is_turned_off_by_a_change() {
        assert!(changed(&[]).super_alone() && !changed(&[("super_menu", "")]).super_alone());
        assert!(!changed(&[]).keeps(&ModifiersState::default(), KEY_LEFTMETA));
    }
}
