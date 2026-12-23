// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Super+Space held: every window shows as an outline, so that the desktop
//! is seen through them, until either key is let go or another goes down.

/// How long the keys are held before the windows are looked through, in
/// nanoseconds: longer than a tap, which does nothing.
pub const LOOKS_AFTER_NS: u64 = 300_000_000;

/// The look through the windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// Nobody looks.
    #[default]
    None,
    /// The keys are down, and the look begins then.
    Waits(u64),
    /// The windows are looked through.
    On,
}

impl Look {
    /// The keys went down at `now_ns`. A key that repeats begins nothing
    /// anew.
    pub fn press(&mut self, now_ns: u64) {
        if *self == Look::None {
            *self = Look::Waits(now_ns.saturating_add(LOOKS_AFTER_NS));
        }
    }

    /// When the look begins, on the monotonic clock, if it is to.
    pub fn due(&self) -> Option<u64> {
        if let Look::Waits(at_ns) = self { Some(*at_ns) } else { None }
    }

    /// It is `now_ns`. Returns whether the look begins now.
    pub fn begins(&mut self, now_ns: u64) -> bool {
        let begins = self.due().is_some_and(|due| due <= now_ns);
        if begins {
            *self = Look::On;
        }
        begins
    }

    /// A key was let go, or the look is over for another reason. Returns
    /// whether the windows were looked through.
    pub fn end(&mut self) -> bool {
        core::mem::take(self) == Look::On
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_looks_through_nothing_and_a_hold_does_until_it_is_let_go() {
        let mut look = Look::default();
        look.press(1_000);
        assert!(!look.begins(1_000 + LOOKS_AFTER_NS - 1));
        assert!(!look.end(), "it was let go in time");
        assert!(!look.begins(1_000 + LOOKS_AFTER_NS) && look.due().is_none());
        look.press(5_000);
        // The key repeats, and the time counts from its press.
        look.press(9_000);
        assert_eq!(look.due(), Some(5_000 + LOOKS_AFTER_NS));
        assert!(look.begins(5_000 + LOOKS_AFTER_NS));
        assert!(!look.begins(6_000 + LOOKS_AFTER_NS), "it began already");
        assert!(look.end() && !look.end());
    }
}
