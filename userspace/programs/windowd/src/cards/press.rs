// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a press on a card counts (ADR 1048).
//!
//! A card can appear under a pointer that is already on its way down, so
//! a press answers nothing that the person had no time to see. It counts
//! only when all of this holds:
//!
//! - the card has been on the screen, where it is and as it is, for
//!   [`HOLD_NS`], or for [`LONG_HOLD_NS`] where another card or a banner
//!   had just been there;
//! - the last press anywhere was a double click's time ago;
//! - the person moved the pointer from beside the card onto it since it
//!   showed, or since it showed elsewhere under the pointer: a card that
//!   comes up where the pointer rests was not gone to, however the pointer
//!   moves on it.
//!
//! Every other press, wherever it is, starts the half second again, so a
//! steady run of clicks never reaches a button. The keyboard is held to
//! the first rule: it reaches a card only after the person sent it there.

/// How long a card takes no press once it shows, or shows elsewhere or
/// with its buttons elsewhere, in nanoseconds.
pub const HOLD_NS: u64 = 500_000_000;

/// The same for a card that shows just after another was answered, or
/// where a banner was.
pub const LONG_HOLD_NS: u64 = 1_000_000_000;

/// What a card needs to know of the presses to tell which count.
#[derive(Clone, Copy, Debug)]
pub struct Guard {
    double_click_ns: u64,
    /// When the last press anywhere was.
    last: Option<u64>,
    /// How long the card is held once it is on the screen, while it is
    /// not there yet as it is.
    waits: Option<u64>,
    /// When a press counts again.
    on_at: u64,
    /// When the buttons look so. A press beside the card moves the time
    /// above alone: a card does not blink at each click in a window.
    looks_on_at: u64,
    /// Whether the pointer is on the card, and came there from beside it
    /// by the person's hand.
    entered: bool,
}

impl Guard {
    /// No card, and no press yet.
    pub fn new(double_click_ns: u64) -> Guard {
        Guard { double_click_ns, last: None, waits: None, on_at: 0, looks_on_at: 0, entered: false }
    }

    /// Two presses closer than `double_click_ns` are a double click.
    pub fn set_double_click(&mut self, double_click_ns: u64) {
        self.double_click_ns = double_click_ns;
    }

    /// A card is to show, and is held for `hold_ns` once it does.
    pub fn appears(&mut self, hold_ns: u64) {
        *self = Guard { waits: Some(hold_ns), entered: false, ..*self };
    }

    /// The card that shows is to show elsewhere, or with its buttons
    /// elsewhere.
    pub fn moves(&mut self) {
        self.waits = Some(self.waits.map_or(HOLD_NS, |waits| waits.max(HOLD_NS)));
    }

    /// The card is on the screen as it is now, at `now_ns`.
    pub fn drawn(&mut self, now_ns: u64) {
        if let Some(waits) = self.waits.take() {
            self.on_at = self.on_at.max(now_ns.saturating_add(waits));
            self.looks_on_at = self.on_at;
        }
    }

    /// Whether the person brought the pointer onto the card, on which it
    /// is.
    pub fn entered(&self) -> bool {
        self.entered
    }

    /// The person brought the pointer onto the card if `entered`; else it
    /// is beside the card, or on it as it was put there or as the card came
    /// under it.
    pub fn set_entered(&mut self, entered: bool) {
        self.entered = entered;
    }

    /// Whether the card takes a key at `now_ns`.
    pub fn is_on(&self, now_ns: u64) -> bool {
        self.waits.is_none() && now_ns >= self.on_at
    }

    /// Whether the buttons look as if they take a press.
    pub fn looks_on(&self, now_ns: u64) -> bool {
        self.waits.is_none() && now_ns >= self.looks_on_at
    }

    /// When the buttons turn on, if they look off and the card is on the
    /// screen.
    pub fn due(&self, now_ns: u64) -> Option<u64> {
        (self.waits.is_none() && now_ns < self.looks_on_at).then_some(self.looks_on_at)
    }

    /// A button of the pointer went down at `now_ns`: on the card if
    /// `on_card`, where only the `primary` one counts. Returns whether the
    /// press counts.
    pub fn press(&mut self, now_ns: u64, on_card: bool, primary: bool) -> bool {
        let apart =
            self.last.is_none_or(|last| now_ns >= last.saturating_add(self.double_click_ns));
        self.last = Some(self.last.map_or(now_ns, |last| last.max(now_ns)));
        let counts = on_card && primary && apart && self.entered && self.is_on(now_ns);
        if !counts {
            self.dropped(now_ns, on_card);
        }
        counts
    }

    /// A key that presses what the keyboard is on went down at `now_ns`.
    /// Returns whether it counts.
    pub fn key(&mut self, now_ns: u64) -> bool {
        let counts = self.is_on(now_ns);
        if !counts {
            self.dropped(now_ns, true);
        }
        counts
    }

    fn dropped(&mut self, now_ns: u64, on_card: bool) {
        self.on_at = self.on_at.max(now_ns.saturating_add(HOLD_NS));
        if on_card {
            self.looks_on_at = self.on_at;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;
    const DOUBLE: u64 = 400 * MS;

    /// A card on the screen since `at`, with the pointer brought onto it.
    fn shown(at: u64) -> Guard {
        let mut guard = Guard::new(DOUBLE);
        guard.appears(HOLD_NS);
        guard.drawn(at);
        guard.set_entered(true);
        guard
    }

    #[test]
    fn a_press_counts_once_the_card_was_seen_for_half_a_second() {
        let mut guard = shown(1000 * MS);
        assert!(guard.press(1500 * MS, true, true));
        // A press before that is dropped and starts the time again.
        let mut guard = shown(1000 * MS);
        assert!(!guard.press(1499 * MS, true, true));
        assert!(!guard.press(1998 * MS, true, true));
        assert!(guard.press(2498 * MS, true, true));
    }

    #[test]
    fn the_time_starts_when_the_card_is_drawn_and_not_when_it_is_to_be() {
        let mut guard = Guard::new(DOUBLE);
        guard.appears(HOLD_NS);
        guard.set_entered(true);
        assert!(!guard.press(5000 * MS, true, true) && !guard.is_on(9000 * MS));
        guard.drawn(9000 * MS);
        assert!(!guard.is_on(9499 * MS) && guard.is_on(9500 * MS));
    }

    #[test]
    fn a_press_soon_after_another_anywhere_is_dropped() {
        // The hold is over at 1500 ms, but a window was clicked since.
        let mut guard = shown(1000 * MS);
        assert!(!guard.press(1600 * MS, false, true));
        assert!(!guard.press(1900 * MS, true, true), "a double click's second");
        // Two that count: the second at least a double click later.
        let mut guard = shown(1000 * MS);
        assert!(guard.press(1600 * MS, true, true));
        assert!(!guard.press(1999 * MS, true, true));
        let mut guard = shown(1000 * MS);
        assert!(guard.press(1600 * MS, true, true));
        assert!(guard.press(2000 * MS, true, true), "nor does one that counts hold the card");
    }

    #[test]
    fn a_long_double_click_is_waited_for_and_a_press_from_the_past_never_counts() {
        let mut guard = shown(1000 * MS);
        guard.set_double_click(2000 * MS);
        assert!(guard.press(3000 * MS, true, true));
        assert!(!guard.press(4999 * MS, true, true));
        // Two devices' events can come out of their order.
        let mut guard = shown(1000 * MS);
        assert!(guard.press(3000 * MS, true, true));
        assert!(!guard.press(2900 * MS, true, true));
        assert!(!guard.press(3300 * MS, true, true));
    }

    #[test]
    fn a_steady_run_of_clicks_never_counts() {
        let mut guard = shown(1000 * MS);
        for click in 0..100 {
            assert!(!guard.press((1100 + 450 * click) * MS, true, true), "click {click}");
        }
    }

    #[test]
    fn a_pointer_that_was_there_already_has_to_come_onto_the_card() {
        let mut guard = Guard::new(DOUBLE);
        guard.appears(HOLD_NS);
        guard.drawn(1000 * MS);
        assert!(!guard.press(3000 * MS, true, true));
        guard.set_entered(true);
        assert!(guard.press(4000 * MS, true, true));
        // For the next card, it has to come again.
        guard.appears(HOLD_NS);
        guard.drawn(5000 * MS);
        assert!(!guard.press(8000 * MS, true, true));
    }

    #[test]
    fn only_the_primary_button_counts() {
        let mut guard = shown(1000 * MS);
        assert!(!guard.press(3000 * MS, true, false));
        assert!(!guard.is_on(3499 * MS), "and any other press holds the card");
    }

    #[test]
    fn a_card_that_moves_is_held_again_and_the_longer_time_stays() {
        let mut guard = shown(1000 * MS);
        guard.moves();
        assert!(!guard.is_on(4000 * MS));
        guard.drawn(4000 * MS);
        assert!(!guard.is_on(4499 * MS) && guard.is_on(4500 * MS));
        guard.appears(LONG_HOLD_NS);
        guard.moves();
        guard.drawn(5000 * MS);
        assert!(!guard.is_on(5999 * MS) && guard.is_on(6000 * MS));
    }

    #[test]
    fn the_buttons_look_off_for_a_press_on_the_card_and_not_for_one_beside_it() {
        let mut guard = shown(1000 * MS);
        assert!(!guard.looks_on(1499 * MS) && guard.looks_on(1500 * MS));
        assert_eq!((guard.due(1200 * MS), guard.due(1500 * MS)), (Some(1500 * MS), None));
        guard.press(2000 * MS, false, true);
        assert!(guard.looks_on(2001 * MS) && !guard.is_on(2499 * MS));
        guard.press(2100 * MS, true, true);
        assert!(!guard.looks_on(2599 * MS) && guard.looks_on(2600 * MS));
    }

    #[test]
    fn a_key_counts_once_the_card_was_seen() {
        let mut guard = shown(1000 * MS);
        assert!(!guard.key(1400 * MS) && !guard.key(1899 * MS));
        assert!(guard.key(2399 * MS));
    }
}
