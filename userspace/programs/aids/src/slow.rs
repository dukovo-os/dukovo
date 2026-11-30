// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Slow keys (ADR 0325): a key counts only once it has been held for
//! the delay, so that a key brushed on the way to another types
//! nothing. Held on, it repeats as usual; let go before, it is as if
//! never pressed. Every key waits, Shift and the others too.

use std::time::{Duration, Instant};

use radix_abi::input::{PRESSED, RELEASED, REPEATED};

/// The keys that are held and have yet to count.
#[derive(Debug, Default)]
pub struct SlowKeys {
    /// How long a key must be held; None while slow keys are off.
    delay: Option<Duration>,
    /// The keys held down: each with when it was pressed and whether it
    /// has counted yet.
    held: Vec<(u16, Instant, bool)>,
}

impl SlowKeys {
    /// Slow keys with `delay`, or off. Keys held now go on as they were.
    pub fn set(&mut self, delay: Option<Duration>) {
        self.delay = delay;
        if delay.is_none() {
            self.held.clear();
        }
    }

    /// Forgets the keys that are held and have yet to count: for when
    /// the keys go to another program, which is told of their release
    /// and not this one.
    pub fn let_go(&mut self) {
        self.held.clear();
    }

    /// Whether slow keys are on.
    #[must_use]
    pub fn on(&self) -> bool {
        self.delay.is_some()
    }

    /// Key `code` went `value` (input(2)'s RELEASED, PRESSED or
    /// REPEATED) at `now`: the key events that count now, as (code,
    /// value).
    pub fn event(&mut self, code: u16, value: u16, now: Instant) -> Vec<(u16, u16)> {
        if self.delay.is_none() {
            return vec![(code, value)];
        }
        let at = self.held.iter().position(|&(held, ..)| held == code);
        match (value, at) {
            (PRESSED, None) => {
                self.held.push((code, now, false));
                Vec::new()
            }
            (RELEASED, Some(at)) => {
                let (_, _, counted) = self.held.remove(at);
                if counted { vec![(code, RELEASED)] } else { Vec::new() }
            }
            (REPEATED, Some(at)) if self.held[at].2 => vec![(code, REPEATED)],
            // A repeat or a release of a key that has not counted, or a
            // key pressed before slow keys came on.
            (_, None) if value != PRESSED => vec![(code, value)],
            _ => Vec::new(),
        }
    }

    /// The keys held for the delay by `now`, pressed as they count.
    pub fn tick(&mut self, now: Instant) -> Vec<(u16, u16)> {
        let Some(delay) = self.delay else { return Vec::new() };
        let mut pressed = Vec::new();
        for (code, since, counted) in &mut self.held {
            if !*counted && now.duration_since(*since) >= delay {
                *counted = true;
                pressed.push((*code, PRESSED));
            }
        }
        pressed
    }

    /// When the next key held down counts, if one waits.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        let delay = self.delay?;
        self.held
            .iter()
            .filter(|&&(.., counted)| !counted)
            .map(|&(_, since, _)| since + delay)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use radix_abi::input::{KEY_A, KEY_B, KEY_C, KEY_D};

    use super::*;

    #[test]
    fn slow_keys_count_a_key_held_for_the_delay() {
        let mut slow = SlowKeys::default();
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        // Off: every key as it comes.
        assert!(!slow.on());
        assert_eq!(slow.event(KEY_A, PRESSED, at(0)), [(KEY_A, PRESSED)]);
        assert_eq!(slow.event(KEY_A, RELEASED, at(10)), [(KEY_A, RELEASED)]);
        slow.set(Some(Duration::from_millis(300)));
        assert!(slow.on());
        // Brushed: nothing.
        assert!(slow.event(KEY_B, PRESSED, at(100)).is_empty());
        assert_eq!(slow.deadline(), Some(at(400)));
        assert!(slow.event(KEY_B, RELEASED, at(200)).is_empty());
        assert!(slow.tick(at(500)).is_empty());
        assert_eq!(slow.deadline(), None);
        // Held: it counts at the delay, and repeats after.
        assert!(slow.event(KEY_C, PRESSED, at(1000)).is_empty());
        assert!(slow.event(KEY_C, REPEATED, at(1250)).is_empty());
        assert!(slow.tick(at(1299)).is_empty());
        assert_eq!(slow.tick(at(1300)), [(KEY_C, PRESSED)]);
        assert_eq!(slow.event(KEY_C, REPEATED, at(1350)), [(KEY_C, REPEATED)]);
        assert_eq!(slow.event(KEY_C, RELEASED, at(1400)), [(KEY_C, RELEASED)]);
        // A key held as slow keys came on lets go as usual.
        assert_eq!(slow.event(KEY_D, RELEASED, at(1500)), [(KEY_D, RELEASED)]);
        // A key that waits when the keys go elsewhere never counts.
        assert!(slow.event(KEY_A, PRESSED, at(2000)).is_empty());
        slow.let_go();
        assert_eq!(slow.deadline(), None);
        assert!(slow.tick(at(3000)).is_empty());
    }
}
