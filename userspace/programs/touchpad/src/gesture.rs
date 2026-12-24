// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the fingers of a gesture are doing: two fingers scroll or
//! pinch, and three or more swipe.
//!
//! The engine asks [`two`] each frame while two fingers have not yet
//! decided, then hands them to [`crate::scroll::Scroll`] or to a
//! [`Pinch`]. A [`Swipe`] follows the middle of three or more fingers,
//! says when it is armed to act, and acts as the fingers lift or at
//! once when they are fast. Beside that it says with each frame how far
//! the fingers have gone, for what follows them on the screen.

use std::collections::VecDeque;

use crate::{Act, MS, Phase, Place, Toward};

/// How far each of two fingers must move, in millimeters, to count as
/// moving at all.
const MOVED_MM: f64 = 1.5;

/// How far apart, in degrees, the directions of two fingers may be and
/// still be one scroll, and how far from an axis a swipe may go.
const DIRECTION_DEGREES: f64 = 30.0;

/// How much the distance between two fingers must change, in
/// millimeters, for a pinch.
const PINCH_MM: f64 = 8.0;

/// How far the middle of two pinching fingers may move, in
/// millimeters, before the fingers are scrolling a little while they
/// spread.
const PINCH_MIDDLE_MM: f64 = 5.0;

/// How much larger one notch of zoom is than the one before.
const ZOOM_NOTCH: f64 = 1.1;

/// The smallest distance between pinching fingers that counts, in
/// millimeters, so that fingers that landed together do not make an
/// endless zoom.
const SMALLEST_PINCH_MM: f64 = 1.0;

/// How far the middle of three fingers or more must move, in
/// millimeters, to begin a swipe.
const SWIPE_BEGIN_MM: f64 = 8.0;

/// How far along its direction a swipe is armed, in millimeters, and
/// how far it goes for each step after that.
const SWIPE_ARM_MM: f64 = 25.0;

/// How far along a swipe must come back to disarm: 5 mm under
/// [`SWIPE_ARM_MM`], so that fingers wavering at the line do not arm
/// and disarm it each frame.
const SWIPE_DISARM_MM: f64 = 20.0;

/// The share of the way that arms a swipe at which it begins to say how
/// far it has gone: what follows the fingers starts from here.
pub const SWIPE_BEGINS_AT: f64 = SWIPE_BEGIN_MM / SWIPE_ARM_MM;

/// How fast a swipe goes as its fingers lift, in ways that arm it a
/// second, for a flick that finishes what it began however far it went:
/// 100 mm/s. That is less than [`SWIPE_FAST_MM_PER_S`], as fingers slow
/// down while they lift.
pub const FLICK: f64 = 4.0;

/// How fast, in millimeters a second, a swipe is when it acts the
/// moment it is armed.
const SWIPE_FAST_MM_PER_S: f64 = 150.0;

/// How many frames a swipe's speed is measured over.
const SPEED_FRAMES: usize = 3;

/// The shortest time a speed is measured over, so that frames the
/// kernel delivers together are not infinitely fast.
const SHORTEST_TIME_NS: u64 = MS;

/// What two fingers are doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Two {
    /// They go together: they scroll.
    Scroll,
    /// They go apart or together: they pinch.
    Pinch,
}

/// Whether two fingers that began at `start` and are at `at` scroll or
/// pinch, or have not yet shown which. A touchpad that is `semi_mt`
/// reports a box's corners in place of the fingers, which does not say
/// which finger is which: its fingers scroll once the box's middle
/// moves, and never pinch.
#[must_use]
pub fn two(start: [Place; 2], at: [Place; 2], semi_mt: bool) -> Option<Two> {
    let middle = Place::middle(at).minus(Place::middle(start)).length();
    if semi_mt {
        // The box's corners grow and shrink as the fingers turn: only
        // its middle says where they go.
        return (middle > MOVED_MM).then_some(Two::Scroll);
    }
    let moves = [at[0].minus(start[0]), at[1].minus(start[1])];
    if moves.iter().all(|moved| moved.length() > MOVED_MM) && same_way(moves[0], moves[1]) {
        return Some(Two::Scroll);
    }
    let apart = at[0].minus(at[1]).length() - start[0].minus(start[1]).length();
    if apart.abs() >= PINCH_MM && middle < PINCH_MIDDLE_MM {
        return Some(Two::Pinch);
    }
    None
}

/// Whether two movements, neither of them nil, go within
/// [`DIRECTION_DEGREES`] of one another.
fn same_way(first: Place, second: Place) -> bool {
    let cosine = (first.x * second.x + first.y * second.y) / (first.length() * second.length());
    cosine >= DIRECTION_DEGREES.to_radians().cos()
}

/// Two fingers pinching.
#[derive(Debug)]
pub struct Pinch {
    /// The distance between the fingers when the pinch began, in
    /// millimeters.
    began: f64,
    /// The zoom steps sent so far.
    sent: i32,
}

impl Pinch {
    /// A pinch that begins with the fingers at `at`.
    #[must_use]
    pub fn new(at: [Place; 2]) -> Pinch {
        Pinch { began: distance(at), sent: 0 }
    }

    /// The fingers are at `at`: the zoom they have gone on to is added
    /// to `acts`.
    // A ratio of two distances on a touchpad is far inside i32's range.
    pub fn moved(&mut self, at: [Place; 2], acts: &mut Vec<Act>) {
        let steps = ((distance(at) / self.began).ln() / ZOOM_NOTCH.ln()).trunc() as i32;
        if steps != self.sent {
            acts.push(Act::Zoom { steps: steps - self.sent });
            self.sent = steps;
        }
    }
}

/// How far apart two fingers are, in millimeters, at least
/// [`SMALLEST_PINCH_MM`].
fn distance(at: [Place; 2]) -> f64 {
    at[0].minus(at[1]).length().max(SMALLEST_PINCH_MM)
}

/// Where a swipe is, between the fingers landing and acting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Not far enough along to act.
    Short,
    /// Far enough to act when the fingers lift; `steps` whole
    /// [`SWIPE_ARM_MM`] further than the first.
    Armed { steps: i32 },
    /// It acted at once: nothing more comes of it.
    Acted,
}

/// Three fingers or more swiping.
#[derive(Debug)]
pub struct Swipe {
    /// How many fingers, as the engine counted when they landed.
    fingers: usize,
    /// Where the middle of the fingers was when they landed.
    start: Place,
    /// Which way it goes, once it is recognized.
    toward: Option<Toward>,
    /// The last frames' times and places of the middle, oldest first.
    recent: VecDeque<(u64, Place)>,
    /// Where it is.
    stage: Stage,
}

impl Swipe {
    /// A swipe of `fingers` fingers that land at `time_ns` with the
    /// middle of them at `middle`.
    #[must_use]
    pub fn new(time_ns: u64, fingers: usize, middle: Place) -> Swipe {
        Swipe {
            fingers,
            start: middle,
            toward: None,
            recent: VecDeque::from([(time_ns, middle)]),
            stage: Stage::Short,
        }
    }

    /// Whether the fingers have gone far enough in a direction near an
    /// axis to be a swipe.
    #[must_use]
    pub fn recognized(&self) -> bool {
        self.toward.is_some()
    }

    /// The middle of the fingers is at `middle` at `time_ns`: what that
    /// makes of the swipe is added to `acts`.
    pub fn moved(&mut self, time_ns: u64, middle: Place, acts: &mut Vec<Act>) {
        let speed = self.speed(time_ns, middle);
        self.recent.push_back((time_ns, middle));
        if self.recent.len() > SPEED_FRAMES {
            self.recent.pop_front();
        }
        let moved = middle.minus(self.start);
        if self.toward.is_none() {
            self.toward = toward(moved);
        }
        let Some(toward) = self.toward else { return };
        let gone = along(toward, moved);
        let share = gone / SWIPE_ARM_MM;
        acts.push(Act::SwipeMoved { fingers: self.fingers, toward, share });
        match self.stage {
            Stage::Acted => {}
            Stage::Short if gone >= SWIPE_ARM_MM => {
                // A flick acts at once: waiting for the lift would make
                // it feel slow.
                if along(toward, speed) > SWIPE_FAST_MM_PER_S {
                    self.stage = Stage::Acted;
                    self.push(Phase::Done, acts);
                } else {
                    self.stage = Stage::Armed { steps: 0 };
                    self.push(Phase::Armed, acts);
                }
            }
            Stage::Short => {}
            Stage::Armed { .. } if gone < SWIPE_DISARM_MM => {
                self.stage = Stage::Short;
                self.push(Phase::Canceled, acts);
            }
            Stage::Armed { steps } => self.step(steps, gone, acts),
        }
    }

    /// The fingers lifted at `time_ns`: an armed swipe acts, and one that
    /// was recognized says how far and how fast it went.
    pub fn lifted(&mut self, time_ns: u64, acts: &mut Vec<Act>) {
        if matches!(self.stage, Stage::Armed { .. }) {
            self.push(Phase::Done, acts);
        }
        let Some(&(_, middle)) = self.recent.back() else { return };
        let speed = self.speed(time_ns, middle);
        self.end(Some(speed), acts);
    }

    /// More fingers landed, or a button went down: an armed swipe is
    /// canceled, and one that was recognized is over.
    pub fn cancel(&mut self, acts: &mut Vec<Act>) {
        if matches!(self.stage, Stage::Armed { .. }) {
            self.push(Phase::Canceled, acts);
        }
        self.end(None, acts);
    }

    /// Says that a swipe that was recognized is over: its fingers lifted
    /// while they went at `speed`, or it was canceled.
    fn end(&self, speed: Option<Place>, acts: &mut Vec<Act>) {
        let (Some(toward), Some(&(_, middle))) = (self.toward, self.recent.back()) else { return };
        acts.push(Act::SwipeEnded {
            fingers: self.fingers,
            toward,
            share: along(toward, middle.minus(self.start)) / SWIPE_ARM_MM,
            speed: speed.map(|speed| along(toward, speed) / SWIPE_ARM_MM),
        });
    }

    /// The armed swipe, which has gone `steps` whole [`SWIPE_ARM_MM`]
    /// past its first, is `along` millimeters along.
    // A touchpad is a few hundred millimeters across.
    fn step(&mut self, steps: i32, along: f64, acts: &mut Vec<Act>) {
        let now = ((along / SWIPE_ARM_MM).floor() as i32 - 1).max(0);
        for _ in steps..now {
            self.push(Phase::Step { back: false }, acts);
        }
        for _ in now..steps {
            self.push(Phase::Step { back: true }, acts);
        }
        self.stage = Stage::Armed { steps: now };
    }

    /// How fast the middle goes from the oldest frame kept to `middle`,
    /// in millimeters a second along each axis.
    fn speed(&self, time_ns: u64, middle: Place) -> Place {
        let Some(&(since_ns, from)) = self.recent.front() else { return Place::default() };
        let elapsed_ns = time_ns.saturating_sub(since_ns).max(SHORTEST_TIME_NS);
        // Nanoseconds of a frame's span are far below f64's exact range.
        let seconds = elapsed_ns as f64 / 1e9;
        let moved = middle.minus(from);
        Place { x: moved.x / seconds, y: moved.y / seconds }
    }

    /// Adds the swipe at `phase` to `acts`.
    fn push(&self, phase: Phase, acts: &mut Vec<Act>) {
        let Some(toward) = self.toward else { return };
        acts.push(Act::Swipe { fingers: self.fingers, toward, phase });
    }
}

/// Which way `moved` goes, if it is far enough and within
/// [`DIRECTION_DEGREES`] of an axis.
fn toward(moved: Place) -> Option<Toward> {
    if moved.length() <= SWIPE_BEGIN_MM {
        return None;
    }
    let (major, minor) =
        if moved.x.abs() >= moved.y.abs() { (moved.x, moved.y) } else { (moved.y, moved.x) };
    if minor.abs() > major.abs() * DIRECTION_DEGREES.to_radians().tan() {
        return None;
    }
    Some(match (moved.x.abs() >= moved.y.abs(), major > 0.0) {
        (true, true) => Toward::Right,
        (true, false) => Toward::Left,
        (false, true) => Toward::Down,
        (false, false) => Toward::Up,
    })
}

/// The part of `moved`, a distance or a speed, that goes `toward` a
/// side.
fn along(toward: Toward, moved: Place) -> f64 {
    match toward {
        Toward::Left => -moved.x,
        Toward::Right => moved.x,
        Toward::Up => -moved.y,
        Toward::Down => moved.y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64) -> Place {
        Place { x, y }
    }

    /// Two fingers at (20, 20) and (40, 20) that move by `first` and
    /// `second`.
    fn moved_by(first: (f64, f64), second: (f64, f64), semi_mt: bool) -> Option<Two> {
        let start = [at(20.0, 20.0), at(40.0, 20.0)];
        let now = [at(20.0 + first.0, 20.0 + first.1), at(40.0 + second.0, 20.0 + second.1)];
        two(start, now, semi_mt)
    }

    fn at_angle(degrees: f64) -> (f64, f64) {
        let radians = degrees.to_radians();
        (3.0 * radians.cos(), 3.0 * radians.sin())
    }

    #[test]
    fn fingers_that_go_together_scroll() {
        assert_eq!(moved_by((0.0, 3.0), (0.0, 3.0), false), Some(Two::Scroll));
    }

    #[test]
    fn fingers_that_go_apart_pinch() {
        assert_eq!(moved_by((-5.0, 0.0), (5.0, 0.0), false), Some(Two::Pinch));
    }

    #[test]
    fn one_finger_still_and_one_moving_away_pinch() {
        assert_eq!(moved_by((0.0, 0.0), (8.0, 0.0), false), Some(Two::Pinch));
    }

    #[test]
    fn fingers_that_have_not_moved_far_have_not_decided() {
        assert_eq!(moved_by((0.0, 1.0), (0.0, 1.0), false), None);
        assert_eq!(moved_by((-2.0, 0.0), (2.0, 0.0), false), None);
    }

    #[test]
    fn fingers_within_thirty_degrees_scroll() {
        assert_eq!(moved_by(at_angle(0.0), at_angle(29.0), false), Some(Two::Scroll));
        assert_eq!(moved_by(at_angle(0.0), at_angle(31.0), false), None);
    }

    #[test]
    fn a_semi_mt_touchpad_never_pinches() {
        assert_eq!(moved_by((-5.0, 0.0), (5.0, 0.0), true), None);
        assert_eq!(moved_by((0.0, 3.0), (0.0, 3.0), true), Some(Two::Scroll));
    }

    #[test]
    fn a_spreading_that_moves_the_middle_far_is_no_pinch() {
        assert_eq!(moved_by((0.0, 0.0), (12.0, 0.0), false), None);
    }

    fn zoomed(acts: &[Act]) -> Vec<i32> {
        acts.iter()
            .filter_map(|act| match *act {
                Act::Zoom { steps } => Some(steps),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_pinch_out_zooms_in_by_tenths_of_the_size() {
        let mut pinch = Pinch::new([at(20.0, 20.0), at(40.0, 20.0)]);
        let mut acts = Vec::new();
        pinch.moved([at(19.2, 20.0), at(40.8, 20.0)], &mut acts);
        assert!(acts.is_empty());
        pinch.moved([at(18.0, 20.0), at(42.0, 20.0)], &mut acts);
        assert_eq!(zoomed(&acts), [1]);
        // 27 mm is 1.35 times 20 mm: three notches in all.
        pinch.moved([at(16.0, 20.0), at(43.0, 20.0)], &mut acts);
        assert_eq!(zoomed(&acts), [1, 2]);
    }

    #[test]
    fn a_pinch_in_zooms_out() {
        let mut pinch = Pinch::new([at(20.0, 20.0), at(40.0, 20.0)]);
        let mut acts = Vec::new();
        pinch.moved([at(22.0, 20.0), at(38.0, 20.0)], &mut acts);
        assert_eq!(zoomed(&acts), [-2]);
        pinch.moved([at(20.0, 20.0), at(40.0, 20.0)], &mut acts);
        assert_eq!(zoomed(&acts), [-2, 2]);
    }

    fn swipes(acts: &[Act]) -> Vec<(Toward, Phase)> {
        acts.iter()
            .filter_map(|act| match *act {
                Act::Swipe { toward, phase, .. } => Some((toward, phase)),
                _ => None,
            })
            .collect()
    }

    /// A slow swipe of three fingers from (30, 30), a second a frame.
    fn slow(swipe: &mut Swipe, frame: u64, x: f64, y: f64, acts: &mut Vec<Act>) {
        swipe.moved(frame * 1000 * MS, at(30.0 + x, 30.0 + y), acts);
    }

    #[test]
    fn a_swipe_is_not_recognized_at_seven_millimeters() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        let mut acts = Vec::new();
        slow(&mut swipe, 1, 7.0, 0.0, &mut acts);
        assert!(!swipe.recognized());
        assert!(acts.is_empty());
        slow(&mut swipe, 2, 9.0, 0.0, &mut acts);
        assert!(swipe.recognized());
    }

    #[test]
    fn a_swipe_at_forty_five_degrees_is_not_recognized() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        let mut acts = Vec::new();
        slow(&mut swipe, 1, 20.0, 20.0, &mut acts);
        assert!(!swipe.recognized());
        assert!(acts.is_empty());
    }

    #[test]
    fn a_swipe_arms_at_twenty_five_millimeters_and_acts_at_the_lift() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        let mut acts = Vec::new();
        slow(&mut swipe, 1, 24.0, 0.0, &mut acts);
        assert!(swipe.recognized());
        assert_eq!(swipes(&acts), []);
        slow(&mut swipe, 2, 25.0, 0.0, &mut acts);
        assert_eq!(swipes(&acts), [(Toward::Right, Phase::Armed)]);
        swipe.lifted(3000 * MS, &mut acts);
        assert_eq!(swipes(&acts)[1], (Toward::Right, Phase::Done));
        let done = Act::Swipe { fingers: 3, toward: Toward::Right, phase: Phase::Done };
        assert!(acts.contains(&done), "{acts:?}");
    }

    #[test]
    fn an_armed_swipe_steps_forward_and_back() {
        let mut swipe = Swipe::new(0, 4, at(30.0, 30.0));
        let mut acts = Vec::new();
        slow(&mut swipe, 1, 25.0, 0.0, &mut acts);
        slow(&mut swipe, 2, 49.0, 0.0, &mut acts);
        slow(&mut swipe, 3, 50.0, 0.0, &mut acts);
        slow(&mut swipe, 4, 75.0, 0.0, &mut acts);
        slow(&mut swipe, 5, 50.0, 0.0, &mut acts);
        slow(&mut swipe, 6, 25.0, 0.0, &mut acts);
        slow(&mut swipe, 7, 21.0, 0.0, &mut acts);
        let forward = (Toward::Right, Phase::Step { back: false });
        let back = (Toward::Right, Phase::Step { back: true });
        let armed = (Toward::Right, Phase::Armed);
        assert_eq!(swipes(&acts), [armed, forward, forward, back, back]);
    }

    #[test]
    fn a_swipe_that_comes_back_is_canceled_and_arms_again() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        let mut acts = Vec::new();
        slow(&mut swipe, 1, 25.0, 0.0, &mut acts);
        slow(&mut swipe, 2, 20.0, 0.0, &mut acts);
        assert_eq!(swipes(&acts).len(), 1);
        slow(&mut swipe, 3, 19.0, 0.0, &mut acts);
        slow(&mut swipe, 4, 26.0, 0.0, &mut acts);
        let phases: Vec<Phase> = swipes(&acts).into_iter().map(|(_, phase)| phase).collect();
        assert_eq!(phases, [Phase::Armed, Phase::Canceled, Phase::Armed]);
        swipe.lifted(5000 * MS, &mut acts);
        assert_eq!(swipes(&acts).len(), 4);
    }

    #[test]
    fn a_canceled_swipe_does_not_act_at_the_lift() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        let mut acts = Vec::new();
        slow(&mut swipe, 1, 25.0, 0.0, &mut acts);
        slow(&mut swipe, 2, 10.0, 0.0, &mut acts);
        swipe.lifted(3000 * MS, &mut acts);
        assert_eq!(swipes(&acts).len(), 2);
    }

    #[test]
    fn more_fingers_landing_cancel_an_armed_swipe() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        let mut acts = Vec::new();
        slow(&mut swipe, 1, 30.0, 0.0, &mut acts);
        swipe.cancel(&mut acts);
        assert_eq!(swipes(&acts)[1], (Toward::Right, Phase::Canceled));
    }

    #[test]
    fn a_fast_swipe_acts_at_once_and_then_nothing() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        let mut acts = Vec::new();
        swipe.moved(10 * MS, at(40.0, 30.0), &mut acts);
        swipe.moved(20 * MS, at(60.0, 30.0), &mut acts);
        assert_eq!(swipes(&acts), [(Toward::Right, Phase::Done)]);
        swipe.moved(30 * MS, at(100.0, 30.0), &mut acts);
        swipe.lifted(40 * MS, &mut acts);
        swipe.cancel(&mut acts);
        assert_eq!(swipes(&acts).len(), 1);
    }

    /// How far the swipe was with each frame that said so.
    fn shares(acts: &[Act]) -> Vec<f64> {
        let share = |act: &Act| match *act {
            Act::SwipeMoved { share, .. } => Some(share),
            _ => None,
        };
        acts.iter().filter_map(share).collect()
    }

    /// How far the swipe was as it ended, and how fast.
    fn ends(acts: &[Act]) -> Vec<(f64, Option<f64>)> {
        let end = |act: &Act| match *act {
            Act::SwipeEnded { share, speed, .. } => Some((share, speed)),
            _ => None,
        };
        acts.iter().filter_map(end).collect()
    }

    #[test]
    fn a_swipe_says_with_each_frame_how_much_of_the_way_that_arms_it_it_has_gone() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 80.0));
        let mut acts = Vec::new();
        // It is no swipe yet, then on its way, armed, past that, on its way
        // back, and behind where the fingers landed.
        for (frame, up) in [(1, 5.0), (2, 10.0), (3, 25.0), (4, 60.0), (5, 15.0), (6, -5.0)] {
            swipe.moved(frame * 1000 * MS, at(31.0, 80.0 - up), &mut acts);
        }
        assert_eq!(shares(&acts), [0.4, 1.0, 2.4, 0.6, -0.2]);
        // Where the fingers are comes before what that makes of the swipe.
        let armed = acts.iter().position(|act| matches!(act, Act::Swipe { .. })).unwrap();
        let before = Act::SwipeMoved { fingers: 3, toward: Toward::Up, share: 1.0 };
        assert_eq!(acts[armed - 1], before);
    }

    #[test]
    fn a_swipe_says_how_far_it_went_also_after_it_acted_at_once() {
        let mut swipe = Swipe::new(0, 4, at(30.0, 30.0));
        let mut acts = Vec::new();
        for (time, x) in [(10, 40.0), (20, 60.0), (30, 80.0)] {
            swipe.moved(time * MS, at(x, 30.0), &mut acts);
        }
        assert_eq!(shares(&acts), [0.4, 1.2, 2.0]);
        swipe.lifted(40 * MS, &mut acts);
        assert_eq!(ends(&acts).iter().map(|end| end.0).collect::<Vec<_>>(), [2.0]);
    }

    #[test]
    fn fingers_that_lift_as_they_go_are_a_flick_and_ones_that_rested_are_none() {
        // 12 mm at 1 mm a ms, far short of being armed, and lifted a frame
        // later, or a fifth of a second.
        for (lifted_ms, flick) in [(20, true), (212, false)] {
            let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
            let mut acts = Vec::new();
            for ms in [4, 8, 12] {
                swipe.moved(ms * MS, at(30.0, 30.0 + ms as f64), &mut acts);
            }
            swipe.lifted(lifted_ms * MS, &mut acts);
            let [(share, Some(speed))] = ends(&acts)[..] else { panic!("{acts:?}") };
            assert!((share - 0.48).abs() < 1e-9);
            assert_eq!(speed > FLICK, flick, "{speed}");
        }
    }

    #[test]
    fn fingers_that_turned_back_are_a_flick_the_other_way() {
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        let mut acts = Vec::new();
        for (ms, x) in [(100, 20.0), (108, 14.0), (116, 8.0)] {
            swipe.moved(ms * MS, at(30.0 + x, 30.0), &mut acts);
        }
        swipe.lifted(124 * MS, &mut acts);
        let [(_, Some(speed))] = ends(&acts)[..] else { panic!("{acts:?}") };
        assert!(speed < -FLICK, "{speed}");
    }

    #[test]
    fn a_swipe_ends_once_whatever_ends_it_and_one_that_was_none_does_not() {
        let mut acts = Vec::new();
        let mut swipe = Swipe::new(0, 3, at(30.0, 30.0));
        slow(&mut swipe, 1, 5.0, 0.0, &mut acts);
        swipe.lifted(2000 * MS, &mut acts);
        swipe.cancel(&mut acts);
        assert_eq!(acts, []);
        // More fingers landed on one that was not armed yet.
        slow(&mut swipe, 3, 15.0, 0.0, &mut acts);
        swipe.cancel(&mut acts);
        assert_eq!(ends(&acts), [(0.6, None)]);
    }

    #[test]
    fn a_swipe_goes_each_of_four_ways() {
        for (x, y, toward) in [
            (-30.0, 0.0, Toward::Left),
            (30.0, 0.0, Toward::Right),
            (0.0, -30.0, Toward::Up),
            (0.0, 30.0, Toward::Down),
        ] {
            let mut swipe = Swipe::new(0, 3, at(50.0, 50.0));
            let mut acts = Vec::new();
            swipe.moved(500 * MS, at(50.0 + x, 50.0 + y), &mut acts);
            assert_eq!(swipes(&acts), [(toward, Phase::Armed)]);
        }
    }
}
