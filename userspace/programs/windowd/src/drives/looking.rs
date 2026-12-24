// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Super+Space held: every window shows as an outline, so that the desktop
//! is seen through them, until either key is let go or another goes down.
//! The same holds for the keys that a person has in their place.

use smithay::input::keyboard::ModifiersState;

use super::HeldBy;

/// How long the keys are held before the windows are looked through, in
/// nanoseconds: longer than a tap, which does nothing.
pub const LOOKS_AFTER_NS: u64 = 300_000_000;

/// The press that a look is held by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    /// The key's Linux code.
    pub code: u16,
    /// The modifiers it was pressed with, if it was with any.
    pub with: Option<HeldBy>,
}

/// The look through the windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// Nobody looks.
    #[default]
    None,
    /// The keys are down, and the look begins then.
    Waits(Press, u64),
    /// The windows are looked through.
    On(Press),
}

impl Look {
    /// The keys of `press` went down at `now_ns`. A key that repeats begins
    /// nothing anew.
    pub fn press(&mut self, press: Press, now_ns: u64) {
        if *self == Look::None {
            *self = Look::Waits(press, now_ns.saturating_add(LOOKS_AFTER_NS));
        }
    }

    /// The key of `code` went down, or up if not `pressed`, and the modifiers
    /// `held` are held since: whether the look goes on. Any other key that
    /// goes down is for something else, as for a view of the windows
    /// themselves.
    pub fn stays(&self, held: &ModifiersState, code: u16, pressed: bool) -> bool {
        let (Look::Waits(press, _) | Look::On(press)) = self else { return false };
        press.with.is_none_or(|with| with.holds(held)) && pressed == (code == press.code)
    }

    /// When the look begins, on the monotonic clock, if it is to.
    pub fn due(&self) -> Option<u64> {
        if let Look::Waits(_, at_ns) = self { Some(*at_ns) } else { None }
    }

    /// It is `now_ns`. Returns whether the look begins now.
    pub fn begins(&mut self, now_ns: u64) -> bool {
        match *self {
            Look::Waits(press, due) if due <= now_ns => *self = Look::On(press),
            _ => return false,
        }
        true
    }

    /// A key was let go, or the look is over for another reason. Returns
    /// whether the windows were looked through.
    pub fn end(&mut self) -> bool {
        matches!(core::mem::take(self), Look::On(_))
    }
}

#[cfg(test)]
mod tests {
    use input::abi::{KEY_F9, KEY_J, KEY_LEFTMETA, KEY_SPACE};

    use super::*;

    #[test]
    fn a_tap_looks_through_nothing_and_a_hold_does_until_it_is_let_go() {
        let space = Press { code: KEY_SPACE, with: None };
        let mut look = Look::default();
        look.press(space, 1_000);
        assert!(!look.begins(1_000 + LOOKS_AFTER_NS - 1));
        assert!(!look.end(), "it was let go in time");
        assert!(!look.begins(1_000 + LOOKS_AFTER_NS) && look.due().is_none());
        look.press(space, 5_000);
        // The key repeats, and the time counts from its press.
        look.press(space, 9_000);
        assert_eq!(look.due(), Some(5_000 + LOOKS_AFTER_NS));
        assert!(look.begins(5_000 + LOOKS_AFTER_NS));
        assert!(!look.begins(6_000 + LOOKS_AFTER_NS), "it began already");
        assert!(look.end() && !look.end());
    }

    #[test]
    fn a_look_goes_on_while_its_key_and_what_was_held_with_it_are_down_and_nothing_else_goes_down()
    {
        let (with_super, none) =
            (ModifiersState { logo: true, ..Default::default() }, ModifiersState::default());
        for (code, held) in [(KEY_SPACE, with_super), (KEY_F9, none)] {
            let mut look = Look::default();
            assert!(!look.stays(&held, code, true));
            look.press(Press { code, with: HeldBy::keys(&held) }, 1_000);
            assert!(look.stays(&held, code, true), "it repeats");
            assert!(look.stays(&held, KEY_J, false), "a key of before is let go");
            assert!(!look.stays(&held, code, false) && !look.stays(&held, KEY_J, true));
            assert_eq!(look.stays(&none, KEY_LEFTMETA, false), held == none);
        }
    }
}
