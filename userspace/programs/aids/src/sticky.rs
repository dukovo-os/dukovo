// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sticky keys (ADR 0325): a modifier pressed and let go alone holds
//! for the next key, pressed again holds until it is pressed a third
//! time, and Shift pressed five times in a row turns sticky keys on or
//! off.
//!
//! [`Sticky`] is told of every key that goes down and of every
//! modifier that goes up, and says what holds. It is told nothing of a
//! key that repeats. The program that uses it makes the modifier hold:
//! [`Sticky::holds`] says which do, and [`Sticky::used`] lets go, after
//! a key that took them, of those that held for one key.

use radix_abi::input::{
    KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHTALT, KEY_RIGHTCTRL,
    KEY_RIGHTMETA, KEY_RIGHTSHIFT,
};

/// A modifier sticky keys hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    /// Either Shift.
    Shift,
    /// Either Ctrl.
    Ctrl,
    /// Either Alt.
    Alt,
    /// Either Super, where it is a modifier: in the desktop.
    Super,
}

impl Modifier {
    /// Every modifier, in the order of [`Modifier::index`].
    pub const ALL: [Modifier; 4] =
        [Modifier::Shift, Modifier::Ctrl, Modifier::Alt, Modifier::Super];

    /// The modifier the key of Linux code `code` is, if it is one.
    #[must_use]
    pub const fn of(code: u16) -> Option<Modifier> {
        match code {
            KEY_LEFTSHIFT | KEY_RIGHTSHIFT => Some(Modifier::Shift),
            KEY_LEFTCTRL | KEY_RIGHTCTRL => Some(Modifier::Ctrl),
            KEY_LEFTALT | KEY_RIGHTALT => Some(Modifier::Alt),
            KEY_LEFTMETA | KEY_RIGHTMETA => Some(Modifier::Super),
            _ => None,
        }
    }

    const fn index(self) -> usize {
        self as usize
    }
}

/// How a sticky modifier holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum Latch {
    #[default]
    Off,
    /// Until the next key.
    Next,
    /// Until it is pressed again.
    Locked,
}

/// How many times Shift is pressed alone to turn sticky keys on or off.
const TAPS: u8 = 5;

/// What a modifier let go did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Did {
    /// Nothing: it was held with another key, or sticky keys are off.
    Nothing,
    /// Shift was pressed five times: sticky keys are now on, or off,
    /// and no modifier holds.
    Turned(bool),
    /// The modifier now holds for the next key, holds until it is
    /// pressed again, or holds no longer.
    Latched {
        /// Which.
        modifier: Modifier,
        /// Whether it holds now.
        holds: bool,
        /// What a screen reader says of it: "shift", "shift locked",
        /// "shift off".
        says: &'static str,
    },
}

/// Sticky keys: whether they are on, and what holds.
#[derive(Clone, Debug)]
pub struct Sticky {
    on: bool,
    /// Whether Super is a modifier here.
    with_super: bool,
    /// How each modifier holds, by [`Modifier::index`].
    latches: [Latch; 4],
    /// The modifier pressed last, while no other key has been since.
    alone: Option<u16>,
    /// Shift pressed alone, and nothing else, so many times in a row.
    shift_taps: u8,
}

impl Sticky {
    /// Sticky keys, off. Super is a modifier for `with_super`: it is in
    /// the desktop, and a console has no use of it.
    #[must_use]
    pub const fn new(with_super: bool) -> Sticky {
        Sticky { on: false, with_super, latches: [Latch::Off; 4], alone: None, shift_taps: 0 }
    }

    /// Whether sticky keys are on.
    #[must_use]
    pub const fn on(&self) -> bool {
        self.on
    }

    /// Turns sticky keys on or off; what holds lets go.
    pub fn set(&mut self, on: bool) {
        self.on = on;
        self.latches = [Latch::Off; 4];
    }

    /// Lets go of everything that holds and forgets what was pressed:
    /// for when the keys go to another program. Sticky keys stay on or
    /// off.
    pub fn let_go(&mut self) {
        self.latches = [Latch::Off; 4];
        self.alone = None;
        self.shift_taps = 0;
    }

    /// Whether sticky keys hold `modifier`.
    #[must_use]
    pub fn holds(&self, modifier: Modifier) -> bool {
        self.latches[modifier.index()] != Latch::Off
    }

    /// The modifier the key `code` is here.
    fn modifier(&self, code: u16) -> Option<Modifier> {
        Modifier::of(code).filter(|modifier| self.with_super || *modifier != Modifier::Super)
    }

    /// The key `code` went down, and is no repeat.
    pub fn pressed(&mut self, code: u16) {
        if self.modifier(code).is_some() {
            self.alone = Some(code);
        } else {
            self.alone = None;
            self.shift_taps = 0;
        }
    }

    /// The key `code` went up. If it is a modifier that was pressed
    /// alone, Shift counts towards turning sticky keys on or off, and
    /// with sticky keys on the modifier holds for the next key, then
    /// until pressed again, then lets go.
    pub fn released(&mut self, code: u16) -> Did {
        let Some(modifier) = self.modifier(code) else { return Did::Nothing };
        if self.alone.take() != Some(code) {
            return Did::Nothing;
        }
        if modifier == Modifier::Shift {
            self.shift_taps += 1;
            if self.shift_taps == TAPS {
                self.shift_taps = 0;
                self.set(!self.on);
                return Did::Turned(self.on);
            }
        } else {
            self.shift_taps = 0;
        }
        if !self.on {
            return Did::Nothing;
        }
        let latch = &mut self.latches[modifier.index()];
        *latch = match *latch {
            Latch::Off => Latch::Next,
            Latch::Next => Latch::Locked,
            Latch::Locked => Latch::Off,
        };
        let says = match (modifier, *latch) {
            (Modifier::Shift, Latch::Next) => "shift",
            (Modifier::Shift, Latch::Locked) => "shift locked",
            (Modifier::Shift, Latch::Off) => "shift off",
            (Modifier::Ctrl, Latch::Next) => "control",
            (Modifier::Ctrl, Latch::Locked) => "control locked",
            (Modifier::Ctrl, Latch::Off) => "control off",
            (Modifier::Alt, Latch::Next) => "alt",
            (Modifier::Alt, Latch::Locked) => "alt locked",
            (Modifier::Alt, Latch::Off) => "alt off",
            (Modifier::Super, Latch::Next) => "super",
            (Modifier::Super, Latch::Locked) => "super locked",
            (Modifier::Super, Latch::Off) => "super off",
        };
        Did::Latched { modifier, holds: *latch != Latch::Off, says }
    }

    /// A key that is no modifier took what held: the modifiers that
    /// held for one key let go, and are the ones returned; what is
    /// locked holds.
    pub fn used(&mut self) -> Vec<Modifier> {
        let mut let_go = Vec::new();
        for modifier in Modifier::ALL {
            let latch = &mut self.latches[modifier.index()];
            if *latch == Latch::Next {
                *latch = Latch::Off;
                let_go.push(modifier);
            }
        }
        let_go
    }
}

#[cfg(test)]
mod tests {
    use radix_abi::input::KEY_A;

    use super::*;

    /// Presses and lets go of `code`.
    fn tap(sticky: &mut Sticky, code: u16) -> Did {
        sticky.pressed(code);
        let did = sticky.released(code);
        if Modifier::of(code).is_none() {
            sticky.used();
        }
        did
    }

    fn latched(modifier: Modifier, holds: bool, says: &'static str) -> Did {
        Did::Latched { modifier, holds, says }
    }

    #[test]
    fn shift_five_times_turns_sticky_keys_on_and_off() {
        let mut sticky = Sticky::new(false);
        for _ in 0..4 {
            assert_eq!(tap(&mut sticky, KEY_LEFTSHIFT), Did::Nothing);
        }
        assert_eq!(tap(&mut sticky, KEY_RIGHTSHIFT), Did::Turned(true));
        assert!(sticky.on());
        // Another key between the presses starts the count again.
        for _ in 0..3 {
            tap(&mut sticky, KEY_LEFTSHIFT);
        }
        tap(&mut sticky, KEY_A);
        for _ in 0..4 {
            tap(&mut sticky, KEY_LEFTSHIFT);
        }
        assert!(sticky.on());
        // Off, nothing holds, though Shift held a moment ago.
        assert_eq!(tap(&mut sticky, KEY_LEFTSHIFT), Did::Turned(false));
        assert!(!sticky.holds(Modifier::Shift));
        // So does another modifier between them.
        for _ in 0..4 {
            tap(&mut sticky, KEY_LEFTSHIFT);
        }
        tap(&mut sticky, KEY_LEFTCTRL);
        assert_eq!(tap(&mut sticky, KEY_LEFTSHIFT), Did::Nothing);
    }

    #[test]
    fn a_modifier_alone_holds_for_a_key_twice_until_pressed_again() {
        let mut sticky = Sticky::new(false);
        sticky.set(true);
        assert_eq!(tap(&mut sticky, KEY_LEFTSHIFT), latched(Modifier::Shift, true, "shift"));
        assert!(sticky.holds(Modifier::Shift));
        sticky.pressed(KEY_A);
        assert_eq!(sticky.used(), [Modifier::Shift]);
        assert!(!sticky.holds(Modifier::Shift));
        // Twice: until pressed again.
        tap(&mut sticky, KEY_LEFTCTRL);
        let locked = latched(Modifier::Ctrl, true, "control locked");
        assert_eq!(tap(&mut sticky, KEY_RIGHTCTRL), locked);
        sticky.pressed(KEY_A);
        assert_eq!(sticky.used(), []);
        assert!(sticky.holds(Modifier::Ctrl));
        assert_eq!(tap(&mut sticky, KEY_LEFTCTRL), latched(Modifier::Ctrl, false, "control off"));
        assert!(!sticky.holds(Modifier::Ctrl));
        // Two hold together for one key.
        tap(&mut sticky, KEY_LEFTCTRL);
        assert_eq!(tap(&mut sticky, KEY_LEFTALT), latched(Modifier::Alt, true, "alt"));
        sticky.pressed(KEY_A);
        assert_eq!(sticky.used(), [Modifier::Ctrl, Modifier::Alt]);
        // A modifier held with a key holds nothing after.
        sticky.pressed(KEY_LEFTCTRL);
        sticky.pressed(KEY_A);
        assert_eq!(sticky.released(KEY_LEFTCTRL), Did::Nothing);
        assert!(!sticky.holds(Modifier::Ctrl));
        // What holds lets go when the keys go elsewhere.
        tap(&mut sticky, KEY_LEFTSHIFT);
        sticky.let_go();
        assert!(!sticky.holds(Modifier::Shift) && sticky.on());
    }

    #[test]
    fn super_is_a_modifier_in_the_desktop_and_a_key_like_any_at_a_console() {
        let mut console = Sticky::new(false);
        console.set(true);
        assert_eq!(tap(&mut console, KEY_LEFTMETA), Did::Nothing);
        assert!(!console.holds(Modifier::Super));
        let mut desktop = Sticky::new(true);
        desktop.set(true);
        assert_eq!(tap(&mut desktop, KEY_LEFTMETA), latched(Modifier::Super, true, "super"));
        let locked = latched(Modifier::Super, true, "super locked");
        assert_eq!(tap(&mut desktop, KEY_RIGHTMETA), locked);
        assert_eq!(tap(&mut desktop, KEY_LEFTMETA), latched(Modifier::Super, false, "super off"));
    }
}
