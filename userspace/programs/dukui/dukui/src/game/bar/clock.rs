// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clock of a game that is held and slowed ([`super`]).

/// A game's clock, in nanoseconds: the frames' own until the game is held or
/// slowed.
#[derive(Clone, Debug, Default)]
pub(super) struct Clock {
    /// When the game's last frame showed, on the frames' clock and on its
    /// own; none before its first.
    last: Option<(u64, u64)>,
    /// How much of the time passed for it by then, in percent.
    speed: u32,
    /// When the input of that frame was taken, on its own clock.
    taken: u64,
}

impl Clock {
    /// The game's last frame showed then.
    pub(super) fn now(&self) -> u64 {
        self.last.map_or(0, |(_, own)| own)
    }

    /// The input of that frame was taken then.
    pub(super) fn taken(&self) -> u64 {
        self.taken
    }

    /// What is `time` on the frames' clock.
    pub(super) fn at(&self, time: u64) -> u64 {
        let Some((frames, own)) = self.last else { return time };
        let passed = |time: u64| time * u64::from(self.speed) / 100;
        if time >= frames {
            own + passed(time - frames)
        } else {
            own.saturating_sub(passed(frames - time))
        }
    }

    /// A frame shows at `shows`, up to which the game went on at `speed`
    /// percent.
    pub(super) fn goes_on(&mut self, shows: u64, speed: u32) {
        self.speed = speed;
        self.last = Some((shows, self.at(shows)));
    }

    /// A frame shows at `shows`, up to which `since` passed for the game,
    /// which goes at `speed` percent.
    pub(super) fn goes_by(&mut self, since: u64, shows: u64, speed: u32) {
        let own = self.last.map_or(shows, |(_, own)| own + since);
        (self.last, self.speed) = (Some((shows, own)), speed);
    }

    /// The input of the last frame was taken at `time` on the frames' clock.
    /// Gives when that is on the game's.
    pub(super) fn take(&mut self, time: u64) -> u64 {
        self.taken = self.at(time).clamp(self.taken.min(self.now()), self.now());
        self.taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFRESH: u64 = 16_666_667;

    #[test]
    fn a_game_that_is_never_held_has_the_time_of_the_frames() {
        let mut clock = Clock::default();
        for shows in [40, 41, 42, 90, 91].map(|refresh| refresh * REFRESH) {
            clock.goes_on(shows, 100);
            assert_eq!((clock.now(), clock.take(shows - 5_000)), (shows, shows - 5_000));
            assert_eq!(clock.at(shows - 9_000), shows - 9_000);
        }
    }

    #[test]
    fn a_slow_game_s_time_goes_slower_and_a_held_one_s_not_at_all() {
        let mut clock = Clock::default();
        clock.goes_on(1000, 100);
        clock.goes_on(1400, 25);
        assert_eq!(clock.now(), 1100);
        assert_eq!(clock.at(1200), 1050, "half way");
        // Held for a long time, and a frame of 100 after it.
        clock.goes_by(25, 9000, 25);
        assert_eq!((clock.now(), clock.at(8900)), (1125, 1100));
        clock.goes_by(0, 9500, 25);
        assert_eq!(clock.now(), 1125, "the same moment again");
        clock.goes_on(9700, 100);
        assert_eq!(clock.now(), 1325);
        assert!(clock.take(9600) >= 1125);
    }
}
