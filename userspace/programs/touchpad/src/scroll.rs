// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two fingers scroll, and the scrolling goes on by itself after they
//! lift.
//!
//! [`Scroll`] turns the middle of the scrolling fingers into
//! [`Act::Scroll`]s, keeps to one axis until the fingers clearly leave
//! it, and measures how fast the fingers went when they lifted.
//! [`Coast`] is what the engine runs from that speed for programs that
//! make no momentum of their own; any touch ends it, which the engine
//! handles.

use std::collections::VecDeque;

use crate::{Act, MS, Place, Settings};

/// Logical pixels a millimeter of the fingers scrolls, at the scroll
/// speed setting 0.
const PX_PER_MM: f64 = 10.0;

/// How far the fingers must move along the axis they did not begin
/// along, in millimeters, for it to scroll too: a scroll that begins
/// straight does not wobble sideways.
const JOIN_MM: f64 = 5.0;

/// How long before the fingers lift their speed is measured over.
const FLICK_NS: u64 = 50 * MS;

/// An axis of the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    /// Rightwards.
    Across,
    /// Downwards.
    Down,
}

/// Two fingers scrolling.
#[derive(Debug)]
pub struct Scroll {
    /// Logical pixels a millimeter of the fingers scrolls, with the
    /// sign that turns them around where scrolling is natural.
    px_per_mm: f64,
    /// Where the middle of the fingers was when the scroll began.
    start: Place,
    /// Where it was at the last frame.
    last: Place,
    /// The axis the fingers moved more along first, once they moved.
    lead: Option<Axis>,
    /// Whether the other axis scrolls too.
    joined: bool,
    /// What was scrolled in the last 50 ms before the last frame, with
    /// when.
    sent: VecDeque<(u64, (f64, f64))>,
    /// When the fingers lifted, once they have.
    stopped_ns: Option<u64>,
}

impl Scroll {
    /// A scroll that begins with the middle of the fingers at `middle`.
    #[must_use]
    pub fn new(settings: &Settings, middle: Place) -> Scroll {
        let sign = if settings.natural_scroll { -1.0 } else { 1.0 };
        Scroll {
            px_per_mm: sign * PX_PER_MM * settings.scroll_speed.exp2(),
            start: middle,
            last: middle,
            lead: None,
            joined: false,
            sent: VecDeque::new(),
            stopped_ns: None,
        }
    }

    /// The middle of the fingers is at `middle` at `time_ns`: what that
    /// scrolls is added to `acts`.
    pub fn moved(&mut self, time_ns: u64, middle: Place, acts: &mut Vec<Act>) {
        let from_start = middle.minus(self.start);
        if self.lead.is_none() && (from_start.x != 0.0 || from_start.y != 0.0) {
            let across = from_start.x.abs() > from_start.y.abs();
            self.lead = Some(if across { Axis::Across } else { Axis::Down });
        }
        let Some(lead) = self.lead else { return };
        let other = match lead {
            Axis::Across => from_start.y,
            Axis::Down => from_start.x,
        };
        self.joined |= other.abs() >= JOIN_MM;
        let step = middle.minus(self.last);
        self.last = middle;
        let (mut dx, mut dy) = (step.x * self.px_per_mm, step.y * self.px_per_mm);
        if !self.joined {
            match lead {
                Axis::Across => dy = 0.0,
                Axis::Down => dx = 0.0,
            }
        }
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        self.sent.push_back((time_ns, (dx, dy)));
        while self.sent.front().is_some_and(|&(at_ns, _)| at_ns + FLICK_NS < time_ns) {
            self.sent.pop_front();
        }
        acts.push(Act::Scroll { dx, dy });
    }

    /// The fingers lifted at `time_ns`.
    pub fn stopped(&mut self, time_ns: u64, acts: &mut Vec<Act>) {
        self.stopped_ns = Some(time_ns);
        acts.push(Act::ScrollStop);
    }

    /// How fast the scrolling went as sent over the last 50 ms before
    /// the fingers lifted, in logical pixels a second along each axis.
    #[must_use]
    pub fn velocity(&self) -> (f64, f64) {
        let Some(stopped_ns) = self.stopped_ns else { return (0.0, 0.0) };
        let (mut dx, mut dy) = (0.0, 0.0);
        for &(at_ns, (sent_x, sent_y)) in &self.sent {
            if at_ns + FLICK_NS > stopped_ns {
                (dx, dy) = (dx + sent_x, dy + sent_y);
            }
        }
        (dx / FLICK_SECONDS, dy / FLICK_SECONDS)
    }
}

/// [`FLICK_NS`] in seconds.
const FLICK_SECONDS: f64 = 0.05;

/// The slowest scroll, in logical pixels a second, that goes on by
/// itself.
const COAST_FROM: f64 = 100.0;

/// The speed, in logical pixels a second, under which coasting stops.
const COAST_UNTIL: f64 = 20.0;

/// How long a coast takes to lose all but a share 1/e of its speed, in
/// seconds.
const COAST_TIME: f64 = 0.35;

/// The longest a coast lasts, in nanoseconds.
const COAST_LONGEST_NS: u64 = 2000 * MS;

/// The time between a coast's steps.
const COAST_EVERY_NS: u64 = 10 * MS;

/// Scrolling that goes on by itself and slows to a stop.
#[derive(Debug)]
pub struct Coast {
    /// Logical pixels a second along each axis, now.
    velocity: (f64, f64),
    /// When it began.
    began_ns: u64,
    /// When it last stepped.
    last_ns: u64,
}

impl Coast {
    /// A coast that begins at `now_ns` at `velocity`, in logical pixels
    /// a second along each axis; none if that is too slow to go on.
    #[must_use]
    pub fn new(now_ns: u64, velocity: (f64, f64)) -> Option<Coast> {
        if velocity.0.hypot(velocity.1) < COAST_FROM {
            return None;
        }
        Some(Coast { velocity, began_ns: now_ns, last_ns: now_ns })
    }

    /// When the next step is due.
    #[must_use]
    pub fn due(&self) -> u64 {
        self.last_ns + COAST_EVERY_NS
    }

    /// It is `now_ns`: the step that is due is added to `acts`. Returns
    /// false once the coast has stopped, and the engine drops it.
    pub fn tick(&mut self, now_ns: u64, acts: &mut Vec<Act>) -> bool {
        if now_ns < self.due() {
            return true;
        }
        // Nanoseconds of a coast are far below f64's exact range.
        #[allow(clippy::cast_precision_loss)]
        let seconds = (now_ns - self.last_ns) as f64 / 1e9;
        let slower = (-seconds / COAST_TIME).exp();
        self.velocity = (self.velocity.0 * slower, self.velocity.1 * slower);
        self.last_ns = now_ns;
        let speed = self.velocity.0.hypot(self.velocity.1);
        if speed < COAST_UNTIL || now_ns - self.began_ns >= COAST_LONGEST_NS {
            return false;
        }
        acts.push(Act::Coast { dx: self.velocity.0 * seconds, dy: self.velocity.1 * seconds });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f64, y: f64) -> Place {
        Place { x, y }
    }

    fn scrolled(acts: &[Act]) -> Vec<(f64, f64)> {
        acts.iter()
            .filter_map(|act| match *act {
                Act::Scroll { dx, dy } => Some((dx, dy)),
                _ => None,
            })
            .collect()
    }

    fn scroll_with(settings: Settings) -> Scroll {
        Scroll::new(&settings, at(30.0, 30.0))
    }

    #[test]
    fn fingers_moving_down_scroll_down() {
        let mut scroll = scroll_with(Settings::default());
        let mut acts = Vec::new();
        scroll.moved(10 * MS, at(30.0, 31.0), &mut acts);
        assert_eq!(scrolled(&acts), [(0.0, 10.0)]);
    }

    #[test]
    fn natural_scroll_turns_both_axes_around() {
        let settings = Settings { natural_scroll: true, ..Settings::default() };
        let mut scroll = scroll_with(settings);
        let mut acts = Vec::new();
        scroll.moved(10 * MS, at(30.0, 31.0), &mut acts);
        assert_eq!(scrolled(&acts), [(0.0, -10.0)]);
        let mut across = scroll_with(settings);
        acts.clear();
        across.moved(10 * MS, at(31.0, 30.0), &mut acts);
        assert_eq!(scrolled(&acts), [(-10.0, 0.0)]);
    }

    #[test]
    fn fingers_moving_right_scroll_right() {
        let mut scroll = scroll_with(Settings::default());
        let mut acts = Vec::new();
        scroll.moved(10 * MS, at(31.0, 30.0), &mut acts);
        assert_eq!(scrolled(&acts), [(10.0, 0.0)]);
    }

    #[test]
    fn the_speed_setting_doubles_the_scroll() {
        let settings = Settings { scroll_speed: 1.0, ..Settings::default() };
        let mut scroll = scroll_with(settings);
        let mut acts = Vec::new();
        scroll.moved(10 * MS, at(30.0, 31.0), &mut acts);
        assert_eq!(scrolled(&acts), [(0.0, 20.0)]);
    }

    #[test]
    fn nothing_is_pushed_when_the_fingers_rest() {
        let mut scroll = scroll_with(Settings::default());
        let mut acts = Vec::new();
        scroll.moved(10 * MS, at(30.0, 30.0), &mut acts);
        assert!(acts.is_empty());
    }

    #[test]
    fn the_scroll_keeps_to_the_axis_it_began_along() {
        let mut scroll = scroll_with(Settings::default());
        let mut acts = Vec::new();
        scroll.moved(10 * MS, at(30.5, 32.0), &mut acts);
        scroll.moved(20 * MS, at(32.0, 34.0), &mut acts);
        assert_eq!(scrolled(&acts), [(0.0, 20.0), (0.0, 20.0)]);
    }

    #[test]
    fn the_other_axis_joins_after_five_millimeters() {
        let mut scroll = scroll_with(Settings::default());
        let mut acts = Vec::new();
        scroll.moved(10 * MS, at(30.0, 40.0), &mut acts);
        scroll.moved(20 * MS, at(34.9, 41.0), &mut acts);
        scroll.moved(30 * MS, at(35.0, 42.0), &mut acts);
        scroll.moved(40 * MS, at(36.0, 43.0), &mut acts);
        let expected = [(0.0, 100.0), (0.0, 10.0), (1.0, 10.0), (10.0, 10.0)];
        let sent = scrolled(&acts);
        assert_eq!(sent.len(), expected.len());
        for (sent, expected) in sent.iter().zip(expected) {
            assert!((sent.0 - expected.0).abs() < 1e-9 && (sent.1 - expected.1).abs() < 1e-9);
        }
    }

    #[test]
    fn a_flick_has_the_speed_it_lifted_at() {
        let mut scroll = scroll_with(Settings::default());
        let mut acts = Vec::new();
        for frame in 1..=10_u32 {
            let y = 30.0 + f64::from(frame);
            scroll.moved(u64::from(frame) * 10 * MS, at(30.0, y), &mut acts);
        }
        scroll.stopped(100 * MS, &mut acts);
        assert_eq!(acts.last(), Some(&Act::ScrollStop));
        let (dx, dy) = scroll.velocity();
        assert!(dx.abs() < 1e-9);
        // 10 px every 10 ms.
        assert!((dy - 1000.0).abs() < 1e-6, "{dy}");
    }

    #[test]
    fn fingers_that_rested_before_lifting_have_no_velocity() {
        let mut scroll = scroll_with(Settings::default());
        let mut acts = Vec::new();
        for frame in 1..=5_u32 {
            let y = 30.0 + f64::from(frame);
            scroll.moved(u64::from(frame) * 10 * MS, at(30.0, y), &mut acts);
        }
        scroll.moved(100 * MS, at(30.0, 35.0), &mut acts);
        scroll.stopped(150 * MS, &mut acts);
        assert_eq!(scroll.velocity(), (0.0, 0.0));
    }

    #[test]
    fn a_slow_scroll_does_not_coast() {
        assert!(Coast::new(0, (0.0, 99.0)).is_none());
        assert!(Coast::new(0, (60.0, 60.0)).is_none());
        assert!(Coast::new(0, (0.0, 101.0)).is_some());
    }

    #[test]
    fn a_coast_decays_by_the_time_that_passed() {
        let mut coast = Coast::new(0, (0.0, 1000.0)).unwrap();
        assert_eq!(coast.due(), 10 * MS);
        let mut acts = Vec::new();
        assert!(coast.tick(10 * MS, &mut acts));
        let slower = (-0.01_f64 / 0.35).exp();
        let Some(Act::Coast { dx, dy }) = acts.pop() else { panic!("no coast step") };
        assert_eq!(dx, 0.0);
        assert!((dy - 1000.0 * slower * 0.01).abs() < 1e-9);
        assert_eq!(coast.due(), 20 * MS);
    }

    #[test]
    fn a_tick_before_it_is_due_does_nothing() {
        let mut coast = Coast::new(0, (1000.0, 0.0)).unwrap();
        let mut acts = Vec::new();
        assert!(coast.tick(5 * MS, &mut acts));
        assert!(acts.is_empty());
        assert_eq!(coast.due(), 10 * MS);
    }

    #[test]
    fn a_coast_ends_under_twenty_pixels_a_second() {
        let mut coast = Coast::new(0, (0.0, 120.0)).unwrap();
        let mut acts = Vec::new();
        let mut now_ns = 0;
        while coast.tick(now_ns, &mut acts) {
            now_ns += 10 * MS;
        }
        let Some(Act::Coast { dy, .. }) = acts.last().copied() else { panic!("no coast step") };
        assert!(dy / 0.01 >= 20.0);
        assert!(now_ns < 2000 * MS);
    }

    #[test]
    fn a_coast_never_runs_past_two_seconds() {
        // Fast enough that it is still above 20 px/s after 2 s.
        let mut coast = Coast::new(0, (1.0e6, 0.0)).unwrap();
        let mut acts = Vec::new();
        let mut now_ns = 0;
        while coast.tick(now_ns, &mut acts) {
            now_ns += 10 * MS;
        }
        assert_eq!(now_ns, 2000 * MS);
    }
}
