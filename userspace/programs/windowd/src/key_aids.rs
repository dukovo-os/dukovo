// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sticky keys and slow keys in the desktop (ADR 0889), by the rules
//! the consoles have (the library `aids`).
//!
//! Both stand between the keyboards and everything that reads a key.
//! Slow keys come first: a key is no key until it has been held for
//! the delay, for the screen reader's key and windowd's chords as for
//! a program. Sticky keys come last, before the keyboard the programs
//! are told of.
//!
//! A modifier that sticky keys hold is held down for the programs: its
//! release is kept back until the next key has gone down, or, when it
//! is locked, until it is pressed again. So a program, and windowd's
//! own chords, see Ctrl held with C whether the person held both or
//! pressed one after the other, and nothing here knows what a chord
//! is.

use std::time::{Duration, Instant};

use aids::{Did, Modifier, SlowKeys, Sticky};
use input::abi::{PRESSED, RELEASED};

/// A key of Linux code `.0` that goes down, or up for `false`.
pub type Key = (u16, bool);

/// The keyboard's aids, and the keys they hold.
#[derive(Debug)]
pub struct KeyAids {
    slow: SlowKeys,
    sticky: Sticky,
    /// The modifier keys the person holds down.
    down: Vec<u16>,
    /// The modifier keys that are down for the programs though the
    /// person has let them go.
    stuck: Vec<u16>,
}

impl Default for KeyAids {
    fn default() -> KeyAids {
        KeyAids {
            slow: SlowKeys::default(),
            // Super is a modifier in the desktop.
            sticky: Sticky::new(true),
            down: Vec::new(),
            stuck: Vec::new(),
        }
    }
}

impl KeyAids {
    /// Whether sticky keys are on.
    #[cfg(test)]
    fn sticky(&self) -> bool {
        self.sticky.on()
    }

    /// Turns sticky keys on or off, if they are not so: the keys they
    /// held down go up.
    pub fn set_sticky(&mut self, on: bool) -> Vec<Key> {
        if on == self.sticky.on() {
            return Vec::new();
        }
        self.sticky.set(on);
        self.unstick(None)
    }

    /// Slow keys wait `delay` from now on, or are off.
    pub fn set_slow(&mut self, delay: Option<Duration>) {
        self.slow.set(delay);
    }

    /// A key of a keyboard went down or up at `at`: the keys that
    /// count now, which with slow keys is none for a key that goes
    /// down.
    pub fn waits(&mut self, (code, pressed): Key, at: Instant) -> Vec<Key> {
        let value = if pressed { PRESSED } else { RELEASED };
        let counts = self.slow.event(code, value, at);
        counts.into_iter().map(|(code, value)| (code, value != RELEASED)).collect()
    }

    /// The keys that have been held for slow keys' delay by `now`, and
    /// go down now.
    pub fn waited(&mut self, now: Instant) -> Vec<Key> {
        self.slow.tick(now).into_iter().map(|(code, _)| (code, true)).collect()
    }

    /// When the next key that is held counts, if one waits.
    pub fn deadline(&self) -> Option<Instant> {
        self.slow.deadline()
    }

    /// A key that counts went down or up: the keys the programs'
    /// keyboard is to be told of for it, in their order, and what
    /// sticky keys did.
    pub fn key(&mut self, (code, pressed): Key) -> (Vec<Key>, Did) {
        if Modifier::of(code).is_none() {
            if !pressed {
                return (vec![(code, false)], Did::Nothing);
            }
            self.sticky.pressed(code);
            // The key takes what held for it: those go up after it
            // has gone down.
            let mut keys = vec![(code, true)];
            keys.extend(self.used());
            return (keys, Did::Nothing);
        }
        if pressed {
            self.sticky.pressed(code);
            if !self.down.contains(&code) {
                self.down.push(code);
            }
            // A key that is stuck is down for the programs already.
            let keys = if self.stuck.contains(&code) { Vec::new() } else { vec![(code, true)] };
            return (keys, Did::Nothing);
        }
        self.down.retain(|down| *down != code);
        let did = self.sticky.released(code);
        let keys = match did {
            // It holds: the programs are not told that it went up.
            Did::Latched { holds: true, .. } => {
                if !self.stuck.contains(&code) {
                    self.stuck.push(code);
                }
                Vec::new()
            }
            Did::Latched { modifier, holds: false, .. } => self.up_with(code, Some(modifier)),
            Did::Turned(_) => self.up_with(code, None),
            // Held with another key while it was locked, it is locked
            // still.
            Did::Nothing if self.stuck.contains(&code) => Vec::new(),
            Did::Nothing => vec![(code, false)],
        };
        (keys, did)
    }

    /// The key `code`, no modifier, went down as a command of the screen
    /// reader's, which the programs' keyboard does not hear of. What held for
    /// the next key held for this one, and Shift held with it was not
    /// pressed alone. Gives the keys that go up for it.
    pub fn command(&mut self, code: u16) -> Vec<Key> {
        self.sticky.pressed(code);
        self.used()
    }

    /// The keys that go up as what held for one key is used by it.
    fn used(&mut self) -> Vec<Key> {
        let used: Vec<Modifier> = self.sticky.used().into_iter().collect();
        used.into_iter().flat_map(|modifier| self.unstick(Some(modifier))).collect()
    }

    /// The key `code` goes up, and with it what was stuck of
    /// `modifier`, or of every modifier for `None`.
    fn up_with(&mut self, code: u16, modifier: Option<Modifier>) -> Vec<Key> {
        self.stuck.retain(|stuck| *stuck != code);
        let mut keys = vec![(code, false)];
        keys.extend(self.unstick(modifier));
        keys
    }

    /// The keys of `modifier`, or of every modifier for `None`, are
    /// stuck no more: those the person does not hold go up.
    fn unstick(&mut self, modifier: Option<Modifier>) -> Vec<Key> {
        let of = |code: &u16| modifier.is_none_or(|modifier| Modifier::of(*code) == Some(modifier));
        let (loose, stuck): (Vec<u16>, Vec<u16>) = self.stuck.iter().partition(|code| of(code));
        self.stuck = stuck;
        loose
            .into_iter()
            .filter(|code| !self.down.contains(code))
            .map(|code| (code, false))
            .collect()
    }

    /// Every key counts as let go, and nothing waits or holds: the
    /// desktop went to the back, or a device's events were lost, and
    /// the programs were told that every key went up.
    pub fn let_go(&mut self) {
        self.slow.let_go();
        self.sticky.let_go();
        self.down.clear();
        self.stuck.clear();
    }
}

#[cfg(test)]
mod tests {
    use input::abi::{
        KEY_A, KEY_B, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHT, KEY_RIGHTSHIFT,
    };

    use super::*;

    /// What the programs' keyboard is told when `code` is pressed and
    /// let go.
    fn tap(aids: &mut KeyAids, code: u16) -> Vec<Key> {
        let mut keys = aids.key((code, true)).0;
        keys.extend(aids.key((code, false)).0);
        keys
    }

    fn sticky() -> KeyAids {
        let mut aids = KeyAids::default();
        assert_eq!(aids.set_sticky(true), []);
        aids
    }

    #[test]
    fn without_sticky_keys_every_key_is_told_as_it_comes() {
        let mut aids = KeyAids::default();
        assert_eq!(tap(&mut aids, KEY_LEFTSHIFT), [(KEY_LEFTSHIFT, true), (KEY_LEFTSHIFT, false)]);
        assert_eq!(tap(&mut aids, KEY_A), [(KEY_A, true), (KEY_A, false)]);
        // Shift five times turns them on, and the fifth goes up as any.
        for _ in 0..4 {
            tap(&mut aids, KEY_LEFTSHIFT);
        }
        assert_eq!(aids.key((KEY_LEFTSHIFT, true)), (vec![(KEY_LEFTSHIFT, true)], Did::Nothing));
        assert_eq!(
            aids.key((KEY_LEFTSHIFT, false)),
            (vec![(KEY_LEFTSHIFT, false)], Did::Turned(true))
        );
        assert!(aids.sticky());
    }

    #[test]
    fn a_modifier_alone_stays_down_until_the_next_key_has_gone_down() {
        let mut aids = sticky();
        // Its release is kept back.
        assert_eq!(tap(&mut aids, KEY_LEFTCTRL), [(KEY_LEFTCTRL, true)]);
        assert_eq!(aids.key((KEY_A, true)).0, [(KEY_A, true), (KEY_LEFTCTRL, false)]);
        assert_eq!(aids.key((KEY_A, false)).0, [(KEY_A, false)]);
        assert_eq!(tap(&mut aids, KEY_A), [(KEY_A, true), (KEY_A, false)]);
        // Two together, Super one of them: Super and Shift, then an
        // arrow.
        assert_eq!(tap(&mut aids, KEY_LEFTMETA), [(KEY_LEFTMETA, true)]);
        assert_eq!(tap(&mut aids, KEY_LEFTSHIFT), [(KEY_LEFTSHIFT, true)]);
        assert_eq!(
            aids.key((KEY_RIGHT, true)).0,
            [(KEY_RIGHT, true), (KEY_LEFTSHIFT, false), (KEY_LEFTMETA, false)]
        );
    }

    #[test]
    fn pressed_twice_a_modifier_stays_down_until_it_is_pressed_again() {
        let mut aids = sticky();
        assert_eq!(tap(&mut aids, KEY_LEFTSHIFT), [(KEY_LEFTSHIFT, true)]);
        // The other Shift locks it, and both are down.
        assert_eq!(tap(&mut aids, KEY_RIGHTSHIFT), [(KEY_RIGHTSHIFT, true)]);
        assert_eq!(tap(&mut aids, KEY_A), [(KEY_A, true), (KEY_A, false)]);
        assert_eq!(tap(&mut aids, KEY_B), [(KEY_B, true), (KEY_B, false)]);
        // Held with a key while locked, it is locked still.
        assert_eq!(aids.key((KEY_LEFTSHIFT, true)).0, []);
        assert_eq!(tap(&mut aids, KEY_A), [(KEY_A, true), (KEY_A, false)]);
        assert_eq!(aids.key((KEY_LEFTSHIFT, false)).0, []);
        // Pressed alone again, both go up.
        assert_eq!(
            tap(&mut aids, KEY_LEFTSHIFT),
            [(KEY_LEFTSHIFT, false), (KEY_RIGHTSHIFT, false)]
        );
        assert_eq!(tap(&mut aids, KEY_A), [(KEY_A, true), (KEY_A, false)]);
    }

    #[test]
    fn a_stuck_modifier_the_person_holds_again_goes_up_when_they_let_it_go() {
        let mut aids = sticky();
        tap(&mut aids, KEY_LEFTCTRL);
        // Down for the programs already, it does not go down twice.
        assert_eq!(aids.key((KEY_LEFTCTRL, true)).0, []);
        // The key takes the hold, and the finger keeps the key down.
        assert_eq!(aids.key((KEY_A, true)).0, [(KEY_A, true)]);
        assert_eq!(aids.key((KEY_A, false)).0, [(KEY_A, false)]);
        assert_eq!(aids.key((KEY_LEFTCTRL, false)).0, [(KEY_LEFTCTRL, false)]);
    }

    #[test]
    fn turned_off_what_was_stuck_goes_up() {
        let mut aids = sticky();
        tap(&mut aids, KEY_LEFTCTRL);
        tap(&mut aids, KEY_LEFTMETA);
        assert_eq!(aids.set_sticky(false), [(KEY_LEFTCTRL, false), (KEY_LEFTMETA, false)]);
        assert_eq!(aids.set_sticky(false), []);
        // By Shift five times too: what the taps before the fifth
        // stuck goes up with it.
        let mut aids = sticky();
        tap(&mut aids, KEY_LEFTCTRL);
        let mut told = Vec::new();
        for _ in 0..5 {
            told.extend(tap(&mut aids, KEY_LEFTSHIFT));
        }
        assert!(!aids.sticky());
        let (downs, ups) = (
            told.iter().filter(|(_, pressed)| *pressed).count(),
            told.iter().filter(|(_, pressed)| !*pressed).count(),
        );
        // Shift went down and up as often, and Ctrl went up.
        assert_eq!(ups, downs + 1, "{told:?}");
        assert!(told.contains(&(KEY_LEFTCTRL, false)));
        assert_eq!(tap(&mut aids, KEY_A), [(KEY_A, true), (KEY_A, false)]);
    }

    #[test]
    fn with_slow_keys_a_key_counts_once_it_has_been_held_for_the_delay() {
        let mut aids = KeyAids::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert_eq!(aids.waits((KEY_A, true), at(0)), [(KEY_A, true)]);
        assert_eq!(aids.waits((KEY_A, false), at(10)), [(KEY_A, false)]);
        aids.set_slow(Some(Duration::from_millis(300)));
        // Brushed, it is no key.
        assert_eq!(aids.waits((KEY_A, true), at(100)), []);
        assert_eq!(aids.deadline(), Some(at(400)));
        assert_eq!(aids.waits((KEY_A, false), at(200)), []);
        assert_eq!(aids.deadline(), None);
        // Held, it goes down at the delay and up when let go.
        assert_eq!(aids.waits((KEY_B, true), at(1000)), []);
        assert_eq!(aids.waited(at(1299)), []);
        assert_eq!(aids.waited(at(1300)), [(KEY_B, true)]);
        assert_eq!(aids.waits((KEY_B, false), at(1400)), [(KEY_B, false)]);
        // What waits when the desktop goes to the back never counts.
        assert_eq!(aids.waits((KEY_A, true), at(2000)), []);
        aids.let_go();
        assert_eq!(aids.waited(at(3000)), []);
    }
}
