// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The key that repeats while it is held, which Wayland leaves to the
//! program: it presses the key again itself, at the rate and after the
//! delay that `wl_keyboard.repeat_info` names, until it goes up.
//!
//! A program that is kept busy, or whose window server is, hears late
//! that a key went up, and would press one again that a person only
//! tapped. So the window server is asked (`wl_display.sync`) when a key
//! is due. It answers after all that it told before, and the key is
//! pressed again only if no release came by then.

use std::time::{Duration, Instant};

/// The key that is held, if one that repeats is.
#[derive(Debug)]
pub struct HeldKey {
    /// How many times a second it is pressed again, and how long it is
    /// held before the first.
    rate: u32,
    delay: Duration,
    held: Option<Held>,
    /// How many times the window server was asked.
    asked: u32,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    code: u32,
    due: Instant,
    known: Known,
}

/// What is known of a key that is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Known {
    /// That it went down.
    Pressed,
    /// The window server was asked with this number, and did not answer yet.
    Asked(u32),
    /// The window server answered: what it told before has been read, and is
    /// still to be acted on.
    Answered,
}

impl HeldKey {
    /// No key, of which one would be pressed again `rate` times a second
    /// after `delay`, until the window server names its own.
    #[must_use]
    pub fn new(rate: u32, delay: Duration) -> HeldKey {
        HeldKey { rate, delay, held: None, asked: 0 }
    }

    /// Takes what `wl_keyboard.repeat_info` says: `rate` times a second,
    /// after `delay` milliseconds. A rate of 0 is no repeating.
    pub fn repeat_info(&mut self, rate: i32, delay: i32) {
        self.rate = u32::try_from(rate).unwrap_or(0);
        self.delay = Duration::from_millis(u64::try_from(delay).unwrap_or(0));
        if self.rate == 0 {
            self.held = None;
        }
    }

    /// The key at `code` went down at `now`, one that `repeats` or not. No
    /// other repeats from then on.
    pub fn press(&mut self, code: u32, repeats: bool, now: Instant) {
        self.held = (repeats && self.rate > 0).then(|| Held {
            code,
            due: now + self.delay,
            known: Known::Pressed,
        });
    }

    /// The key at `code` went up.
    pub fn release(&mut self, code: u32) {
        self.held.take_if(|held| held.code == code);
    }

    /// Nothing repeats any more: the keyboard is another window's.
    pub fn stop(&mut self) {
        self.held = None;
    }

    /// When the program has something to do for the key: never while the
    /// window server is asked.
    #[must_use]
    pub fn due(&self) -> Option<Instant> {
        let held = self.held.filter(|held| !matches!(held.known, Known::Asked(_)));
        held.map(|held| held.due)
    }

    /// The number to ask the window server with, if the key is due at `now`:
    /// a round trip (`wl_display.sync`), whose end [`HeldKey::answered`]
    /// takes.
    pub fn asks(&mut self, now: Instant) -> Option<u32> {
        let is_due = |held: &&mut Held| held.known == Known::Pressed && held.due <= now;
        let held = self.held.as_mut().filter(is_due)?;
        self.asked = self.asked.wrapping_add(1);
        held.known = Known::Asked(self.asked);
        Some(self.asked)
    }

    /// The window server answered what it was asked with the number `asked`.
    pub fn answered(&mut self, asked: u32) {
        if let Some(held) = self.held.as_mut().filter(|held| held.known == Known::Asked(asked)) {
            held.known = Known::Answered;
        }
    }

    /// The key to press again at `now`, by its place on the keyboard. A
    /// program calls it once it has acted on all that it read.
    pub fn repeats(&mut self, now: Instant) -> Option<u32> {
        let held = self.held.as_mut().filter(|held| held.known == Known::Answered)?;
        // A program that was kept from its keys does not make up for the
        // presses it missed.
        held.due = (held.due + Duration::from_secs(1) / self.rate.max(1)).max(now);
        held.known = Known::Pressed;
        Some(held.code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 30;
    const B: u32 = 48;

    fn ms(number: u64) -> Duration {
        Duration::from_millis(number)
    }

    /// A key that went down at the time returned, to be pressed again 20
    /// times a second after 300 ms.
    fn held() -> (HeldKey, Instant) {
        let mut key = HeldKey::new(25, ms(600));
        key.repeat_info(20, 300);
        let start = Instant::now();
        key.press(A, true, start);
        (key, start)
    }

    #[test]
    fn a_held_key_is_pressed_again_each_time_the_window_server_answered() {
        let (mut key, start) = held();
        assert_eq!((key.due(), key.asks(start + ms(299))), (Some(start + ms(300)), None));
        for at in [300, 350, 400] {
            let now = start + ms(at);
            assert_eq!(key.due(), Some(now));
            let asked = key.asks(now).unwrap();
            // It is asked once, and nothing is to be done until it answers.
            assert_eq!((key.due(), key.asks(now), key.repeats(now)), (None, None, None));
            key.answered(asked);
            assert_eq!((key.repeats(now), key.repeats(now)), (Some(A), None));
        }
    }

    #[test]
    fn a_key_that_went_up_before_the_answer_is_not_pressed_again() {
        let (mut key, start) = held();
        // The program was busy for a second. The release came meanwhile.
        let late = start + ms(1000);
        let asked = key.asks(late).unwrap();
        key.release(A);
        key.answered(asked);
        assert_eq!((key.repeats(late), key.due()), (None, None));
        // The window server was: it says both at once, in either order.
        key.press(A, true, start);
        let asked = key.asks(late).unwrap();
        key.answered(asked);
        key.release(A);
        assert_eq!((key.repeats(late), key.due()), (None, None));
    }

    #[test]
    fn an_answer_is_for_the_key_that_was_asked_about() {
        let (mut key, start) = held();
        let first = key.asks(start + ms(300)).unwrap();
        key.press(B, true, start + ms(310));
        key.answered(first);
        assert_eq!(key.repeats(start + ms(310)), None);
        let second = key.asks(start + ms(610)).unwrap();
        key.answered(first);
        assert_eq!(key.repeats(start + ms(610)), None);
        // Another key's release changes nothing.
        key.release(A);
        key.answered(second);
        assert_eq!(key.repeats(start + ms(610)), Some(B));
    }

    #[test]
    fn presses_that_were_missed_are_not_made_up_for() {
        let (mut key, start) = held();
        let late = start + ms(2000);
        for due in [late, late + ms(50)] {
            let asked = key.asks(late).unwrap();
            key.answered(asked);
            assert_eq!((key.repeats(late), key.due()), (Some(A), Some(due)));
        }
    }

    #[test]
    fn nothing_repeats_that_does_not_nor_at_a_rate_of_nothing_nor_once_stopped() {
        let (mut key, start) = held();
        key.press(B, false, start);
        assert_eq!(key.due(), None);
        key.press(A, true, start);
        key.stop();
        assert_eq!(key.due(), None);
        key.press(A, true, start);
        key.repeat_info(0, 300);
        assert_eq!(key.due(), None);
        key.press(A, true, start);
        assert_eq!(key.due(), None);
    }
}
