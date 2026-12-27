// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frame of an animation the app draws itself, as `frames` gives it
//! (section 18.2 of the design).

use std::ops::{Add, Sub};
use std::time::Duration;

use crate::recording::kept::Own;

/// Marks a moment on the clock that frames are shown by, which never
/// jumps, whatever becomes of the time of day. A test's clock drives it.
///
/// One less another is the time between them, none where the second is the
/// later, and one and a [`Duration`] is another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FrameTime(u64);

impl FrameTime {
    /// The moment `nanoseconds` on the frames' clock.
    pub(crate) fn at(nanoseconds: u64) -> FrameTime {
        FrameTime(nanoseconds)
    }

    /// The moment `time` before it.
    pub(crate) fn before(self, time: Duration) -> FrameTime {
        FrameTime(self.0.saturating_sub(u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)))
    }
}

impl Sub for FrameTime {
    type Output = Duration;

    fn sub(self, earlier: FrameTime) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(earlier.0))
    }
}

impl Add<Duration> for FrameTime {
    type Output = FrameTime;

    fn add(self, time: Duration) -> FrameTime {
        let time = u64::try_from(time.as_nanos()).unwrap_or(u64::MAX);
        FrameTime(self.0.saturating_add(time))
    }
}

/// Describes the frame about to be built, which `frames` gives an animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    shown_at: FrameTime,
    since_last: Duration,
}

impl Frame {
    pub(crate) fn new(shown_at: FrameTime, last: Option<FrameTime>) -> Frame {
        Frame { shown_at, since_last: last.map_or(Duration::ZERO, |last| shown_at - last) }
    }

    /// When the frame will be on the screen. An animation drawn as it
    /// stands at this moment moves evenly at any refresh rate.
    #[must_use]
    pub fn shown_at(self) -> FrameTime {
        self.shown_at
    }

    /// How long after the last frame that is: how far to move what moves.
    /// It is zero for the first, and for the first after a rest, so that
    /// what moved goes on from where it was.
    #[must_use]
    pub fn since_last(self) -> Duration {
        self.since_last
    }
}

impl Own for FrameTime {
    fn keep(&self) -> Result<serde_json::Value, crate::recording::kept::Unkept> {
        self.0.keep()
    }

    fn back(from: &serde_json::Value) -> Option<FrameTime> {
        u64::back(from).map(FrameTime)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moments_differ_by_the_time_between_them_and_never_by_less_than_none() {
        let one = FrameTime::at(1_000);
        let two = one + Duration::from_nanos(500);
        assert_eq!(two - one, Duration::from_nanos(500));
        assert_eq!(one - two, Duration::ZERO);
        assert!(one < two);
        assert_eq!(one + Duration::MAX, FrameTime::at(u64::MAX));
    }

    #[test]
    fn a_first_frame_comes_after_no_time() {
        let shown_at = FrameTime::at(90);
        assert_eq!(Frame::new(shown_at, None).since_last(), Duration::ZERO);
        let frame = Frame::new(shown_at, Some(FrameTime::at(50)));
        assert_eq!(frame.since_last(), Duration::from_nanos(40));
    }
}
