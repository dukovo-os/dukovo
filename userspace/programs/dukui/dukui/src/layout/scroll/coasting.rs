// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a scroll that runs on a layer keeps beside its offset: the fingers'
//! kinetic state, and what the next paint tells the render thread of the
//! scroll's motion (sections 11.6 and 35.4).
//!
//! A wheel moves the offset at once. Fingers drag it, stretching past an
//! end; when they lift, the coast or the spring back begins on the render
//! thread, and this keeps the same motion to know where the content is
//! between frames. The render thread starts a motion at the first frame
//! that draws it, a little after the lift, so where it has the content
//! and where this reckons it differ by a few pixels while it runs; when
//! the motion arrives, or a touch stops it where it shows, the render
//! thread says where the content is, and the offset becomes that. Until
//! it says where a stop left the content, the fingers' moves are held
//! back rather than told, so that the content never jumps to where this
//! reckoned it; they go on from the render thread's place. When the rows
//! that show move down the content or up it, as when a row above them is
//! measured, the fingers and the motion go on from their new place
//! ([`Coasting::shifted`]), and where an end of the content comes nearer,
//! the motion rests at it ([`Coasting::held_to`]). A list and a plain scroll both scroll this way,
//! each with its own offset and limit.
//!
//! What the window server draws in a place of the content, as a Terminal, is
//! laid by what a frame says. Content with such a place goes by frames
//! ([`Coasting::go_by_frames`]): each says where it is, and the render thread
//! moves it by no motion of its own, which would leave the place behind.

use std::cell::Cell;
use std::time::Duration;

use dukui_render::motion::Motion;

use crate::render::{Going, Scrolled};
use crate::widget::{ScrollDelta, ScrollPhase};

use super::{Kinetic, Released};

/// Where a scroll gesture left the offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moved {
    /// The offset to show: past an end while the content stretches.
    pub(crate) offset: f64,
    /// Whether the scroll took the gesture, so it is laid out and painted
    /// again; else it is at its end and leaves the gesture to the scroll
    /// around it.
    pub(crate) handled: bool,
}

/// A touch's stop of the render thread's coast, until the render thread
/// says where it stopped the content.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stop {
    /// The next paint tells it; this reckoned the content at the offset.
    Due(f64),
    /// The render thread was told it; this reckoned the content at the
    /// offset.
    Told(f64),
}

/// How the content changed under a motion that the render thread runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shift {
    /// How far the rows that show moved along it that the render thread was
    /// not told yet.
    due: f64,
    /// The motion it goes on by and where that rests, which the render
    /// thread was not told yet, as an end came nearer.
    held: Option<(Motion, f64)>,
    /// Whether it changed at all: the motion's arrival may then have
    /// crossed the news on its way, and say the place before it.
    any: bool,
}

/// One axis's coasting scroll, beside its offset.
#[derive(Debug)]
pub(crate) struct Coasting {
    kinetic: Kinetic,
    /// How fast the motion that runs moved the content when it was last
    /// followed, in logical pixels a second.
    speed: f64,
    /// The coast or the spring that began when the fingers lifted, which
    /// the next paint hands the render thread.
    released: Cell<Option<Released>>,
    /// A touch's stop of the render thread's coast, from the touch until
    /// the render thread says where the content stopped.
    stop: Cell<Option<Stop>>,
    /// How the content changed since the motion began, of which the next
    /// paint tells the render thread the last part.
    shift: Cell<Shift>,
    /// When the motion that runs was last followed, or began, in
    /// nanoseconds.
    followed: u64,
    /// The scroll the render thread was last told, in device pixels.
    sent: Cell<Option<f64>>,
    /// The device pixels to a logical pixel at the last paint.
    scale: Cell<f64>,
    /// Whether each frame says where the content is, and the render thread
    /// moves it by nothing else.
    by_frames: bool,
}

impl Default for Coasting {
    fn default() -> Self {
        Self {
            kinetic: Kinetic::default(),
            speed: 0.0,
            released: Cell::new(None),
            stop: Cell::new(None),
            shift: Cell::new(Shift::default()),
            followed: 0,
            sent: Cell::new(None),
            scale: Cell::new(1.0),
            by_frames: false,
        }
    }
}

impl Coasting {
    /// Moves the content from `offset` as `scroll` says, `delta` of it
    /// along this axis, with the content scrolling no further than `limit`.
    /// Fingers stretch the content past an end where `stretches`, and a
    /// lift's coast stops where `snap` puts it.
    pub(crate) fn scrolled(
        &mut self,
        offset: f64,
        limit: f64,
        delta: f64,
        scroll: &ScrollDelta,
        stretches: bool,
        snap: impl Fn(f64) -> f64,
    ) -> Moved {
        let time = nanos(scroll.time());
        let mut shown = offset;
        let mut handled = false;
        if scroll.phase() == ScrollPhase::Begin
            && let Some(here) = self.stop(time)
        {
            shown = here;
            handled = true;
        }
        if delta != 0.0 {
            shown = if scroll.precise() {
                self.kinetic.drag(shown, delta, limit, time, stretches)
            } else {
                self.kinetic.rested();
                self.released.set(None);
                self.shift.take();
                (shown + delta).clamp(0.0, limit.max(0.0))
            };
        }
        if scroll.phase() == ScrollPhase::End {
            self.shift.take();
            self.followed = time;
            let released = self.kinetic.release(shown, limit, time, snap);
            self.speed = released.map_or(0.0, |released| released.velocity);
            self.released.set(released);
            return Moved { offset: shown, handled: true };
        }
        Moved { offset: shown, handled: handled || shown != offset }
    }

    /// A touch at `time`, in nanoseconds, stops a coast where it is, and
    /// gives where this reckons that is. A lift's motion the render thread
    /// was not told yet ends with it.
    pub(crate) fn stop(&mut self, time: u64) -> Option<f64> {
        let here = self.kinetic.stop(time)?;
        self.released.set(None);
        // The render thread stops the content short of a shift not told.
        self.stop.set(Some(Stop::Due(here - self.shift.take().due)));
        Some(here)
    }

    /// The rows that show moved `by` down the content, or the offset was
    /// set `by` further on: the fingers go on from there, and a motion
    /// that runs moves with the rows. A stop's place is still the one it
    /// was told at, and [`Coasting::settled`] adds what the offset moved
    /// since.
    pub(crate) fn shifted(&mut self, by: f64) {
        if by == 0.0 {
            return;
        }
        self.kinetic.shift(by);
        if let Some(released) = self.released.get() {
            let (from, target) = (released.from + by, released.target + by);
            self.released.set(Some(Released { from, target, ..released }));
        } else if self.kinetic.moving() {
            let Shift { due, held, .. } = self.shift.get();
            let held = held.map(|(motion, target)| (motion, target + by));
            self.shift.set(Shift { due: due + by, held, any: true });
        }
    }

    /// The content scrolls to `limit` at most now: a motion that runs rests
    /// no further than that, nor before the start.
    pub(crate) fn held_to(&mut self, limit: f64) {
        let Some(held) = self.kinetic.hold(limit, self.followed) else { return };
        self.speed = held.velocity;
        if self.released.get().is_some() {
            self.released.set(Some(held));
        } else {
            let on = Some((held.motion, held.target));
            self.shift.set(Shift { held: on, any: true, ..self.shift.get() });
        }
    }

    /// Whether each frame says where the content is from now on, which is at
    /// `offset`, or the render thread has its motions. One that runs goes on
    /// from there either way.
    pub(crate) fn go_by_frames(&mut self, by_frames: bool, offset: f64) {
        if std::mem::replace(&mut self.by_frames, by_frames) == by_frames || by_frames {
            return;
        }
        if let Some((motion, target)) = self.kinetic.motion().zip(self.kinetic.target()) {
            let velocity = self.speed;
            self.released.set(Some(Released { motion, from: offset, target, velocity }));
        }
    }

    /// How the scroll moved since the last paint, as the render thread is
    /// told it, from the offset the UI thread knows in logical pixels at
    /// `scale` device pixels each: a lift's motion, from where the fingers
    /// left the content if the render thread has it elsewhere; a touch's
    /// stop; while it follows the render thread's motion, how far the rows
    /// moved under it and where it rests now, or nothing; nothing while it waits to hear where a
    /// stop left the content; else a jump to the offset.
    pub(crate) fn change(&self, offset: f64, scale: f64) -> Scrolled {
        self.scale.set(scale);
        let device = offset * scale;
        if self.by_frames {
            self.released.set(None);
            self.stop.set(None);
            self.shift.take();
            let is_there = self.sent.replace(Some(device)) == Some(device);
            return if is_there { Scrolled::Kept } else { Scrolled::Jumped(device) };
        }
        if let Some(released) = self.released.take() {
            let stopped = self.stop.take().is_some();
            let last = self.sent.replace(Some(device));
            let from = released.from * scale;
            return Scrolled::Released {
                motion: released.motion,
                from: (stopped || last != Some(from)).then_some(from),
                target: released.target * scale,
                velocity: released.velocity * scale,
            };
        }
        match self.stop.get() {
            Some(Stop::Due(here)) => {
                self.stop.set(Some(Stop::Told(here)));
                return Scrolled::Stopped;
            }
            Some(Stop::Told(_)) => return Scrolled::Kept,
            None => {}
        }
        let last = self.sent.replace(Some(device));
        let shift = self.shift.get();
        if self.kinetic.moving() && (shift.due != 0.0 || shift.held.is_some()) {
            self.shift.set(Shift { due: 0.0, held: None, ..shift });
            let by = shift.due * scale;
            return match shift.held {
                Some((motion, target)) => Scrolled::Held { by, motion, target: target * scale },
                None => Scrolled::Shifted(by),
            };
        }
        if self.kinetic.moving() || last == Some(device) {
            return Scrolled::Kept;
        }
        Scrolled::Jumped(device)
    }

    /// Where the coast or the spring the render thread runs is at `now`, in
    /// nanoseconds, while one runs.
    pub(crate) fn follow(&mut self, now: u64) -> Option<f64> {
        let sample = self.kinetic.sample(now)?;
        self.followed = now;
        if sample.settled {
            self.kinetic.rested();
        }
        self.speed = sample.velocity;
        Some(sample.value)
    }

    /// The motion the content moves on by now, at `scale` device pixels to
    /// a logical one, for a layer that the render thread has just been
    /// given and that nothing moves yet.
    pub(crate) fn going(&self, scale: f64) -> Option<Going> {
        if self.by_frames {
            return None;
        }
        let (motion, target) = (self.kinetic.motion()?, self.kinetic.target()?);
        Some(Going { motion, target: target * scale, velocity: self.speed * scale })
    }

    /// The render thread's latest motion of the scroll arrived at `value`,
    /// in device pixels, while the offset is `offset`: the offset to take,
    /// if the motion is one this follows. A told stop's place moves the
    /// offset by how far the render thread's stop is from where this
    /// reckoned it, so the fingers' moves since go on from there. A motion
    /// that arrives while a lift's or a stop waits for the next paint is an
    /// earlier one, which they end.
    pub(crate) fn settled(&mut self, offset: f64, value: f64) -> Option<f64> {
        if self.by_frames {
            // That was a motion of before, which a frame has ended.
            return None;
        }
        let at = value / self.scale.get();
        match self.stop.get() {
            Some(Stop::Told(here)) => {
                self.stop.set(None);
                self.sent.set(Some(value));
                let by = at - here;
                self.kinetic.shift(by);
                return Some(if offset == here { at } else { offset + by });
            }
            Some(Stop::Due(_)) => return None,
            None => {}
        }
        if self.released.get().is_some() || !self.kinetic.moving() {
            return None;
        }
        let shift = self.shift.take();
        let rest = if shift.any { self.kinetic.target().unwrap_or(at) } else { at };
        self.kinetic.rested();
        // The render thread was not told of an end that came nearer, and is
        // past it: the next paint has it jump there.
        let there = shift.held.is_none().then_some((rest - shift.due) * self.scale.get());
        self.sent.set(there);
        Some(rest)
    }

    /// The render thread's layer was made anew, so the next paint tells it
    /// the offset again; a stop it was told goes with the old layer.
    pub(crate) fn resend(&self) {
        self.sent.set(None);
        self.stop.set(None);
        self.shift.set(Shift { due: 0.0, held: None, ..self.shift.get() });
    }

    /// The render thread is gone, with every motion it was told or was to
    /// be: the next is told the offset alone.
    pub(crate) fn unmoved(&mut self) {
        self.rested();
        self.resend();
    }

    /// The offset was set by other means, which end the motion, a lift's
    /// the render thread was not told, and a stop.
    pub(crate) fn rested(&mut self) {
        self.kinetic.rested();
        self.released.set(None);
        self.shift.take();
        if self.stop.take().is_some() {
            // The render thread has the content where it stopped it.
            self.sent.set(None);
        }
    }

    /// Whether the content moves on its own, or the fingers hold it.
    pub(crate) fn active(&self) -> bool {
        self.kinetic.moving() || self.kinetic.dragging()
    }

    /// Whether the content moves on its own.
    pub(crate) fn moving(&self) -> bool {
        self.kinetic.moving()
    }
}

/// `time` as nanoseconds.
fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::super::kinetic::TIME_CONSTANT;
    use super::*;
    use crate::layout::{Point, Vector};

    /// A millisecond, in the nanoseconds of a frame's clock.
    const MS: u64 = 1_000_000;
    const LIMIT: f64 = 10_000.0;

    /// A move of the fingers or the wheel at `milliseconds`.
    fn scroll(by: f64, precise: bool, phase: ScrollPhase, milliseconds: u64) -> ScrollDelta {
        let time = Duration::from_millis(milliseconds);
        ScrollDelta::new(Point::new(0.0, 0.0), Vector::new(0.0, by), precise, phase, time)
    }

    /// Fingers that go down at 0 ms and move `by` every 10 ms, `moves` times:
    /// where the content shows.
    fn drag(coasting: &mut Coasting, from: f64, by: f64, moves: u64) -> f64 {
        let mut shown = from;
        for step in 0..moves {
            let phase = if step == 0 { ScrollPhase::Begin } else { ScrollPhase::Update };
            let moved = coasting.scrolled(
                shown,
                LIMIT,
                by,
                &scroll(by, true, phase, step * 10),
                true,
                |stop| stop,
            );
            shown = moved.offset;
        }
        shown
    }

    fn lift(coasting: &mut Coasting, at: f64, milliseconds: u64) -> Moved {
        let end = scroll(0.0, true, ScrollPhase::End, milliseconds);
        coasting.scrolled(at, LIMIT, 0.0, &end, true, |stop| stop)
    }

    #[test]
    fn a_wheel_moves_the_offset_at_once_within_its_ends() {
        let mut coasting = Coasting::default();
        let mut by = |offset, delta| {
            coasting.scrolled(
                offset,
                100.0,
                delta,
                &scroll(delta, false, ScrollPhase::Update, 0),
                true,
                |s| s,
            )
        };
        assert_eq!(by(10.0, 30.0), Moved { offset: 40.0, handled: true });
        assert_eq!(by(90.0, 30.0), Moved { offset: 100.0, handled: true });
        assert_eq!(by(100.0, 30.0), Moved { offset: 100.0, handled: false }, "at its end");
        assert_eq!(by(40.0, 0.0), Moved { offset: 40.0, handled: false }, "no movement");
        assert!(!coasting.active());
    }

    #[test]
    fn fingers_drag_the_offset_and_hold_it_until_they_lift() {
        let mut coasting = Coasting::default();
        assert_eq!(drag(&mut coasting, 100.0, 20.0, 4), 180.0);
        assert!(coasting.active() && !coasting.moving());
    }

    #[test]
    fn fingers_stretch_the_content_past_its_end_unless_motion_is_reduced() {
        let mut coasting = Coasting::default();
        let drag_up = |coasting: &mut Coasting, stretches| {
            let up = scroll(-40.0, true, ScrollPhase::Update, 0);
            coasting.scrolled(0.0, LIMIT, -40.0, &up, stretches, |stop| stop).offset
        };
        let stretched = drag_up(&mut coasting, true);
        assert!(stretched < 0.0 && stretched > -40.0, "{stretched}");
        assert_eq!(drag_up(&mut Coasting::default(), false), 0.0);
    }

    #[test]
    fn a_lift_after_a_flick_starts_a_coast_the_next_paint_hands_the_render_thread() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        assert!(lift(&mut coasting, at, 50).handled);
        assert!(coasting.moving());
        let Scrolled::Released { motion, from, target, velocity } = coasting.change(at, 2.0) else {
            panic!("a flick's lift releases a coast");
        };
        assert!(matches!(motion, Motion::Coast(_)));
        assert_eq!(from, Some(2.0 * at), "the fingers' last place was never told");
        assert!(target > 2.0 * at, "it runs on past where the fingers left it: {target}");
        assert!(velocity > 0.0);
        assert_eq!(coasting.change(at, 2.0), Scrolled::Kept, "it is told once");
    }

    #[test]
    fn content_that_goes_by_frames_is_where_each_says_and_has_no_motion_of_its_own() {
        let mut coasting = Coasting::default();
        coasting.go_by_frames(true, 0.0);
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        assert_eq!(
            (coasting.change(at, 2.0), coasting.going(2.0)),
            (Scrolled::Jumped(2.0 * at), None)
        );
        let on = coasting.follow(100 * MS).expect("it coasts on");
        assert!(on > at);
        assert_eq!(coasting.change(on, 2.0), Scrolled::Jumped(2.0 * on));
        assert_eq!(coasting.change(on, 2.0), Scrolled::Kept, "it is told once");
        // What the render thread tells of a motion is of one before.
        assert_eq!(coasting.settled(on, 0.0), None);
        // A touch leaves it where the last frame had it, and the fingers go on.
        let here = coasting.stop(110 * MS).expect("it was moving");
        assert_eq!(coasting.change(here, 2.0), Scrolled::Jumped(2.0 * here));
        assert_eq!(coasting.change(here + 5.0, 2.0), Scrolled::Jumped(2.0 * (here + 5.0)));
    }

    #[test]
    fn a_coast_goes_from_the_render_thread_to_the_frames_and_back_from_where_it_is() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        let Scrolled::Released { target: rest, .. } = coasting.change(at, 1.0) else {
            panic!("the render thread has it");
        };
        let on = coasting.follow(100 * MS).expect("it coasts on");
        coasting.go_by_frames(true, on);
        assert_eq!(coasting.change(on, 1.0), Scrolled::Jumped(on), "which ends the motion there");
        let on = coasting.follow(120 * MS).expect("it coasts on");
        assert_eq!(coasting.change(on, 1.0), Scrolled::Jumped(on));
        coasting.go_by_frames(false, on);
        let Scrolled::Released { from, target, velocity, .. } = coasting.change(on, 1.0) else {
            panic!("the render thread has it again");
        };
        assert_eq!((from, target), (None, rest));
        assert!(velocity > 0.0);
    }

    #[test]
    fn a_slow_lift_leaves_the_content_where_the_fingers_left_it() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 50.0, 0.1, 5);
        assert!(lift(&mut coasting, at, 50).handled);
        assert!(!coasting.moving());
        assert_eq!(coasting.change(at, 1.0), Scrolled::Jumped(at));
    }

    #[test]
    fn a_stretch_lifted_springs_back_to_its_end() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, -30.0, 3);
        assert!(at < 0.0);
        lift(&mut coasting, at, 30);
        let Scrolled::Released { motion, target, .. } = coasting.change(at, 1.0) else {
            panic!("a stretch released springs back");
        };
        assert!(matches!(motion, Motion::Spring { .. }));
        assert_eq!(target, 0.0);
    }

    #[test]
    fn a_touch_stops_a_coast_where_it_is_and_the_render_thread_is_told() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.change(at, 1.0);
        let here = coasting.stop(50_000_000 + 100_000_000).expect("a coast runs");
        assert!(here > at);
        assert!(!coasting.moving());
        assert_eq!(coasting.change(here, 1.0), Scrolled::Stopped);
        assert_eq!(coasting.stop(300_000_000), None, "nothing runs to stop");
    }

    #[test]
    fn the_first_move_of_fingers_stops_a_coast_and_goes_on_from_there() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.change(at, 1.0);
        let begin = scroll(10.0, true, ScrollPhase::Begin, 150);
        let moved = coasting.scrolled(at, LIMIT, 10.0, &begin, true, |stop| stop);
        assert!(moved.handled);
        assert!(moved.offset > at + 10.0, "from where the coast was at 150 ms: {}", moved.offset);
        assert!(!coasting.moving() && coasting.active());
        assert_eq!(coasting.change(moved.offset, 1.0), Scrolled::Stopped);
    }

    #[test]
    fn a_wheel_turn_ends_a_coast_that_runs() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        let wheel = scroll(30.0, false, ScrollPhase::Update, 100);
        let moved = coasting.scrolled(at, LIMIT, 30.0, &wheel, true, |stop| stop);
        assert_eq!(moved.offset, at + 30.0);
        assert!(!coasting.moving());
        assert_eq!(coasting.change(moved.offset, 1.0), Scrolled::Jumped(moved.offset));
    }

    #[test]
    fn the_coast_is_followed_to_where_it_is_and_rests_where_the_render_thread_stopped_it() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.change(at, 2.0);
        let early = coasting.follow(150_000_000).expect("a coast runs");
        assert!(early > at);
        assert!(coasting.moving());
        let stop = coasting.settled(early, 2.0 * 197.0).expect("a coast was running");
        assert_eq!(stop, 197.0, "in logical pixels");
        assert!(!coasting.moving());
        assert_eq!(coasting.follow(60_000_000_000), None);
        assert_eq!(coasting.change(stop, 2.0), Scrolled::Kept, "the render thread is there");
        assert_eq!(coasting.settled(stop, 500.0), None, "nothing runs that arrives");
    }

    #[test]
    fn a_lift_after_the_last_move_was_told_starts_from_where_the_render_thread_has_it() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        assert_eq!(coasting.change(at, 1.0), Scrolled::Jumped(at));
        lift(&mut coasting, at, 50);
        assert!(matches!(coasting.change(at, 1.0), Scrolled::Released { from: None, .. }));
    }

    #[test]
    fn a_stop_s_place_is_taken_from_the_render_thread_and_the_fingers_go_on_from_it() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.change(at, 1.0);
        let begin = scroll(10.0, true, ScrollPhase::Begin, 150);
        let here = coasting.scrolled(at, LIMIT, 10.0, &begin, true, |stop| stop).offset;
        assert_eq!(coasting.change(here, 1.0), Scrolled::Stopped);
        let update = scroll(5.0, true, ScrollPhase::Update, 160);
        let moved = coasting.scrolled(here, LIMIT, 5.0, &update, true, |stop| stop).offset;
        assert_eq!(moved, here + 5.0);
        assert_eq!(coasting.change(moved, 1.0), Scrolled::Kept, "held until the stop's place");
        // The render thread started the coast a frame after the lift, so it
        // stopped the content short of where this reckoned.
        let stopped = here - 10.0 - 12.0;
        let taken = coasting.settled(moved, stopped).expect("the stop's place");
        let since = taken - stopped;
        assert!((since - 15.0).abs() < 1e-9, "the fingers' moves since the touch: {since}");
        assert_eq!(coasting.change(taken, 1.0), Scrolled::Jumped(taken));
        let next = scroll(5.0, true, ScrollPhase::Update, 170);
        let on = coasting.scrolled(taken, LIMIT, 5.0, &next, true, |stop| stop).offset;
        assert_eq!(on, taken + 5.0);
        assert_eq!(coasting.change(on, 1.0), Scrolled::Jumped(on));
    }

    #[test]
    fn a_touch_alone_rests_exactly_where_the_render_thread_stopped_the_coast() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.change(at, 1.5);
        let here = coasting.stop(150_000_000).expect("a coast runs");
        assert_eq!(coasting.change(here, 1.5), Scrolled::Stopped);
        assert_eq!(coasting.settled(here, 300.0), Some(200.0));
        assert_eq!(coasting.change(200.0, 1.5), Scrolled::Kept);
    }

    #[test]
    fn a_motion_that_arrives_before_a_lift_or_a_stop_is_told_is_an_earlier_one() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        assert_eq!(coasting.settled(at, 9_999.0), None, "the lift is not told yet");
        assert!(coasting.moving());
        assert!(matches!(coasting.change(at, 1.0), Scrolled::Released { .. }));
        let here = coasting.stop(150_000_000).expect("a coast runs");
        assert_eq!(coasting.settled(here, 9_999.0), None, "the stop is not told yet");
        assert_eq!(coasting.change(here, 1.0), Scrolled::Stopped);
    }

    #[test]
    fn a_new_flick_within_a_frame_of_a_stop_coasts_from_where_the_fingers_left_it() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.change(at, 1.0);
        let mut shown = coasting.stop(150_000_000).expect("a coast runs");
        for step in 1..=4 {
            let phase = if step == 1 { ScrollPhase::Begin } else { ScrollPhase::Update };
            let fingers = scroll(20.0, true, phase, 150 + step * 10);
            shown = coasting.scrolled(shown, LIMIT, 20.0, &fingers, true, |stop| stop).offset;
        }
        lift(&mut coasting, shown, 200);
        let Scrolled::Released { from, .. } = coasting.change(shown, 1.0) else {
            panic!("the second flick coasts");
        };
        assert_eq!(from, Some(shown), "the render thread has the content elsewhere");
        assert_eq!(coasting.change(shown, 1.0), Scrolled::Kept, "the stop is not told after it");
    }

    #[test]
    fn an_offset_set_while_a_stop_is_told_is_jumped_to() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.change(at, 1.0);
        let here = coasting.stop(150_000_000).expect("a coast runs");
        coasting.change(here, 1.0);
        coasting.rested();
        assert_eq!(coasting.change(at, 1.0), Scrolled::Jumped(at));
        assert_eq!(coasting.settled(at, 9_999.0), None, "the stop went with it");
    }

    #[test]
    fn an_offset_set_by_other_means_ends_the_motion() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.rested();
        assert!(!coasting.moving());
        assert_eq!(coasting.follow(150_000_000), None);
        assert_eq!(coasting.change(at, 1.0), Scrolled::Jumped(at), "the lift is not told");
    }

    #[test]
    fn rows_that_move_under_the_fingers_take_the_fingers_with_them() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 100.0, 20.0, 4);
        coasting.change(at, 1.0);
        coasting.shifted(40.0);
        let next = scroll(20.0, true, ScrollPhase::Update, 40);
        let moved = coasting.scrolled(at + 40.0, LIMIT, 20.0, &next, true, |stop| stop);
        assert_eq!(moved.offset, at + 60.0);
        assert_eq!(coasting.change(moved.offset, 1.0), Scrolled::Jumped(at + 60.0));
    }

    #[test]
    fn a_coast_rests_at_an_end_that_came_nearer_and_the_render_thread_is_told_once() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 5_000.0, -20.0, 5);
        lift(&mut coasting, at, 50);
        let Scrolled::Released { motion, target, .. } = coasting.change(at, 2.0) else {
            panic!("a flick's lift releases a coast");
        };
        // Rows above proved shorter: the content's start is 4,500 nearer.
        let before = coasting.follow(150_000_000).expect("a coast runs");
        coasting.shifted(-4_500.0);
        coasting.held_to(LIMIT);
        assert!(target / 2.0 - 4_500.0 < 0.0, "its speed takes it past the start");
        let here = before - 4_500.0;
        assert_eq!(
            coasting.change(here, 2.0),
            Scrolled::Held { by: -9_000.0, motion, target: 0.0 }
        );
        coasting.held_to(LIMIT);
        assert_eq!(coasting.change(here, 2.0), Scrolled::Kept, "it is told once");
        let next = coasting.follow(160_000_000).expect("it goes on");
        assert!(next < here && next > 0.0, "from {here} to {next}");
        assert_eq!(coasting.follow(9_000_000_000), Some(0.0));
    }

    #[test]
    fn a_coast_that_is_past_an_end_that_came_nearer_springs_back_to_it() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.change(at, 1.0);
        let here = coasting.follow(150_000_000).expect("a coast runs");
        coasting.held_to(here - 30.0);
        let Scrolled::Held { by, motion, target } = coasting.change(here, 1.0) else {
            panic!("the render thread is told where it rests");
        };
        assert_eq!((by, target), (0.0, here - 30.0));
        assert!(matches!(motion, Motion::Spring(_)), "{motion:?}");
        assert_eq!(coasting.follow(9_000_000_000), Some(here - 30.0));
    }

    #[test]
    fn a_lift_not_told_yet_is_told_with_the_end_that_came_nearer() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.held_to(at + 50.0);
        let Scrolled::Released { from, target, velocity, .. } = coasting.change(at, 1.0) else {
            panic!("a flick's lift releases a coast");
        };
        assert_eq!((from, target), (Some(at), at + 50.0));
        assert!((velocity - 50.0 / TIME_CONSTANT).abs() < 1e-9, "{velocity}");
    }

    #[test]
    fn rows_that_move_under_a_coast_take_it_with_them_and_the_render_thread_is_told_how_far() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        let Scrolled::Released { target, .. } = coasting.change(at, 2.0) else {
            panic!("a flick's lift releases a coast");
        };
        let before = coasting.follow(150_000_000).expect("a coast runs");
        coasting.shifted(30.0);
        coasting.shifted(10.0);
        assert_eq!(coasting.follow(150_000_000), Some(before + 40.0));
        assert_eq!(coasting.change(before + 40.0, 2.0), Scrolled::Shifted(80.0));
        assert_eq!(coasting.change(before + 40.0, 2.0), Scrolled::Kept, "it is told once");
        // The coast arrived just before the news did, at the old place.
        let rest = coasting.settled(before + 40.0, target).expect("the coast arrived");
        assert_eq!(rest, target / 2.0 + 40.0, "and rests at the new one");
        assert_eq!(coasting.change(rest, 2.0), Scrolled::Kept, "where the render thread has it");
    }

    #[test]
    fn a_shift_the_render_thread_was_not_told_as_the_coast_ends_is_a_jump() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        let Scrolled::Released { target, .. } = coasting.change(at, 1.0) else {
            panic!("a flick's lift releases a coast");
        };
        coasting.shifted(40.0);
        let rest = coasting.settled(at, target).expect("the coast arrived");
        assert_eq!(rest, target + 40.0);
        assert_eq!(coasting.change(rest, 1.0), Scrolled::Jumped(rest));
    }

    #[test]
    fn a_coast_that_ends_before_the_render_thread_hears_of_a_nearer_end_is_put_there() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        let Scrolled::Released { target, .. } = coasting.change(at, 1.0) else {
            panic!("a flick's lift releases a coast");
        };
        let here = coasting.follow(150_000_000).expect("a coast runs");
        coasting.held_to(target - 10.0);
        let rest = coasting.settled(here, target).expect("the coast arrived");
        assert_eq!(rest, target - 10.0);
        assert_eq!(coasting.change(rest, 1.0), Scrolled::Jumped(rest));
    }

    #[test]
    fn a_lift_not_told_yet_and_a_touch_s_stop_go_on_from_where_the_rows_moved() {
        let mut coasting = Coasting::default();
        let at = drag(&mut coasting, 0.0, 20.0, 5);
        lift(&mut coasting, at, 50);
        coasting.shifted(40.0);
        let Scrolled::Released { from, .. } = coasting.change(at + 40.0, 1.0) else {
            panic!("a flick's lift releases a coast");
        };
        assert_eq!(from, Some(at + 40.0));
        let before = coasting.follow(140_000_000).expect("a coast runs");
        coasting.shifted(25.0);
        let here = coasting.stop(140_000_000).expect("a coast runs");
        assert!((here - before - 25.0).abs() < 1e-9);
        assert_eq!(coasting.change(here, 1.0), Scrolled::Stopped);
        // The render thread stopped it 12 px short of here, in the rows'
        // old places.
        let rest = coasting.settled(here, before - 12.0).expect("the stop's place");
        assert!((rest - (here - 12.0)).abs() < 1e-9, "{rest} from {here}");
    }

    #[test]
    fn a_jump_is_told_once_and_then_the_scroll_is_kept() {
        let coasting = Coasting::default();
        assert_eq!(coasting.change(40.0, 2.0), Scrolled::Jumped(80.0));
        assert_eq!(coasting.change(40.0, 2.0), Scrolled::Kept);
        assert_eq!(coasting.change(41.0, 2.0), Scrolled::Jumped(82.0));
    }
}
