// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the keys say to the question, in the computer's layout or, after
//! Super+Space or the corner's button, in `us`: a wrong layout makes a right
//! passphrase wrong, and the header's may not be the one on this keyboard.
//!
//! [`Keys`] is pure. sessiond(8) reads keys by the same rules, with chords
//! and sticky keys of a session that is not there yet.

use input::abi::{
    KEY_BACKSPACE, KEY_CAPSLOCK, KEY_ENTER, KEY_ESC, KEY_KPENTER, KEY_LEFTALT, KEY_LEFTCTRL,
    KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_POWER, KEY_RIGHTALT, KEY_RIGHTCTRL, KEY_RIGHTMETA,
    KEY_RIGHTSHIFT, KEY_SPACE, KEY_TAB,
};
use keymap::{Dead, Keymap, Sym};

/// A key, as the question takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Char(char),
    Enter,
    Tab,
    BackTab,
    Backspace,
    /// Escape, Ctrl+U or Ctrl+C.
    Clear,
    /// The layout changed.
    Switch,
    CapsLock(bool),
    PowerOff,
}

/// The modifier keys.
const MODIFIERS: [u16; 8] = [
    KEY_LEFTSHIFT,
    KEY_RIGHTSHIFT,
    KEY_LEFTCTRL,
    KEY_RIGHTCTRL,
    KEY_LEFTALT,
    KEY_RIGHTALT,
    KEY_LEFTMETA,
    KEY_RIGHTMETA,
];

/// The keys, in one of the layouts.
pub struct Keys {
    /// The computer's, and `us` if it is another.
    layouts: Vec<Keymap>,
    current: usize,
    held: Vec<u16>,
    caps: bool,
    /// An accent that waits for its letter.
    dead: Option<Dead>,
}

impl Keys {
    /// Keys read by the layout `name`, as the header has it: empty or one
    /// that is not built in is `us`.
    pub fn new(name: &str) -> Keys {
        let own = Keymap::builtin(name).filter(|_| name != keymap::DEFAULT);
        if own.is_none() && !name.is_empty() && name != keymap::DEFAULT {
            // A person's own layout is on the root, which is still locked.
            println!("unlock-root: no layout {name} before the disk is open: the keys type in us");
        }
        let layouts = own.into_iter().chain([Keymap::us()]).collect();
        Keys { layouts, current: 0, held: Vec::new(), caps: false, dead: None }
    }

    /// The layout's name.
    pub fn layout(&self) -> &str {
        &self.layouts[self.current].name
    }

    /// Takes the other layout, if there is another.
    pub fn switch(&mut self) {
        self.current = (self.current + 1) % self.layouts.len();
        self.dead = None;
    }

    /// Nothing is held: events were lost, or the screens went away.
    pub fn let_go(&mut self) {
        self.held.clear();
        self.dead = None;
    }

    /// What the key `code` comes to, which is down for a `value` of 1,
    /// repeats for 2 and went up for 0.
    pub fn key(&mut self, code: u16, value: i32) -> Option<Press> {
        if MODIFIERS.contains(&code) {
            self.held.retain(|&held| held != code);
            if value != 0 {
                self.held.push(code);
            }
            return None;
        }
        if value == 0 {
            return None;
        }
        let holds = |codes: &[u16]| codes.iter().any(|code| self.held.contains(code));
        let altgr = self.layouts[self.current].altgr && holds(&[KEY_RIGHTALT]);
        let alt = holds(&[KEY_LEFTALT]) || (holds(&[KEY_RIGHTALT]) && !altgr);
        let (ctrl, logo) =
            (holds(&[KEY_LEFTCTRL, KEY_RIGHTCTRL]), holds(&[KEY_LEFTMETA, KEY_RIGHTMETA]));
        let shift = holds(&[KEY_LEFTSHIFT, KEY_RIGHTSHIFT]);
        let first = value == 1;
        match code {
            KEY_SPACE if logo => first.then(|| {
                self.switch();
                Press::Switch
            }),
            KEY_CAPSLOCK => first.then(|| {
                self.caps = !self.caps;
                Press::CapsLock(self.caps)
            }),
            KEY_POWER => first.then_some(Press::PowerOff),
            KEY_ENTER | KEY_KPENTER => first.then_some(Press::Enter),
            KEY_ESC => first.then_some(Press::Clear),
            KEY_TAB => first.then_some(if shift { Press::BackTab } else { Press::Tab }),
            KEY_BACKSPACE => Some(Press::Backspace),
            _ if ctrl => {
                let sym = self.layouts[self.current].sym(code, false, false, false);
                matches!(sym, Sym::Char('u' | 'c')).then_some(Press::Clear)
            }
            _ if alt || logo => None,
            _ => self.character(code, shift, altgr),
        }
    }

    fn character(&mut self, code: u16, shift: bool, altgr: bool) -> Option<Press> {
        match self.layouts[self.current].sym(code, shift, altgr, self.caps) {
            Sym::Char(typed) => {
                let typed = match self.dead.take() {
                    Some(accent) if typed == ' ' => accent.spacing(),
                    Some(accent) => keymap::compose(accent, typed).unwrap_or(typed),
                    None => typed,
                };
                Some(Press::Char(typed))
            }
            Sym::Dead(accent) => {
                self.dead = Some(accent);
                None
            }
            Sym::None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use input::abi::{KEY_A, KEY_Q, KEY_U, KEY_Y, KEY_Z};

    use super::*;

    fn tap(keys: &mut Keys, code: u16) -> Option<Press> {
        let pressed = keys.key(code, 1);
        keys.key(code, 0);
        pressed
    }

    #[test]
    fn super_space_switches_to_us_and_back() {
        let mut keys = Keys::new("de");
        assert_eq!(keys.layout(), "German");
        assert_eq!(tap(&mut keys, KEY_Y), Some(Press::Char('z')));
        keys.key(KEY_LEFTMETA, 1);
        assert_eq!(tap(&mut keys, KEY_SPACE), Some(Press::Switch));
        keys.key(KEY_LEFTMETA, 0);
        assert_eq!(tap(&mut keys, KEY_Y), Some(Press::Char('y')));
        assert_eq!(keys.layout(), "English (US)");
        keys.switch();
        assert_eq!(tap(&mut keys, KEY_Z), Some(Press::Char('y')));
        // A space alone is a character.
        assert_eq!(tap(&mut keys, KEY_SPACE), Some(Press::Char(' ')));
    }

    #[test]
    fn with_us_or_a_layout_that_is_not_built_in_there_is_one() {
        for name in ["", "us", "mine"] {
            let mut keys = Keys::new(name);
            keys.switch();
            assert_eq!(keys.layout(), "English (US)", "{name}");
        }
    }

    #[test]
    fn modifiers_caps_lock_and_clearing() {
        let mut keys = Keys::new("fr");
        assert_eq!(tap(&mut keys, KEY_A), Some(Press::Char('q')));
        assert_eq!(tap(&mut keys, KEY_CAPSLOCK), Some(Press::CapsLock(true)));
        assert_eq!(tap(&mut keys, KEY_Q), Some(Press::Char('A')));
        keys.key(KEY_LEFTCTRL, 1);
        assert_eq!(tap(&mut keys, KEY_U), Some(Press::Clear));
        assert_eq!(tap(&mut keys, KEY_A), None);
        keys.let_go();
        assert_eq!(tap(&mut keys, KEY_BACKSPACE), Some(Press::Backspace));
        assert_eq!(tap(&mut keys, KEY_POWER), Some(Press::PowerOff));
    }
}
