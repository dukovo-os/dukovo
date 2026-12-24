// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a screen's frames come, for a test that asks (the request `frames`
//! of `dukovo_test_input_v1`): how many were drawn, how long drawing one
//! took, and how many showed a beat or more after they could have.

/// The frames of a screen, or of all of them, since a test last asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// How many were drawn.
    pub drawn: u32,
    /// How many of them were late.
    pub late: u32,
    /// The longest that drawing one took.
    pub longest_ns: u64,
    /// When the frame that waits for its beat was first asked for.
    asked_ns: Option<u64>,
}

impl Tally {
    /// A frame that was first asked for at `asked_ns` was drawn in
    /// `took_ns`.
    pub fn drew(&mut self, asked_ns: Option<u64>, took_ns: u64) {
        self.drawn = self.drawn.saturating_add(1);
        self.longest_ns = self.longest_ns.max(took_ns);
        self.asked_ns = asked_ns;
    }

    /// That frame shows at the beat at `beat_ns`, of a screen whose beats
    /// are `period_ns` apart and that takes a change until `latch_ns` before
    /// one. It is late if it was asked for half a period or more before
    /// the last moment it could have been drawn for the beat before. One
    /// asked for after that came too late itself.
    pub fn shown(&mut self, beat_ns: u64, period_ns: u64, latch_ns: u64) {
        let Some(asked) = self.asked_ns.take() else { return };
        let before = beat_ns.saturating_sub(period_ns).saturating_sub(latch_ns);
        if asked.saturating_add(period_ns / 2) <= before {
            self.late = self.late.saturating_add(1);
        }
    }

    /// No frame waits for a beat any more.
    pub fn forget(&mut self) {
        self.asked_ns = None;
    }

    /// Takes what was counted, and counts from nothing on.
    #[must_use]
    pub fn take(&mut self) -> Tally {
        let counted = Tally { asked_ns: None, ..*self };
        *self = Tally { asked_ns: self.asked_ns, ..Tally::default() };
        counted
    }

    /// The frames of both.
    #[must_use]
    pub fn and(self, other: Tally) -> Tally {
        Tally {
            drawn: self.drawn.saturating_add(other.drawn),
            late: self.late.saturating_add(other.late),
            longest_ns: self.longest_ns.max(other.longest_ns),
            asked_ns: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// How many are late of the frames that were each asked for at the
    /// first of its times and shown at the second, on a screen with a beat
    /// each 16 ms that takes a change until 2 ms before one.
    fn late(frames: &[(u64, u64)]) -> u32 {
        let mut tally = Tally::default();
        for &(asked, shown) in frames {
            tally.drew(Some(asked * MS), MS);
            tally.shown(shown * MS, 16 * MS, 2 * MS);
        }
        tally.late
    }

    #[test]
    fn a_frame_is_late_that_could_have_shown_a_beat_before() {
        // What moves asks for the next frame as each one shows.
        assert_eq!(late(&[(16, 32), (32, 48), (48, 64)]), 0);
        assert_eq!(late(&[(16, 48), (48, 64), (64, 112)]), 2);
    }

    #[test]
    fn a_change_that_just_misses_a_beat_is_not_late_at_the_next() {
        assert_eq!(late(&[(14, 32), (29, 48), (25, 48)]), 0);
    }

    #[test]
    fn what_is_taken_is_counted_no_more() {
        let mut tally = Tally::default();
        tally.drew(Some(0), 3 * MS);
        tally.shown(16 * MS, 16 * MS, 0);
        tally.drew(Some(16 * MS), 5 * MS);
        let counted = tally.take();
        assert_eq!((counted.drawn, counted.late, counted.longest_ns), (2, 0, 5 * MS));
        // The frame that was on its way is still told late when it shows.
        tally.shown(64 * MS, 16 * MS, 0);
        assert_eq!((tally.drawn, tally.late, tally.longest_ns), (0, 1, 0));
        // One that shows no more is not.
        tally.drew(Some(64 * MS), MS);
        tally.forget();
        tally.shown(160 * MS, 16 * MS, 0);
        assert_eq!(tally.late, 1);
        let both = tally.and(counted);
        assert_eq!((both.drawn, both.late, both.longest_ns), (3, 1, 5 * MS));
    }
}
