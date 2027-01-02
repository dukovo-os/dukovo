// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How long an app whose card brought no yes has to wait for its next one
//! (ADR 1087), for a shortcut and for a launcher it adds (ADR 1408) each, so
//! that no app keeps a card on the screen until the person allows it to be
//! rid of it.
//!
//! The pauses go by the bundle's ID, which an app cannot choose: a new
//! connection, object or command is the same app's. Those of one launcher
//! go by its full ID, beside the app's own. They are kept in memory, for as
//! long as the desktop runs.

use std::collections::BTreeMap;

/// The pause after the first card that brought no yes, in nanoseconds: each
/// one in a row doubles it.
pub const FIRST_NS: u64 = 60_000_000_000;

/// The longest pause, in nanoseconds.
pub const MOST_NS: u64 = 60 * FIRST_NS;

/// How the last cards of an app went, since the person allowed one.
#[derive(Debug, Default)]
struct Pause {
    /// How many brought no yes.
    in_a_row: u32,
    /// How long the last pause was, if there was one.
    length: u64,
    /// When it is over.
    until: u64,
    /// Whether the app took a card back since then while it showed.
    took_back: bool,
}

/// The apps whose last card brought no yes, by bundle ID.
#[derive(Debug, Default)]
pub struct Pauses {
    of: BTreeMap<String, Pause>,
    /// How many cards in a row bring no yes before the first pause.
    free: u32,
}

impl Pauses {
    /// Pauses that begin with the card of the number `card` in a row that
    /// brings no yes, rather than with the first.
    pub fn from_the(card: u32) -> Pauses {
        Pauses { free: card - 1, ..Pauses::default() }
    }

    /// A card of `bundle` was refused, or went unanswered, at `now_ns`.
    pub fn begin(&mut self, now_ns: u64, bundle: &str) {
        let pause = self.of.entry(bundle.to_owned()).or_default();
        pause.took_back = false;
        pause.in_a_row = pause.in_a_row.saturating_add(1);
        if pause.in_a_row > self.free {
            pause.length = pause.length.saturating_mul(2).clamp(FIRST_NS, MOST_NS);
            pause.until = now_ns.saturating_add(pause.length);
        }
    }

    /// `bundle` took a card back at `now_ns` while it showed, as when it
    /// proposes another key or ends. It may once; from the second in a row
    /// on, the card counts as one that went unanswered, or an app would
    /// begin its minute anew forever.
    pub fn took_back(&mut self, now_ns: u64, bundle: &str) {
        let pause = self.of.entry(bundle.to_owned()).or_default();
        if std::mem::replace(&mut pause.took_back, true) {
            self.begin(now_ns, bundle);
        }
    }

    /// The person allowed a card of `bundle`.
    pub fn forget(&mut self, bundle: &str) {
        self.of.remove(bundle);
    }

    /// Whether `bundle` has to wait for its next card at `now_ns`.
    pub fn holds(&self, now_ns: u64, bundle: &str) -> bool {
        self.of.get(bundle).is_some_and(|pause| now_ns < pause.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = "org.example.notes";

    #[test]
    fn a_pause_doubles_each_time_in_a_row_up_to_an_hour_until_one_is_allowed() {
        let mut pauses = Pauses::default();
        assert!(!pauses.holds(0, NOTES));
        let mut now = 5;
        for minutes in [1, 2, 4, 8, 16, 32, 60, 60] {
            pauses.begin(now, NOTES);
            now += minutes * FIRST_NS;
            assert!(pauses.holds(now - 1, NOTES) && !pauses.holds(now, NOTES), "{minutes}");
            assert!(!pauses.holds(now - 1, "org.example.mail"));
            // A long rest between them forgets nothing.
            now += 100 * MOST_NS;
        }
        pauses.forget(NOTES);
        pauses.begin(now, NOTES);
        assert!(!pauses.holds(now + FIRST_NS, NOTES));
    }

    #[test]
    fn a_pause_may_begin_with_a_later_card_in_a_row() {
        let mut pauses = Pauses::from_the(3);
        for now in [1, 2] {
            pauses.begin(now, NOTES);
            assert!(!pauses.holds(now, NOTES), "{now}");
        }
        pauses.begin(3, NOTES);
        assert!(pauses.holds(2 + FIRST_NS, NOTES) && !pauses.holds(3 + FIRST_NS, NOTES));
        pauses.begin(FIRST_NS * 2, NOTES);
        assert!(pauses.holds(FIRST_NS * 4 - 1, NOTES), "and doubles from there");
        pauses.forget(NOTES);
        pauses.begin(5, NOTES);
        assert!(!pauses.holds(5, NOTES), "they are counted anew");
    }

    #[test]
    fn a_card_that_is_taken_back_as_it_shows_counts_from_the_second_on() {
        let mut pauses = Pauses::default();
        pauses.took_back(5, NOTES);
        assert!(!pauses.holds(5, NOTES));
        pauses.took_back(6, NOTES);
        assert!(pauses.holds(6 + FIRST_NS - 1, NOTES) && !pauses.holds(6 + FIRST_NS, NOTES));
        // The person allows one between.
        pauses.forget(NOTES);
        pauses.took_back(7, NOTES);
        assert!(!pauses.holds(7, NOTES));
    }
}
