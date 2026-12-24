// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a screen's next frame is drawn (ADR 0714).
//!
//! A change shows at its pipe's next beat, and each beat's event says
//! the last moment a change can be asked for and still show at the beat
//! after it (radix-display(2)'s `deadline_ns`). windowd draws as late as
//! that allows: at the deadline less what its last frames took to draw,
//! so that a program has nearly the whole period to draw its own frame
//! and still be in windowd's.
//!
//! A screen is in one of three states. It is still: nothing changed, no
//! beat is asked for, and windowd is not woken for it. It is due: what
//! it shows changed, and it is drawn at [`Pace::due`]. Or it waits: a
//! frame was asked for, and nothing more is drawn until the beat's event
//! says it shows, since the card may still read the picture before
//! that.
//!
//! A screen that was still for a moment has beats all the same, which
//! nobody was told of. Its next deadline is counted from the last beat's
//! event, so that what one input changes shows at once: the pointer and
//! the button under it, or a note's text in two windows, whose programs
//! commit a millisecond apart. Drawn at the first of them, the screen
//! would show the others a whole period later.
//!
//! A program's frame shows at a beat only if it was committed before
//! windowd starts drawing for that beat. How long before the beat that
//! is, the screen's lead ([`Pace::lead_ns`]), is what the frame clock
//! tells programs (`crate::frame_clock`, ADR 1078): the card's latch,
//! the time from a beat's deadline to the beat, and windowd's drawing
//! time.

/// How many of the last frames' drawing times the next is planned from.
const REMEMBERED: usize = 4;

/// Added to the longest of them: the way from the timer to the first
/// pixel and from the last to the layer.
const SLACK_NS: u64 = 500_000;

/// How long after the last beat's event the next beats are counted from
/// it. A refresh is known to some parts in ten thousand, so the count is
/// then still off by less than [`SLACK_NS`].
const COUNTED_NS: u64 = 1_000_000_000;

/// The part of a period, at least, that the first frame after a still
/// moment is drawn before its deadline: what changes then may be much
/// more than the last frames drew, as when a window opens. A change that
/// comes later than that is drawn after half of that part again, if there
/// is so long until the deadline, since what the same input changes
/// elsewhere may still be on its way.
const EARLY: u64 = 4;

/// The nanoseconds from one beat to the next of a screen that
/// refreshes `refresh_mhz` times in 1000 seconds, to the nearest, as
/// the display layer reckons them; none for a refresh that is not known.
pub fn period_ns(refresh_mhz: u32) -> Option<u64> {
    const SPAN_NS: u64 = 1_000_000_000_000;
    let rate = u64::from(refresh_mhz);
    (rate != 0).then(|| (SPAN_NS + rate / 2) / rate)
}

/// What a screen's frame waits for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Waits {
    /// Nothing: no frame is on its way.
    #[default]
    Nothing,
    /// The beat a change shows at, or the beat that was asked for.
    Beat,
}

/// The pacing of one screen's frames. Times are nanoseconds on the
/// monotonic clock, which stamps the layer's events.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pace {
    /// What the screen shows changed since its last frame was drawn.
    stale: bool,
    /// When a frame for that was first asked about.
    since_ns: Option<u64>,
    waits: Waits,
    /// The last moment a change can be asked for and show at the next
    /// beat, as the last beat's event gave it.
    deadline_ns: Option<u64>,
    /// How long each of the last frames took to draw.
    took_ns: [u64; REMEMBERED],
    /// How long before a beat the card needs a change, as the last
    /// beat's event and the screen's refresh gave it: unknown before a
    /// beat of a screen with a known refresh came.
    latch_ns: Option<u64>,
    /// From one beat to the next, if the screen's refresh is known.
    period_ns: Option<u64>,
    /// How the frames came, for a test.
    #[cfg(feature = "test-input")]
    pub tally: super::tally::Tally,
}

impl Pace {
    /// What the screen shows changed: a frame is due.
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Whether what the screen shows changed since its last frame was
    /// drawn.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// When the next frame is to be drawn, if one is due and none is on
    /// its way: at the deadline less the drawing time, or at `now_ns` if
    /// that has passed or no deadline is known, as for a screen that was
    /// still for long.
    pub fn due(&mut self, now_ns: u64) -> Option<u64> {
        if !self.stale || self.waits == Waits::Beat {
            return None;
        }
        let since = *self.since_ns.get_or_insert(now_ns);
        let late = match self.deadline_ns {
            Some(deadline) if now_ns > deadline => self.after_still(deadline, since, now_ns),
            Some(deadline) => deadline.saturating_sub(self.budget()),
            None => 0,
        };
        Some(late.max(now_ns))
    }

    /// When to draw a screen that has been still since `deadline_ns`, its
    /// last beat's, and changed at `since_ns`: some time before the next
    /// deadline, counted on from that one, or 0 if the count can't be
    /// relied on.
    fn after_still(&self, deadline_ns: u64, since_ns: u64, now_ns: u64) -> u64 {
        let still = now_ns.saturating_sub(deadline_ns);
        let Some(period) = self.period_ns.filter(|_| still <= COUNTED_NS) else { return 0 };
        let next = deadline_ns.saturating_add(still.div_ceil(period).saturating_mul(period));
        let last = next.saturating_sub(self.budget());
        let early = last.min(next.saturating_sub(period / EARLY));
        if since_ns <= early { early } else { last.min(since_ns + period / EARLY / 2) }
    }

    /// What drawing a frame is planned to take: the longest of the last
    /// few, and [`SLACK_NS`].
    fn budget(&self) -> u64 {
        self.took_ns.iter().copied().max().unwrap_or(0).saturating_add(SLACK_NS)
    }

    /// A frame was drawn in `took_ns` and a change or a beat asked for:
    /// the screen waits for the beat's event.
    pub fn drawn(&mut self, took_ns: u64) {
        self.took_ns.rotate_right(1);
        self.took_ns[0] = took_ns;
        #[cfg(feature = "test-input")]
        self.tally.drew(self.since_ns, took_ns);
        (self.stale, self.since_ns, self.waits) = (false, None, Waits::Beat);
        // The deadline was this beat's. The next one comes with the
        // beat's event.
        self.deadline_ns = None;
    }

    /// A frame was drawn and nothing had changed: the screen is still.
    pub fn unchanged(&mut self) {
        (self.stale, self.since_ns) = (false, None);
    }

    /// The event of the beat at `beat_ns` came: the frame shows, and the
    /// next change is due by `deadline_ns`, for the beat `period_ns`
    /// later if the screen's refresh says how long that is.
    pub fn shown(&mut self, beat_ns: u64, deadline_ns: u64, period_ns: Option<u64>) {
        (self.waits, self.deadline_ns) = (Waits::Nothing, Some(deadline_ns));
        self.period_ns = period_ns;
        if let Some(period) = period_ns {
            let latch = beat_ns.saturating_add(period).saturating_sub(deadline_ns);
            self.latch_ns = Some(latch);
            #[cfg(feature = "test-input")]
            self.tally.shown(beat_ns, period, latch);
        }
    }

    /// How long before a beat a program's commit must come to show at
    /// it: the card's latch, 0 while no beat has said it, and the time
    /// windowd plans to draw a frame in.
    pub fn lead_ns(&self) -> u64 {
        self.latch_ns.unwrap_or(0).saturating_add(self.budget())
    }

    /// The screens went to another program or came back, or the layer's
    /// events were lost: no frame is on its way, and no deadline holds.
    /// The card's latch is the card's, and holds.
    pub fn reset(&mut self) {
        (self.waits, self.deadline_ns) = (Waits::Nothing, None);
        #[cfg(feature = "test-input")]
        self.tally.forget();
    }

    /// Whether a frame is on its way to the screen.
    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.waits == Waits::Beat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    #[test]
    fn a_period_is_the_layer_s_to_the_nearest_nanosecond() {
        assert_eq!(period_ns(60_000), Some(16_666_667));
        assert_eq!(period_ns(59_940), Some(16_683_350));
        assert_eq!(period_ns(0), None);
    }

    #[test]
    fn a_still_screen_is_never_due() {
        let mut pace = Pace::default();
        assert_eq!(pace.due(5 * MS), None);
        assert!(!pace.waits());
    }

    #[test]
    fn the_first_frame_of_a_screen_that_was_still_is_drawn_at_once() {
        let mut pace = Pace::default();
        pace.stale();
        assert_eq!(pace.due(5 * MS), Some(5 * MS));
    }

    #[test]
    fn a_frame_is_drawn_as_late_as_the_deadline_and_the_last_frames_allow() {
        let mut pace = Pace::default();
        pace.stale();
        pace.drawn(2 * MS);
        // Nothing more is drawn until the frame shows, whatever changes.
        pace.stale();
        assert!(pace.waits());
        assert_eq!(pace.due(6 * MS), None);
        // It shows at 16 ms, and the next change is due by 32 ms.
        pace.shown(16 * MS, 32 * MS, None);
        assert_eq!(pace.due(17 * MS), Some(32 * MS - 2 * MS - SLACK_NS));
        // The longest of the last frames is planned for, and one that
        // has left the memory is not.
        pace.drawn(MS);
        pace.shown(32 * MS, 48 * MS, None);
        pace.stale();
        assert_eq!(pace.due(33 * MS), Some(48 * MS - 2 * MS - SLACK_NS));
        for _ in 0..REMEMBERED {
            pace.drawn(MS);
            pace.shown(48 * MS, 64 * MS, None);
        }
        pace.stale();
        assert_eq!(pace.due(49 * MS), Some(64 * MS - MS - SLACK_NS));
    }

    #[test]
    fn a_screen_whose_beats_cannot_be_counted_is_drawn_at_once() {
        let mut pace = Pace::default();
        pace.stale();
        pace.drawn(MS);
        // Its refresh isn't known.
        pace.shown(16 * MS, 32 * MS, None);
        pace.stale();
        assert_eq!(pace.due(40 * MS), Some(40 * MS));
        // It was still for more than a second.
        pace.shown(16 * MS, 32 * MS, Some(16 * MS));
        assert_eq!(pace.due(1033 * MS), Some(1033 * MS));
    }

    #[test]
    fn a_screen_that_was_still_for_a_moment_is_drawn_before_its_next_deadline() {
        let mut pace = Pace::default();
        pace.stale();
        pace.drawn(MS);
        // Deadlines are at 30, 46, 62 ms, for the beats at 32, 48, 64.
        pace.shown(16 * MS, 30 * MS, Some(16 * MS));
        pace.stale();
        // A quarter of a period before the deadline, and what comes until
        // then is in the frame too.
        assert_eq!(pace.due(31 * MS), Some(42 * MS));
        assert_eq!(pace.due(41 * MS), Some(42 * MS));
        assert_eq!(pace.due(42 * MS), Some(42 * MS));
        // windowd woke late.
        assert_eq!(pace.due(43 * MS), Some(43 * MS));
        // Frames that take longer than a quarter are begun earlier.
        pace.drawn(6 * MS);
        pace.shown(48 * MS, 62 * MS, Some(16 * MS));
        pace.stale();
        assert_eq!(pace.due(63 * MS), Some(78 * MS - 6 * MS - SLACK_NS));
    }

    #[test]
    fn a_change_shortly_before_a_deadline_waits_for_what_comes_with_it() {
        // Its deadlines are at 30 and 46 ms, and drawing takes 1.5 ms.
        let changed = |at: u64| {
            let mut pace = Pace::default();
            pace.stale();
            pace.drawn(MS);
            pace.shown(16 * MS, 30 * MS, Some(16 * MS));
            // Something changed that no pixel of the screen showed.
            pace.stale();
            pace.due(31 * MS);
            pace.unchanged();
            pace.stale();
            pace.due(at).map(|due| (due, pace.due(due)))
        };
        let drawn_at = |due: u64| Some((due, Some(due)));
        assert_eq!(changed(42 * MS + 1), drawn_at(44 * MS + 1), "half a quarter later");
        assert_eq!(changed(43 * MS), drawn_at(46 * MS - MS - SLACK_NS), "while it makes it");
        assert_eq!(changed(45 * MS), drawn_at(45 * MS), "no moment to wait");
        assert_eq!(changed(47 * MS), drawn_at(58 * MS), "the next deadline");
    }

    #[test]
    fn the_lead_is_the_latch_before_the_beat_and_the_drawing_time() {
        let mut pace = Pace::default();
        // Before any beat: only the drawing time is known.
        assert_eq!(pace.lead_ns(), SLACK_NS);
        pace.stale();
        pace.drawn(2 * MS);
        // A beat at 16 ms says the next change is due by 30 ms, for the
        // beat at 32 ms: the card needs 2 ms before a beat.
        pace.shown(16 * MS, 30 * MS, Some(16 * MS));
        assert_eq!(pace.lead_ns(), 2 * MS + 2 * MS + SLACK_NS);
        // A beat whose time is not known leaves the latch as it was,
        // and so does a reset.
        pace.shown(30 * MS, 46 * MS, None);
        pace.reset();
        assert_eq!(pace.lead_ns(), 4 * MS + SLACK_NS);
        // The slowest of the last frames counts.
        pace.stale();
        pace.drawn(5 * MS);
        pace.shown(48 * MS, 62 * MS, Some(16 * MS));
        assert_eq!(pace.lead_ns(), 2 * MS + 5 * MS + SLACK_NS);
    }

    #[test]
    fn a_screen_that_went_and_came_back_waits_for_no_beat() {
        let mut pace = Pace::default();
        pace.stale();
        pace.drawn(MS);
        pace.reset();
        pace.stale();
        assert_eq!(pace.due(7 * MS), Some(7 * MS));
    }
}
