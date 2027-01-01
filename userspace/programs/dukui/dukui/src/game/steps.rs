// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Steps of one length from frames of any length ([`FixedStep`]), so that a
//! world moves alike on a screen of 60 pictures a second and on one of 240.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use super::frame::{InputEvent, RenderFrame};
use crate::widget::KeySet;

const SECOND: u64 = 1_000_000_000;

/// The most of a frame's time that is stepped. After a longer gap the world
/// goes on from where it was: what a person could not see did not happen.
const LONGEST: Duration = Duration::from_millis(100);

/// Steps a game's world by one fixed length of time, whatever the frames'.
///
/// A world stepped by each frame's own time moves a little differently on
/// every screen, and a fast ball can pass through a thin wall in a long
/// frame. With steps of one length the same input at the same steps gives
/// the same game.
///
/// ```
/// use dukui::gpu::*;
/// use dukui::prelude::*;
///
/// struct Lander {
///     steps: FixedStep,
///     /// The height at the last step and at the one before.
///     height: [f64; 2],
/// }
///
/// impl Lander {
///     fn frame<C>(&mut self, frame: &RenderFrame<C>, painter: &mut Painter) {
///         for step in self.steps.advance(frame) {
///             let thrust = step.keys_down().contains(KeyCode::Space);
///             let [last, _] = self.height;
///             self.height = [last + if thrust { 0.5 } else { -0.5 }, last];
///         }
///         let [last, before] = self.height;
///         let height = before + (last - before) * self.steps.part();
///         let craft = Rect::new(Point::new(0.0, -height), Size::new(8.0, 8.0));
///         painter.fill(&craft, Color::rgb8(255, 255, 255));
///     }
/// }
/// ```
///
/// Between two steps the screen shows the world on its way from one to the
/// next: [`part`](FixedStep::part) says how far.
#[derive(Clone, Debug)]
pub struct FixedStep {
    per_second: u32,
    /// The time not stepped yet, in parts of a second of which there are
    /// [`SECOND`] times `per_second`, so that nothing is ever rounded away.
    left: u64,
    /// Input of a frame too short for a step, which waits for the next.
    waiting: Vec<InputEvent>,
}

impl FixedStep {
    /// `count` steps a second, at least one and at most 10,000. 240 is a
    /// good number for a game with fast things in it: every usual screen
    /// shows a whole number of steps, or nearly.
    #[must_use]
    pub fn per_second(count: u32) -> FixedStep {
        FixedStep { per_second: count.clamp(1, 10_000), left: 0, waiting: Vec::new() }
    }

    /// The steps of `frame`, in order, each with the input that belongs to
    /// it. Call it once a frame while the world moves.
    ///
    /// Time over a tenth of a second is left out, so a world never makes up
    /// for a window that could not be seen. A frame shorter than a step may
    /// have none; its input then comes with the next one.
    /// [`InputEvent::Leaving`] belongs to no step: look for it in the frame's
    /// own input.
    #[must_use = "the world moves by the steps"]
    pub fn advance<C>(&mut self, frame: &RenderFrame<C>) -> Steps {
        let rate = u64::from(self.per_second);
        let since = frame.since_last().min(LONGEST).as_nanos() as u64;
        let time = self.left + since * rate;
        let count = (time / SECOND) as u32;
        self.left = time % SECOND;
        let input = frame.input();
        let new = input.events().iter().filter(|event| **event != InputEvent::Leaving).cloned();
        if count == 0 {
            self.waiting.extend(new);
            return Steps::none();
        }
        let events: Arc<[InputEvent]> = self.waiting.drain(..).chain(new).collect();
        // What happened since the last frame is spread over this one's steps
        // as it was over the time in which it was gathered, which the time
        // from there to the screen comes after.
        let later = frame.shown_at() - frame.taken_at();
        let last_step = frame.shown_at().before(Duration::from_nanos(self.left / rate));
        let mut ends = Vec::with_capacity(count as usize);
        for number in 1..count {
            let end =
                last_step.before(Duration::from_nanos(u64::from(count - number) * SECOND / rate));
            let from = ends.last().copied().unwrap_or(0);
            let until = events[from..]
                .iter()
                .take_while(|event| event.time().is_none_or(|time| time + later <= end));
            ends.push(from + until.count());
        }
        ends.push(events.len());
        // Found backwards from the keys held now, as a world that stood for
        // some frames heard of none that went meanwhile.
        let mut keys = input.keys_down().clone();
        events.iter().rev().for_each(|event| event.undo(&mut keys));
        Steps { events, ends: ends.into_iter(), from: 0, keys: Arc::new(keys) }
    }

    /// How far the time shown is from the last step to the next, from 0 to
    /// less than 1: draw what moves so far between where it was before the
    /// last step and where it is now.
    #[must_use]
    pub fn part(&self) -> f64 {
        self.left as f64 / SECOND as f64
    }

    /// Forgets the time left over and the input that waits, for a world that
    /// begins anew.
    pub fn reset(&mut self) {
        *self = FixedStep::per_second(self.per_second);
    }
}

/// The steps of one frame, from [`FixedStep::advance`].
#[derive(Debug)]
pub struct Steps {
    events: Arc<[InputEvent]>,
    /// Where each step's events end.
    ends: std::vec::IntoIter<usize>,
    from: usize,
    keys: Arc<KeySet>,
}

impl Steps {
    fn none() -> Steps {
        Steps { events: Arc::new([]), ends: Vec::new().into_iter(), from: 0, keys: Arc::default() }
    }
}

impl Iterator for Steps {
    type Item = Step;

    fn next(&mut self) -> Option<Step> {
        let end = self.ends.next()?;
        let events = self.from..end;
        self.from = end;
        for event in &self.events[events.clone()] {
            if matches!(event, InputEvent::Key(_) | InputEvent::FocusLost) {
                event.hold(Arc::make_mut(&mut self.keys));
            }
        }
        Some(Step { events: self.events.clone(), of_it: events, keys: self.keys.clone() })
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.ends.size_hint()
    }
}

impl ExactSizeIterator for Steps {}

/// One step of a world, with what the person did in its time.
#[derive(Clone, Debug)]
pub struct Step {
    events: Arc<[InputEvent]>,
    of_it: Range<usize>,
    keys: Arc<KeySet>,
}

impl Step {
    /// What happened in the step's time, in order.
    #[must_use]
    pub fn events(&self) -> &[InputEvent] {
        &self.events[self.of_it.clone()]
    }

    /// The keys held at the step's end, by their places.
    #[must_use]
    pub fn keys_down(&self) -> &KeySet {
        &self.keys
    }
}

#[cfg(test)]
mod tests {
    use dukui_platform::Look;

    use super::super::frame::{FrameInput, Moment};
    use super::super::pointer_lock::PointerLock;
    use super::super::theme::GameTheme;
    use super::*;
    use crate::layout::Size;
    use crate::time::FrameTime;
    use crate::widget::KeyCode;

    const MILLISECOND: u64 = 1_000_000;

    /// A frame shown at `shown` milliseconds, `since` after the last, whose
    /// input was taken 10 ms before it shows.
    fn frame(shown: u64, since: u64, events: Vec<InputEvent>, keys: KeySet) -> RenderFrame<()> {
        let moment = Moment {
            shown_at: FrameTime::at(shown * MILLISECOND),
            taken_at: FrameTime::at((shown - 10) * MILLISECOND),
            since_last: Duration::from_millis(since),
            late_for: Duration::ZERO,
            size: Size::new(10.0, 10.0),
            scale: 1.0,
            theme: GameTheme::for_tests(&Look::default()),
        };
        RenderFrame::new(FrameInput::new(events, keys, PointerLock::Free), moment)
    }

    fn at(event: InputEvent, milliseconds: u64) -> InputEvent {
        event.stamped(Duration::from_millis(milliseconds))
    }

    #[test]
    fn no_time_is_lost_or_made_whatever_the_frames_are() {
        let mut steps = FixedStep::per_second(240);
        let mut count = 0;
        // Frames of 7 ms: ten seconds' worth and a little.
        for number in 1..=1_429 {
            count += steps.advance(&frame(100 + number * 7, 7, vec![], KeySet::default())).len();
            assert!((0.0..1.0).contains(&steps.part()));
        }
        assert_eq!(count, 1_429 * 7 * 240 / 1_000);
        let whole = 1_429.0 * 7.0 * 0.24;
        assert!((steps.part() - (whole - f64::floor(whole))).abs() < 1e-6);
    }

    #[test]
    fn a_long_gap_is_cut_to_a_tenth_of_a_second() {
        let mut steps = FixedStep::per_second(240);
        assert_eq!(steps.advance(&frame(5_000, 4_000, vec![], KeySet::default())).len(), 24);
        assert_eq!(steps.part(), 0.0);
    }

    #[test]
    fn each_input_is_in_the_step_of_its_time() {
        let mut steps = FixedStep::per_second(200);
        // The frame's four steps are the 20 ms up to 1000, whose input is of
        // the 20 ms up to 990: 971 falls in the first, 978 in the second,
        // 986 in the last.
        let events = vec![
            at(InputEvent::key_down(KeyCode::KeyA), 971),
            at(InputEvent::key_down(KeyCode::KeyD), 978),
            at(InputEvent::key_up(KeyCode::KeyA), 986),
        ];
        let mut held = KeySet::default();
        held.press(KeyCode::KeyD);
        let found: Vec<(usize, Vec<KeyCode>)> = steps
            .advance(&frame(1_000, 20, events, held))
            .map(|step| (step.events().len(), step.keys_down().iter().collect()))
            .collect();
        let both = || vec![KeyCode::KeyA, KeyCode::KeyD];
        let mut counts = found.iter().map(|(count, _)| *count);
        assert!(counts.by_ref().eq([1, 1, 0, 1]));
        assert_eq!(found[0].1, [KeyCode::KeyA]);
        for step in &found[1..3] {
            assert!(both().iter().all(|key| step.1.contains(key)));
        }
        assert_eq!(found[3].1, [KeyCode::KeyD]);
        // A key held goes on in the next frame's steps.
        let mut held = KeySet::default();
        held.press(KeyCode::KeyD);
        let mut next = steps.advance(&frame(1_020, 20, vec![], held));
        assert!(next.all(|step| step.keys_down().contains(KeyCode::KeyD)));
    }

    #[test]
    fn a_world_that_stood_goes_on_with_the_keys_held_now() {
        let holding = |code| {
            let mut held = KeySet::default();
            held.press(code);
            held
        };
        let mut steps = FixedStep::per_second(240);
        let press = at(InputEvent::key_down(KeyCode::KeyW), 985);
        let _ = steps.advance(&frame(1_000, 20, vec![press], holding(KeyCode::KeyW)));
        // Meanwhile W was let go and D pressed, in frames with no step.
        let space = at(InputEvent::key_down(KeyCode::Space), 2_980);
        let mut held = holding(KeyCode::KeyD);
        held.press(KeyCode::Space);
        let on: Vec<Step> = steps.advance(&frame(3_000, 20, vec![space], held)).collect();
        assert!(on.iter().all(|step| step.keys_down().contains(KeyCode::KeyD)));
        assert!(!on.iter().any(|step| step.keys_down().contains(KeyCode::KeyW)));
        let first = on.iter().position(|step| step.keys_down().contains(KeyCode::Space));
        assert_eq!(first, on.iter().position(|step| !step.events().is_empty()));
    }

    #[test]
    fn a_frame_with_no_step_keeps_its_input_for_the_next() {
        let mut steps = FixedStep::per_second(60);
        let press = at(InputEvent::key_down(KeyCode::Space), 994);
        let mut held = KeySet::default();
        held.press(KeyCode::Space);
        assert_eq!(steps.advance(&frame(1_005, 5, vec![press.clone()], held.clone())).len(), 0);
        let lost = InputEvent::FocusLost;
        let after: Vec<Step> =
            steps.advance(&frame(1_020, 15, vec![lost.clone()], KeySet::default())).collect();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].events(), [press, lost]);
        assert_eq!(after[0].keys_down().iter().count(), 0);
    }
}
