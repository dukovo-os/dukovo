// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which commit answers what, read from what passed: each app's inputs and
//! sizes against its own commits.
//!
//! An input says nothing about which frame answers it, so it is read only
//! between two silences: nothing was drawn for [`SILENCE`] before it, and
//! its answer is the last frame before nothing is drawn for that long again.
//! A toolkit that glides to where a wheel step leads answers over many
//! frames, so the first is told beside the last.
//! The first frame may be late, up to [`LATE`]: an app that is slow has
//! answered all the same.
//! A size needs no silence, since the app acknowledges its serial.

use std::time::Duration;

use crate::{Passed, Spread, What};

/// How long without a commit with pixels ends the answer to an input.
pub const SILENCE: Duration = Duration::from_millis(300);

const SILENCE_NS: u64 = SILENCE.as_nanos() as u64;

/// How late the first frame of an answer may be.
pub const LATE: Duration = Duration::from_secs(2);

const LATE_NS: u64 = LATE.as_nanos() as u64;

/// A kind of input whose answers are timed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A key that went down.
    Key,
    /// A motion of the pointer.
    Motion,
    /// A step of the wheel, or of two fingers.
    Wheel,
}

/// The times of one kind of input, or of the sizes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answers {
    /// From each to its answer.
    pub times: Vec<Duration>,
    /// From each to the first frame of its answer. A size has one frame that
    /// answers it, and no time here.
    pub first: Vec<Duration>,
    /// How many nothing answered.
    pub unanswered: usize,
    /// How many were left out, since what was drawn after them may not have
    /// been for them.
    pub dropped: usize,
}

impl Answers {
    /// The spread of the times, or none of none.
    pub fn spread(&self) -> Option<Spread> {
        Spread::of(self.times.clone())
    }

    /// The spread of the times to the first frames.
    pub fn first_spread(&self) -> Option<Spread> {
        Spread::of(self.first.clone())
    }

    fn add(&mut self, first: Duration, last: Duration) {
        self.first.push(first);
        self.times.push(last);
    }
}

/// From each key pressed, motion or wheel to the last commit with pixels
/// before [`SILENCE`] without one. An input is left out when a commit with
/// pixels came in the [`SILENCE`] before it, or when another input came
/// before the silence after its answer did. One that nothing answered
/// within [`LATE`], or before the next input, is counted.
pub fn answers(passed: &[Passed], input: Input) -> Answers {
    let mut answers = Answers::default();
    for (at, event) in passed.iter().enumerate() {
        let asked = match input {
            Input::Key => matches!(event.what, What::Key { pressed: true, .. }),
            Input::Motion => matches!(event.what, What::Motion { .. }),
            Input::Wheel => event.what == What::Wheel,
        };
        if !asked {
            continue;
        }
        let under_way = passed[..at]
            .iter()
            .rev()
            .take_while(|before| event.at_ns.saturating_sub(before.at_ns) < SILENCE_NS)
            .any(|before| before.app == event.app && drew(before.what));
        if under_way {
            answers.dropped += 1;
            continue;
        }
        match answer(event, &passed[at + 1..]) {
            Ok(Some((first, last))) => answers.add(first, last),
            Ok(None) => answers.unanswered += 1,
            Err(AnotherInput) => answers.dropped += 1,
        }
    }
    answers
}

/// Another input came before the answer to one ended.
struct AnotherInput;

/// The times from `input` to the first and the last frame its app drew in
/// `after` before it fell silent or went.
fn answer(input: &Passed, after: &[Passed]) -> Result<Option<(Duration, Duration)>, AnotherInput> {
    let (mut first, mut last) = (None, None);
    for next in after.iter().filter(|next| next.app == input.app) {
        let over = match last {
            Some(last) => next.at_ns.saturating_sub(last) >= SILENCE_NS,
            None => next.at_ns.saturating_sub(input.at_ns) >= LATE_NS,
        };
        if over {
            break;
        }
        match next.what {
            What::Went => break,
            What::Key { pressed: true, .. }
            | What::Button { pressed: true, .. }
            | What::Motion { .. }
            | What::Wheel => {
                // Long after the input, with nothing drawn, it is no part of
                // what the app might still answer.
                let since = next.at_ns.saturating_sub(input.at_ns);
                let ignored = last.is_none() && since >= SILENCE_NS;
                return if ignored { Ok(None) } else { Err(AnotherInput) };
            }
            what if drew(what) => {
                first = first.or(Some(next.at_ns));
                last = Some(next.at_ns);
            }
            _ => {}
        }
    }
    let drawn = first.zip(last);
    Ok(drawn.map(|(first, last)| (since(input.at_ns, first), since(input.at_ns, last))))
}

/// From each configure of a new size to the first commit with pixels after
/// the app acknowledged it or a later one. A size is new when it is not the
/// one the window had in the configure before it in `passed`; a configure
/// that leaves the size to the app is none.
pub fn sizes(passed: &[Passed]) -> Answers {
    let mut answers = Answers::default();
    // Each surface's size as of the configure last seen.
    let mut had: Vec<(u32, i32, i32)> = Vec::new();
    for (at, event) in passed.iter().enumerate() {
        let What::Configure { surface, width, height, serial } = event.what else { continue };
        if width <= 0 || height <= 0 {
            continue;
        }
        match had.iter_mut().find(|had| had.0 == surface) {
            Some(had) if (had.1, had.2) == (width, height) => continue,
            Some(had) => (had.1, had.2) = (width, height),
            None => had.push((surface, width, height)),
        }
        match shown(event, &passed[at + 1..], surface, serial) {
            Some(time) => answers.times.push(time),
            None => answers.unanswered += 1,
        }
    }
    answers
}

/// The time from `configure`, of `serial`, to the first frame of `surface`
/// in `after` that follows its acknowledgment.
fn shown(configure: &Passed, after: &[Passed], surface: u32, serial: u32) -> Option<Duration> {
    let mut acknowledged = false;
    for next in after.iter().filter(|next| next.app == configure.app) {
        let What::Commit { surface: of, pixels, acked } = next.what else { continue };
        if of != surface {
            continue;
        }
        // Serials count up and wrap: `acked` is this one or a later one when
        // it is less than half the way round past it.
        acknowledged |= acked.is_some_and(|acked| acked.wrapping_sub(serial) < 1 << 31);
        if acknowledged && pixels {
            return Some(since(configure.at_ns, next.at_ns));
        }
    }
    None
}

/// From `began_ns`, on CLOCK_MONOTONIC, to the first commit with pixels.
pub fn first_frame(passed: &[Passed], began_ns: u64) -> Option<Duration> {
    let first = passed.iter().find(|passed| passed.at_ns >= began_ns && drew(passed.what))?;
    Some(since(began_ns, first.at_ns))
}

/// Whether it was a commit with pixels: a frame.
pub(crate) fn drew(what: What) -> bool {
    matches!(what, What::Commit { pixels: true, .. })
}

pub(crate) fn since(from_ns: u64, to_ns: u64) -> Duration {
    Duration::from_nanos(to_ns.saturating_sub(from_ns))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64, what: What) -> Passed {
        Passed { at_ns: ms * 1_000_000, app: 1, what }
    }

    fn key(ms: u64) -> Passed {
        at(ms, What::Key { code: 30, pressed: true })
    }

    fn release(ms: u64) -> Passed {
        at(ms, What::Key { code: 30, pressed: false })
    }

    fn frame(ms: u64) -> Passed {
        at(ms, What::Commit { surface: 1, pixels: true, acked: None })
    }

    fn times(ms: &[u64]) -> Answers {
        let times = ms.iter().copied().map(Duration::from_millis).collect();
        Answers { times, ..Answers::default() }
    }

    /// Of inputs that one frame each answered.
    fn single(ms: &[u64]) -> Answers {
        let times = times(ms);
        Answers { first: times.times.clone(), ..times }
    }

    #[test]
    fn a_key_is_answered_by_the_last_commit_before_silence() {
        let one = [key(1000), release(1002), frame(1004)];
        assert_eq!(answers(&one, Input::Key), single(&[4]));
        let two = [key(1000), frame(1004), frame(1290), frame(1590)];
        let first = vec![Duration::from_millis(4)];
        assert_eq!(answers(&two, Input::Key), Answers { first, ..times(&[290]) });
        // A commit without pixels draws nothing.
        let empty = What::Commit { surface: 1, pixels: false, acked: None };
        assert_eq!(answers(&[key(1000), frame(1004), at(1010, empty)], Input::Key), single(&[4]));
    }

    #[test]
    fn a_frame_under_way_or_another_input_leaves_an_input_out() {
        let dropped = Answers { dropped: 1, ..Answers::default() };
        assert_eq!(answers(&[frame(900), key(1000), frame(1004)], Input::Key), dropped);
        // A caret that blinked just before the key.
        let caret = [frame(500), frame(1000), key(1100), frame(1104), frame(1500)];
        assert_eq!(answers(&caret, Input::Key), dropped);
        // One that blinks between two silences is no part of the answer.
        let later = [key(1000), frame(1004), frame(1500)];
        assert_eq!(answers(&later, Input::Key), single(&[4]));
        let two = answers(&[key(1000), key(1100), frame(1104)], Input::Key);
        assert_eq!(two, Answers { dropped: 1, ..single(&[4]) });
        // An input that comes while the answer still draws cuts it short.
        let wheel = at(1400, What::Wheel);
        assert_eq!(answers(&[key(1000), frame(1250), wheel], Input::Key), dropped);
    }

    #[test]
    fn a_late_answer_is_one_unless_another_input_came_first() {
        let first = vec![Duration::from_millis(850)];
        let late = answers(&[key(1000), frame(1850), frame(1900)], Input::Key);
        assert_eq!(late, Answers { first, ..times(&[900]) });
        let next = answers(&[key(1000), key(1400), frame(1404)], Input::Key);
        assert_eq!(next, Answers { unanswered: 1, ..single(&[4]) });
    }

    #[test]
    fn each_kind_of_input_is_timed_apart() {
        let motion = What::Motion { surface: 1, x: 1.0, y: 2.0 };
        let passed = [at(1000, motion), frame(1003), at(2000, What::Wheel), frame(2007)];
        assert_eq!(answers(&passed, Input::Motion), single(&[3]));
        assert_eq!(answers(&passed, Input::Wheel), single(&[7]));
        assert_eq!(answers(&passed, Input::Key), Answers::default());
    }

    #[test]
    fn what_nothing_answered_is_counted() {
        let unanswered = Answers { unanswered: 1, ..Answers::default() };
        assert_eq!(answers(&[key(1000), release(1002)], Input::Key), unanswered);
        assert_eq!(answers(&[key(1000), frame(3000)], Input::Key), unanswered);
        assert_eq!(answers(&[key(1000), at(1010, What::Went)], Input::Key), unanswered);
        // Another app's frames answer nothing.
        let other = Passed { app: 2, ..frame(1004) };
        assert_eq!(answers(&[key(1000), other], Input::Key), unanswered);
    }

    fn configure(ms: u64, width: i32, serial: u32) -> Passed {
        at(ms, What::Configure { surface: 1, width, height: 600, serial })
    }

    fn commit(ms: u64, pixels: bool, acked: Option<u32>) -> Passed {
        at(ms, What::Commit { surface: 1, pixels, acked })
    }

    #[test]
    fn a_size_is_answered_by_the_first_frame_after_its_serial_was_acknowledged() {
        // The frame on its way is drawn at the old size; the app skips the
        // size of serial 5 and draws that of 6; the acknowledgment comes
        // before the pixels do.
        let passed = [
            configure(0, 800, 5),
            frame(2),
            configure(10, 810, 6),
            commit(14, true, Some(6)),
            configure(20, 820, 7),
            commit(22, false, Some(7)),
            commit(29, true, None),
        ];
        assert_eq!(sizes(&passed), times(&[14, 4, 9]));
        // One of another surface answers nothing.
        let other = What::Commit { surface: 2, pixels: true, acked: Some(5) };
        let unanswered = Answers { unanswered: 1, ..Answers::default() };
        assert_eq!(sizes(&[configure(0, 800, 5), at(1, other)]), unanswered);
    }

    #[test]
    fn a_configure_of_the_same_size_or_of_none_is_no_new_size() {
        let passed = [
            configure(0, 0, 1),
            commit(3, true, Some(1)),
            configure(10, 800, 2),
            commit(15, true, Some(2)),
            configure(20, 800, 3),
            commit(21, true, Some(3)),
        ];
        assert_eq!(sizes(&passed), times(&[5]));
        // Serials wrap.
        let round = [configure(0, 800, u32::MAX), commit(8, true, Some(1))];
        assert_eq!(sizes(&round), times(&[8]));
    }

    #[test]
    fn the_first_frame_is_timed_from_the_start() {
        let passed = [frame(1), commit(12, false, None), frame(15)];
        assert_eq!(first_frame(&passed, 10_000_000), Some(Duration::from_millis(5)));
        assert_eq!(first_frame(&passed, 20_000_000), None);
    }

    #[test]
    fn answers_have_a_median_and_a_99th_percentile() {
        let spread = times(&[3, 1, 2]).spread().unwrap();
        assert_eq!((spread.median.as_millis(), spread.p99.as_millis()), (2, 3));
        assert_eq!(Answers::default().spread(), None);
    }
}
