// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a copy is drawn again.
//!
//! A window that changes now and then, as a clock does, has its copy drawn
//! with the frame that shows the change. One that changes all the time, as
//! a film does, has it drawn ten times a second and less finely
//! ([`super::plan::Plan::rough`]): a small picture shows no more of a film
//! than that, and drawing it takes time from the film's own frames. Once
//! the window rests the copy is drawn as finely as any other.

/// How long it is from one drawing of a copy to the next at the least, in
/// nanoseconds: ten a second.
const BEAT_NS: u64 = 100_000_000;

/// How long nothing changes until what a copy is of rests, in nanoseconds.
/// Changes that come sooner after one another are one that goes on.
const REST_NS: u64 = 300_000_000;

/// How a copy stands to what it is of. The times are on the monotonic
/// clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rhythm {
    /// When the copy was last drawn, if it was.
    drawn_ns: Option<u64>,
    /// When what it is of last changed.
    changed_ns: Option<u64>,
    /// Whether that change came before the one before it had rested.
    goes_on: bool,
    /// Whether the copy does not show that change.
    stale: bool,
    /// Whether the copy was drawn less finely than it can be.
    rough: bool,
}

impl Rhythm {
    /// What the copy is of changed, as was seen at `now_ns`.
    pub fn changed(&mut self, now_ns: u64) {
        self.goes_on = self.changed_ns.is_some() && now_ns < self.rests_ns();
        self.changed_ns = Some(now_ns);
        self.stale = true;
    }

    /// The copy was drawn at `now_ns`, less finely than it can be if
    /// `rough`.
    pub fn drawn(&mut self, now_ns: u64, rough: bool) {
        self.drawn_ns = Some(now_ns);
        (self.stale, self.rough) = (false, rough);
    }

    /// When the copy was last drawn, if it was.
    pub fn last_ns(&self) -> Option<u64> {
        self.drawn_ns
    }

    /// When what it is of rests, if nothing more changes.
    fn rests_ns(&self) -> u64 {
        self.changed_ns.map_or(0, |changed| changed.saturating_add(REST_NS))
    }

    /// Whether what it is of changes all the time at `now_ns`.
    pub fn changes_on(&self, now_ns: u64) -> bool {
        self.goes_on && now_ns < self.rests_ns()
    }

    /// When the copy is to be drawn again, if it is.
    pub fn due(&self) -> Option<u64> {
        if self.stale {
            return Some(self.drawn_ns.map_or(0, |drawn| drawn.saturating_add(BEAT_NS)));
        }
        self.rough.then(|| self.rests_ns())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// Draws the copy of `rhythm` if it is due at `now_ns`, and returns
    /// whether it was.
    fn draw(rhythm: &mut Rhythm, now_ns: u64) -> bool {
        let due = rhythm.due().is_some_and(|due| due <= now_ns);
        if due {
            rhythm.drawn(now_ns, rhythm.changes_on(now_ns));
        }
        due
    }

    #[test]
    fn a_copy_is_drawn_at_once_and_then_only_after_a_change() {
        let mut rhythm = Rhythm::default();
        assert_eq!(rhythm.due(), None);
        rhythm.changed(5 * MS);
        assert!(draw(&mut rhythm, 5 * MS));
        assert_eq!(rhythm.due(), None);
        // A change long after the last is shown with its own frame, and is
        // no reason to draw twice.
        rhythm.changed(1000 * MS);
        assert!(!rhythm.changes_on(1000 * MS) && draw(&mut rhythm, 1000 * MS));
        assert_eq!(rhythm.due(), None);
    }

    #[test]
    fn a_window_that_changes_with_every_frame_is_drawn_ten_times_a_second() {
        let mut rhythm = Rhythm::default();
        let mut drawn = 0;
        for frame in 0..600 {
            let now = 1000 * MS + frame * 1000 * MS / 60;
            rhythm.changed(now);
            drawn += u32::from(draw(&mut rhythm, now));
            assert!(frame == 0 || rhythm.changes_on(now));
        }
        // Each waits for the first frame after its time.
        assert!((85..=100).contains(&drawn), "{drawn} times in ten seconds");
    }

    #[test]
    fn a_copy_is_drawn_finely_once_what_it_is_of_rests() {
        let mut rhythm = Rhythm::default();
        for at in [0, 20, 110, 130] {
            rhythm.changed(at * MS);
            draw(&mut rhythm, at * MS);
        }
        assert!(draw(&mut rhythm, 210 * MS) && rhythm.rough);
        // A change that is not over yet moves the time.
        rhythm.changed(250 * MS);
        assert!(draw(&mut rhythm, 310 * MS) && rhythm.rough);
        assert_eq!(rhythm.due(), Some(550 * MS));
        assert!(draw(&mut rhythm, 550 * MS) && !rhythm.rough);
        assert_eq!(rhythm.due(), None);
    }
}
