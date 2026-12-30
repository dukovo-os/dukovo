// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Motion: the curves, springs and coasts that move a layer's opacity, offset, scale, rotation,
//! clip and scroll offset (sections 19 and 35.4 of the DukUI design).
//!
//! The UI thread describes a motion once, as a [`Moving`], when a property's target changes. The
//! render thread samples it at the predicted presentation time of each frame and commits until
//! the sample says it has settled. A sample is a pure function of the motion and the time, never
//! of the frames before it, so a motion looks the same at 60, 120 or 240 Hz and a dropped frame
//! leaves no trace.
//!
//! Sampled values place pixels that golden images compare on every machine. Every exponential,
//! sine, cosine and square root therefore goes through `libm`, whose results do not depend on the
//! host's math library, and no fused multiply-add is used.
//!
//! When a motion misbehaves, start with [`ease`] against its reference in the tests, then with
//! [`Spring::at`] at the time in question: both are closed forms that a test can evaluate alone.

use core::time::Duration;

/// The token duration for small, quick changes (`--duration-short`, 100 ms).
pub const SHORT: Duration = Duration::from_millis(100);

/// The token duration for most changes (`--duration-medium`, 160 ms).
pub const MEDIUM: Duration = Duration::from_millis(160);

/// The token duration for large changes such as a page moving in (`--duration-long`, 240 ms).
pub const LONG: Duration = Duration::from_millis(240);

/// How long before its end a timed motion has arrived, in nanoseconds. What it shows by then
/// looks like the target. [`SHORT`] is six refreshes at 60 Hz, twelve at 120 Hz and 24 at 240 Hz,
/// to the nanosecond, and a frame's time is known less well than that. Without this it would be
/// chance whether a fade on such a screen draws one frame more, which looks like the last.
const NEAR_END: u64 = 1_000_000;

/// The shortest spring response, in seconds. A shorter one asks for a stiffness that a frame
/// cannot show.
const MIN_RESPONSE: f64 = 0.02;

/// The least damping a spring takes. An undamped spring never settles, and the render thread
/// would draw it forever.
const MIN_DAMPING: f64 = 0.05;

/// A spring counts as arrived only when its speed, in units a second, is at most this many times
/// the settle distance: the spring would cover that distance in a tenth of a second at most.
const SETTLE_SPEED_FACTOR: f64 = 10.0;

/// The bound on Newton iterations in [`curve_parameter`].
const NEWTON_STEPS: usize = 8;

/// The bound on bisection halvings in [`curve_parameter`]; 60 halvings reach the spacing of
/// `f64` values near 1.
const BISECTION_STEPS: usize = 60;

/// How close, on the x axis, the curve parameter must land for Newton's method to stop.
const CURVE_TOLERANCE: f64 = 1e-14;

/// The shortest time constant a coast takes, in seconds.
const MIN_TIME_CONSTANT: f64 = 0.01;

/// A time in nanoseconds as a float. A motion lasts seconds, far below the 2^53 ns (about 104
/// days) at which `f64` stops holding every nanosecond, so the conversion is exact in practice.
fn nanos(time: u64) -> f64 {
    time as f64
}

/// The x coordinate of the token curve's first control point; the curve is
/// cubic-bezier(.2, 0, 0, 1) with end points (0, 0) and (1, 1).
const CURVE_X1: f64 = 0.2;

/// The x coordinate of the token curve at parameter `s`.
///
/// With control points (0, 0), (.2, 0), (0, 1), (1, 1) the Bernstein form reduces to
/// `3 (1 - s)^2 s x1 + s^3`.
fn curve_x(s: f64) -> f64 {
    let u = 1.0 - s;
    3.0 * CURVE_X1 * u * u * s + s * s * s
}

/// The derivative of [`curve_x`]. It is positive on 0..=1, so x is monotonic and each progress
/// has exactly one parameter.
fn curve_x_slope(s: f64) -> f64 {
    let u = 1.0 - s;
    3.0 * CURVE_X1 * u * (1.0 - 3.0 * s) + 3.0 * s * s
}

/// The y coordinate of the token curve at parameter `s`: `3 (1 - s) s^2 + s^3`.
fn curve_y(s: f64) -> f64 {
    3.0 * s * s - 2.0 * s * s * s
}

/// The derivative of [`curve_y`].
fn curve_y_slope(s: f64) -> f64 {
    6.0 * s * (1.0 - s)
}

/// The curve parameter whose x coordinate is `progress`, for a progress strictly inside 0..1.
///
/// Newton's method converges in a few steps on this curve, but the fixed bound keeps the cost
/// the same on every frame, and bisection finishes the job in the rare case that Newton's step
/// leaves 0..=1 or stalls.
fn curve_parameter(progress: f64) -> f64 {
    let mut s = progress;
    for _ in 0..NEWTON_STEPS {
        let error = curve_x(s) - progress;
        if error.abs() <= CURVE_TOLERANCE {
            return s;
        }
        let slope = curve_x_slope(s);
        let next = s - error / slope;
        if slope <= 0.0 || !(0.0..=1.0).contains(&next) {
            break;
        }
        s = next;
    }
    if (curve_x(s) - progress).abs() <= CURVE_TOLERANCE {
        return s;
    }
    let mut low = 0.0;
    let mut high = 1.0;
    for _ in 0..BISECTION_STEPS {
        let middle = 0.5 * (low + high);
        if curve_x(middle) < progress {
            low = middle;
        } else {
            high = middle;
        }
    }
    0.5 * (low + high)
}

/// Gives the token curve, cubic-bezier(.2, 0, 0, 1): fast at first, then a long, soft arrival.
///
/// `progress` is the fraction of the duration that has passed and is clamped to 0..=1. The
/// result is 0 at 0 and 1 at 1, and never decreases between. The curve is a function of x, so
/// the parameter that gives `progress` on the x axis is solved for first and y read there.
#[must_use]
pub fn ease(progress: f64) -> f64 {
    if progress <= 0.0 {
        return 0.0;
    }
    if progress >= 1.0 {
        return 1.0;
    }
    curve_y(curve_parameter(progress))
}

/// The slope of [`ease`] at `progress` (dy/dx), which scales a timed motion's velocity.
///
/// It is 0 at both ends of this curve: the motion starts and arrives with no speed of its own.
#[must_use]
pub fn ease_slope(progress: f64) -> f64 {
    if progress <= 0.0 || progress >= 1.0 {
        return 0.0;
    }
    let s = curve_parameter(progress);
    curve_y_slope(s) / curve_x_slope(s)
}

/// A spring of mass 1, described the way people feel it: how long it takes and how much it
/// bounces.
///
/// The natural frequency is `2 pi / response` and the damping ratio is `damping`. The position
/// is a closed form of the time, so a sample at any time does not depend on the frames before
/// it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    response: f64,
    damping: f64,
}

impl Spring {
    /// A spring that takes about `response` seconds to arrive and bounces as `damping` says.
    ///
    /// `response` is at least 0.02. `damping` is clamped to 0.05..=1.0: 1.0 arrives as fast as
    /// it can without overshooting, and an undamped spring never settles, so the render thread
    /// would draw it forever.
    #[must_use]
    pub fn new(response: f64, damping: f64) -> Spring {
        Spring { response: response.max(MIN_RESPONSE), damping: damping.clamp(MIN_DAMPING, 1.0) }
    }

    /// The response in seconds, after clamping.
    #[must_use]
    pub fn response(&self) -> f64 {
        self.response
    }

    /// The damping ratio, after clamping.
    #[must_use]
    pub fn damping(&self) -> f64 {
        self.damping
    }

    /// The position and velocity `elapsed_seconds` after a spring that was at `from` with
    /// `velocity` (units a second) started toward `target`.
    ///
    /// Below a damping of 1 the spring is underdamped and overshoots; at 1 it is critically
    /// damped. A negative elapsed time counts as 0, which returns `from` and `velocity` as
    /// given.
    #[must_use]
    pub fn at(&self, from: f64, velocity: f64, target: f64, elapsed_seconds: f64) -> (f64, f64) {
        if elapsed_seconds <= 0.0 {
            return (from, velocity);
        }
        let t = elapsed_seconds;
        let w = core::f64::consts::TAU / self.response;
        let zeta = self.damping;
        let offset = from - target;
        if zeta >= 1.0 {
            let decay = libm::exp(-w * t);
            let carried = velocity + w * offset;
            let position = decay * (offset + carried * t);
            let speed = decay * (velocity - w * carried * t);
            return (target + position, speed);
        }
        let wd = w * libm::sqrt(1.0 - zeta * zeta);
        let decay = libm::exp(-zeta * w * t);
        let cos = libm::cos(wd * t);
        let sin = libm::sin(wd * t);
        let sine_part = (velocity + zeta * w * offset) / wd;
        let position = decay * (offset * cos + sine_part * sin);
        let speed = decay * (velocity * cos - ((zeta * w * velocity + w * w * offset) / wd) * sin);
        (target + position, speed)
    }

    /// Whether a spring started as [`Spring::at`] says has arrived `elapsed_seconds` after its
    /// start: within `settle` of its target, at most [`SETTLE_SPEED_FACTOR`] times that fast, and
    /// sure to stay so.
    ///
    /// It reads the envelope that bounds the spring's distance and speed rather than one sample,
    /// which an oscillation can bring near the target for a moment. The envelope only falls once
    /// it is past its peak, so a spring that has arrived at one time has arrived at every later
    /// one, whichever frames sample it.
    fn settled(
        &self,
        from: f64,
        velocity: f64,
        target: f64,
        elapsed_seconds: f64,
        settle: f64,
    ) -> bool {
        let t = elapsed_seconds.max(0.0);
        let w = core::f64::consts::TAU / self.response;
        let zeta = self.damping;
        let offset = from - target;
        let (near, slow) = (settle, SETTLE_SPEED_FACTOR * settle);
        if zeta >= 1.0 {
            // Distance and speed are each at most e^(-wt) (a + bt), which falls once its slope,
            // e^(-wt) (b - w (a + bt)), is no longer positive.
            let decay = libm::exp(-w * t);
            let below =
                |a: f64, b: f64, limit: f64| decay * (a + b * t) <= limit && b <= w * (a + b * t);
            let carried = (velocity + w * offset).abs();
            return below(offset.abs(), carried, near) && below(velocity.abs(), w * carried, slow);
        }
        let wd = w * libm::sqrt(1.0 - zeta * zeta);
        let decay = libm::exp(-zeta * w * t);
        let sine_part = (velocity + zeta * w * offset) / wd;
        let speed_sine_part = (zeta * w * velocity + w * w * offset) / wd;
        decay * libm::hypot(offset, sine_part) <= near
            && decay * libm::hypot(velocity, speed_sine_part) <= slow
    }
}

/// A coast: a scroll let go at a speed, slowed as by friction, the speed falling by e every
/// `time_constant` seconds, to the stop it would reach.
///
/// Its position is a closed form of the time, as a spring's is, so a coast runs on the render
/// thread while the UI thread is busy and looks the same at any refresh rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coast {
    time_constant: f64,
}

impl Coast {
    /// A coast whose speed falls by e every `time_constant` seconds, at least 0.01.
    #[must_use]
    pub fn new(time_constant: f64) -> Coast {
        Coast { time_constant: time_constant.max(MIN_TIME_CONSTANT) }
    }

    /// How far a coast let go at `velocity` units a second goes before it stops.
    #[must_use]
    pub fn distance(self, velocity: f64) -> f64 {
        velocity * self.time_constant
    }

    /// The position and velocity `elapsed_seconds` after a coast let go at `from` with
    /// `velocity`.
    fn at(self, from: f64, velocity: f64, elapsed_seconds: f64) -> (f64, f64) {
        let left = libm::exp(-elapsed_seconds.max(0.0) / self.time_constant);
        (from + self.distance(velocity) * (1.0 - left), velocity * left)
    }
}

/// A spring as a value, for a canvas that animates its own drawing from the `since_last` of each
/// frame.
///
/// It keeps its position and velocity, so a target that moves while it runs makes it spring on
/// from where it is at the speed it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Springing {
    spring: Spring,
    position: f64,
    velocity: f64,
}

impl Springing {
    /// A spring at rest at `position`.
    #[must_use]
    pub fn new(spring: Spring, position: f64) -> Springing {
        Springing { spring, position, velocity: 0.0 }
    }

    /// The position after the last advance.
    #[must_use]
    pub fn position(&self) -> f64 {
        self.position
    }

    /// The velocity, in units a second, after the last advance.
    #[must_use]
    pub fn velocity(&self) -> f64 {
        self.velocity
    }

    /// Moves toward `target` by `since_last`, the time between the previous frame and this one,
    /// and returns the position.
    ///
    /// The closed form is evaluated over `since_last` from the spring's own position and
    /// velocity, so the result follows the frame's time and not a step size, and splitting an
    /// interval in two gives the same place as one advance over all of it.
    pub fn advance(&mut self, target: f64, since_last: Duration) -> f64 {
        let (position, velocity) =
            self.spring.at(self.position, self.velocity, target, since_last.as_secs_f64());
        self.position = position;
        self.velocity = velocity;
        position
    }
}

/// How a property gets to its target: at once, along a token curve, or on a spring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// An instant change.
    None,
    /// A curve of [`SHORT`].
    Short,
    /// A curve of [`MEDIUM`].
    Medium,
    /// A curve of [`LONG`].
    Long,
    /// A spring, which has no fixed duration.
    Spring(Spring),
    /// A coast, which stops where its start velocity takes it.
    Coast(Coast),
}

impl Motion {
    /// A spring of `response` seconds and `damping`, clamped as [`Spring::new`] says.
    #[must_use]
    pub fn spring(response: f64, damping: f64) -> Motion {
        Motion::Spring(Spring::new(response, damping))
    }

    /// The duration of a timed motion, and none for an instant change or a spring.
    #[must_use]
    pub fn duration(self) -> Option<Duration> {
        match self {
            Motion::Short => Some(SHORT),
            Motion::Medium => Some(MEDIUM),
            Motion::Long => Some(LONG),
            Motion::None | Motion::Spring(_) | Motion::Coast(_) => None,
        }
    }
}

/// What a [`Moving`] shows at one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// The property's value, in its own units.
    pub value: f64,
    /// The value's rate of change, in units a second.
    pub velocity: f64,
    /// Whether the property has arrived: the render thread stops drawing for it.
    pub settled: bool,
}

/// One property's motion, as the UI thread sends it and the render thread samples it.
///
/// Times are nanoseconds on the monotonic clock. The motion has no start until [`start_at`] sets
/// one: the start is the predicted presentation time of the first frame that draws it, never the
/// moment the command ran, so a first frame that takes long to build does not show the motion
/// part way through.
///
/// [`start_at`]: Moving::start_at
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moving {
    motion: Motion,
    start: Option<u64>,
    delay: u64,
    from: f64,
    velocity: f64,
    target: f64,
    settle: f64,
}

impl Moving {
    /// A motion from `from`, moving at `velocity` units a second, to `target`. A coast stops
    /// where its velocity takes it, so its target is that, whatever `target` says.
    ///
    /// `settle` is the distance, in the property's own units, within which the property counts as
    /// arrived: half a logical pixel in device pixels for an offset, 1/512 for an opacity.
    #[must_use]
    pub fn new(motion: Motion, from: f64, velocity: f64, target: f64, settle: f64) -> Moving {
        let target = match motion {
            Motion::Coast(coast) => from + coast.distance(velocity),
            _ => target,
        };
        Moving { motion, start: None, delay: 0, from, velocity, target, settle }
    }

    /// A property at rest at `value`.
    #[must_use]
    pub fn still(value: f64, settle: f64) -> Moving {
        Moving::new(Motion::None, value, 0.0, value, settle)
    }

    /// The distance within which it counts as arrived.
    #[must_use]
    pub fn settle(&self) -> f64 {
        self.settle
    }

    /// It, counting as arrived within `settle`.
    #[must_use]
    pub fn with_settle(self, settle: f64) -> Moving {
        Moving { settle, ..self }
    }

    /// It, starting `delay` nanoseconds after the time [`start_at`](Moving::start_at) is given:
    /// until then it stays where it starts from.
    #[must_use]
    pub fn with_delay(self, delay: u64) -> Moving {
        Moving { delay, ..self }
    }

    /// It, before any frame drew it.
    #[must_use]
    pub fn not_started(self) -> Moving {
        Moving { start: None, ..self }
    }

    /// The same motion `by` further on, from its start to its target.
    #[must_use]
    pub fn shifted(self, by: f64) -> Moving {
        Moving { from: self.from + by, target: self.target + by, ..self }
    }

    /// How it goes to its target.
    #[must_use]
    pub fn motion(&self) -> Motion {
        self.motion
    }

    /// The value the motion moves toward.
    #[must_use]
    pub fn target(&self) -> f64 {
        self.target
    }

    /// The motion's start time, if [`start_at`](Moving::start_at) has set one.
    #[must_use]
    pub fn start(&self) -> Option<u64> {
        self.start
    }

    /// Sets the start time, in nanoseconds, to that of the first frame that draws the motion, or
    /// to its delay after it. A motion that has started keeps its start, so a second call does
    /// nothing.
    pub fn start_at(&mut self, time: u64) {
        self.start.get_or_insert(time.saturating_add(self.delay));
    }

    /// The motion at `time`, in nanoseconds on the same clock as the start.
    ///
    /// Before the start, or with none, it shows `from` and the start velocity and has not
    /// settled; an instant change has already arrived. A timed motion ignores the start
    /// velocity, since a curve has its own, and has settled a millisecond before its duration is
    /// over. Once settled the value is exactly the target and the velocity 0, so the last frame
    /// is the same pixels on every machine.
    #[must_use]
    pub fn sample(&self, time: u64) -> Sample {
        let arrived = Sample { value: self.target, velocity: 0.0, settled: true };
        if matches!(self.motion, Motion::None) {
            return arrived;
        }
        let Some(start) = self.start else {
            return Sample { value: self.from, velocity: self.velocity, settled: false };
        };
        let elapsed = time.saturating_sub(start);
        match self.motion {
            Motion::None => arrived,
            Motion::Spring(spring) => self.sample_spring(&spring, elapsed),
            Motion::Coast(coast) => self.sample_coast(coast, elapsed),
            timed => {
                let duration = timed.duration().unwrap_or_default();
                self.sample_timed(duration, elapsed)
            }
        }
    }

    /// The sample of a timed motion `elapsed` nanoseconds after its start.
    fn sample_timed(&self, duration: Duration, elapsed: u64) -> Sample {
        let length = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
        if elapsed.saturating_add(NEAR_END) >= length {
            return Sample { value: self.target, velocity: 0.0, settled: true };
        }
        let progress = nanos(elapsed) / nanos(length);
        let distance = self.target - self.from;
        Sample {
            value: self.from + distance * ease(progress),
            velocity: distance * ease_slope(progress) / duration.as_secs_f64(),
            settled: false,
        }
    }

    /// The sample of a spring `elapsed` nanoseconds after its start.
    fn sample_spring(&self, spring: &Spring, elapsed: u64) -> Sample {
        let seconds = nanos(elapsed) / 1e9;
        if spring.settled(self.from, self.velocity, self.target, seconds, self.settle) {
            return Sample { value: self.target, velocity: 0.0, settled: true };
        }
        let (value, velocity) = spring.at(self.from, self.velocity, self.target, seconds);
        Sample { value, velocity, settled: false }
    }

    /// The sample of a coast `elapsed` nanoseconds after its start. Its distance from the stop is
    /// its speed times the time constant, and both only fall, so once it has arrived it stays.
    fn sample_coast(&self, coast: Coast, elapsed: u64) -> Sample {
        let (value, velocity) = coast.at(self.from, self.velocity, nanos(elapsed) / 1e9);
        let near = coast.distance(velocity).abs() <= self.settle;
        if near && velocity.abs() <= SETTLE_SPEED_FACTOR * self.settle {
            return Sample { value: self.target, velocity: 0.0, settled: true };
        }
        Sample { value, velocity, settled: false }
    }

    /// A motion of `motion` toward `target` from where this one is at `time`, at the speed it has
    /// there, and not yet started.
    ///
    /// A target that moves part way through never jumps back to a start: a spring carries the
    /// velocity into the new motion, a coast takes the one that stops it at the target, and a
    /// timed curve starts from the value at the curve's own speed, which is slow at its start.
    #[must_use]
    pub fn retarget(&self, time: u64, motion: Motion, target: f64) -> Moving {
        let here = self.sample(time);
        let velocity = match motion {
            Motion::Coast(coast) => (target - here.value) / coast.time_constant,
            _ => here.velocity,
        };
        let moving = Moving::new(motion, here.value, velocity, target, self.settle);
        Moving { target, ..moving }
    }
}

// The tests compare exact floating-point values on purpose: the motion's contract is that a
// sample is bit for bit the same wherever it runs, and that an arrival is exactly the target.
#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: u64 = 16_666_667;

    /// The x coordinate of the curve, evaluated in the Bernstein form from the control points
    /// directly, so the test does not share a formula with the code it checks.
    fn reference_point(s: f64) -> (f64, f64) {
        let (x1, y1, x2, y2) = (0.2, 0.0, 0.0, 1.0);
        let u = 1.0 - s;
        let x = 3.0 * u * u * s * x1 + 3.0 * u * s * s * x2 + s * s * s;
        let y = 3.0 * u * u * s * y1 + 3.0 * u * s * s * y2 + s * s * s;
        (x, y)
    }

    /// The curve's y at `progress`, found by bisection on the parameter with 200 halvings.
    fn reference_ease(progress: f64) -> f64 {
        let (mut low, mut high) = (0.0_f64, 1.0_f64);
        for _ in 0..200 {
            let middle = 0.5 * (low + high);
            if reference_point(middle).0 < progress {
                low = middle;
            } else {
                high = middle;
            }
        }
        reference_point(0.5 * (low + high)).1
    }

    fn timed(motion: Motion, from: f64, target: f64) -> Moving {
        let mut moving = Moving::new(motion, from, 0.0, target, 0.5);
        moving.start_at(1_000);
        moving
    }

    fn springing(from: f64, velocity: f64, target: f64, spring: Motion) -> Moving {
        let mut moving = Moving::new(spring, from, velocity, target, 0.5);
        moving.start_at(0);
        moving
    }

    /// The first time, in whole milliseconds, at which the motion has settled.
    fn settle_millis(moving: &Moving) -> u64 {
        (0..10_000).find(|ms| moving.sample(ms * 1_000_000).settled).unwrap_or(u64::MAX)
    }

    #[test]
    fn the_curve_starts_at_zero_and_ends_at_one() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
    }

    #[test]
    fn the_curve_clamps_progress_to_the_unit_range() {
        assert_eq!(ease(-3.0), 0.0);
        assert_eq!(ease(7.5), 1.0);
        assert_eq!(ease_slope(-3.0), 0.0);
        assert_eq!(ease_slope(7.5), 0.0);
    }

    #[test]
    fn the_curve_is_not_symmetric() {
        // It leaves quickly and arrives slowly, so the first quarter covers far more than the
        // last quarter would if the curve were mirrored.
        assert!(ease(0.5) > 0.5);
        assert!((ease(0.25) + ease(0.75) - 1.0).abs() > 0.1);
    }

    #[test]
    fn the_curve_never_decreases_over_a_thousand_steps() {
        let mut last = ease(0.0);
        for step in 1..=1000 {
            let value = ease(f64::from(step) / 1000.0);
            assert!(value >= last, "ease fell from {last} to {value} at step {step}");
            assert!((0.0..=1.0).contains(&value));
            last = value;
        }
    }

    #[test]
    fn the_curve_matches_a_bisection_reference_at_known_points() {
        for progress in [0.001, 0.05, 0.1, 0.25, 0.4, 0.5, 0.75, 0.9, 0.999] {
            let expected = reference_ease(progress);
            let got = ease(progress);
            assert!((got - expected).abs() < 1e-12, "ease({progress}) = {got}, not {expected}");
        }
    }

    #[test]
    fn the_curve_matches_the_reference_over_a_fine_grid() {
        for step in 1..1000 {
            let progress = f64::from(step) / 1000.0;
            assert!((ease(progress) - reference_ease(progress)).abs() < 1e-12);
        }
    }

    #[test]
    fn the_curve_has_no_slope_at_its_ends() {
        assert_eq!(ease_slope(0.0), 0.0);
        assert_eq!(ease_slope(1.0), 0.0);
    }

    #[test]
    fn the_slope_is_the_rate_of_change_of_the_curve() {
        for progress in [0.05, 0.2, 0.5, 0.8] {
            let step = 1e-6;
            let measured = (ease(progress + step) - ease(progress - step)) / (2.0 * step);
            assert!((ease_slope(progress) - measured).abs() < 1e-5);
        }
    }

    #[test]
    fn a_critically_damped_spring_never_overshoots_from_rest() {
        let spring = Spring::new(0.4, 1.0);
        for step in 0..=2000 {
            let (position, _) = spring.at(0.0, 0.0, 100.0, f64::from(step) / 1000.0);
            assert!(position <= 100.0 + 1e-9, "overshot to {position} at step {step}");
            assert!(position >= 0.0);
        }
    }

    #[test]
    fn an_underdamped_spring_overshoots_and_settles() {
        let spring = Spring::new(0.4, 0.5);
        let peak = (0..=2000)
            .map(|step| spring.at(0.0, 0.0, 100.0, f64::from(step) / 1000.0).0)
            .fold(0.0_f64, f64::max);
        assert!(peak > 100.5, "peak was {peak}");
        let (position, velocity) = spring.at(0.0, 0.0, 100.0, 5.0);
        assert!((position - 100.0).abs() < 1e-3);
        assert!(velocity.abs() < 1e-2);
    }

    #[test]
    fn a_spring_of_response_point_four_and_damping_point_nine_settles_in_under_a_second() {
        let moving = springing(0.0, 0.0, 100.0, Motion::spring(0.4, 0.9));
        let millis = settle_millis(&moving);
        assert!(millis < 1000, "settled after {millis} ms");
        assert!(millis > 100, "settled after only {millis} ms");
    }

    #[test]
    fn a_spring_at_its_start_is_where_it_started_and_as_fast() {
        let spring = Spring::new(0.4, 0.8);
        assert_eq!(spring.at(12.5, -300.0, 40.0, 0.0), (12.5, -300.0));
        assert_eq!(spring.at(12.5, -300.0, 40.0, -1.0), (12.5, -300.0));
    }

    #[test]
    fn a_spring_with_speed_toward_its_target_runs_ahead_of_one_from_rest() {
        let spring = Spring::new(0.4, 1.0);
        let from_rest = spring.at(0.0, 0.0, 100.0, 0.1).0;
        let thrown = spring.at(0.0, 500.0, 100.0, 0.1).0;
        assert!(thrown > from_rest);
    }

    #[test]
    fn a_spring_clamps_its_response_and_damping() {
        let quick = Spring::new(0.0, 5.0);
        assert_eq!(quick.response(), 0.02);
        assert_eq!(quick.damping(), 1.0);
        let loose = Spring::new(-1.0, 0.0);
        assert_eq!(loose.response(), 0.02);
        assert_eq!(loose.damping(), 0.05);
        let inside = Spring::new(0.4, 0.9);
        assert_eq!((inside.response(), inside.damping()), (0.4, 0.9));
    }

    #[test]
    fn the_least_damped_spring_still_settles() {
        let moving = springing(0.0, 0.0, 100.0, Motion::spring(0.4, 0.0));
        assert!(settle_millis(&moving) < 10_000);
    }

    #[test]
    fn a_retarget_starts_from_the_value_and_velocity_the_motion_has() {
        let old = springing(0.0, 0.0, 100.0, Motion::spring(0.4, 0.8));
        let time = 120_000_000;
        let here = old.sample(time);
        assert!(here.velocity > 0.0 && !here.settled);
        let mut next = old.retarget(time, Motion::spring(0.4, 0.8), 0.0);
        assert_eq!(next.start(), None);
        let before_start = next.sample(time);
        assert_eq!((before_start.value, before_start.velocity), (here.value, here.velocity));
        next.start_at(time);
        let at_start = next.sample(time);
        assert_eq!((at_start.value, at_start.velocity), (here.value, here.velocity));
    }

    #[test]
    fn a_retargeted_spring_carries_its_speed_into_the_next_target() {
        let old = springing(0.0, 0.0, 100.0, Motion::spring(0.4, 1.0));
        let time = 100_000_000;
        let mut next = old.retarget(time, Motion::spring(0.4, 1.0), 0.0);
        next.start_at(time);
        // Still moving toward the old target for a moment, instead of turning back at once.
        let soon = next.sample(time + 10_000_000);
        assert!(soon.value > old.sample(time).value);
    }

    #[test]
    fn a_retarget_of_a_motion_that_has_settled_starts_at_rest_on_the_old_target() {
        let old = springing(0.0, 0.0, 100.0, Motion::spring(0.3, 1.0));
        let next = old.retarget(5_000_000_000, Motion::Short, 50.0);
        let sample = next.sample(5_000_000_000);
        assert_eq!((sample.value, sample.velocity), (100.0, 0.0));
    }

    #[test]
    fn sampling_the_same_time_twice_gives_the_same_result() {
        let moving = springing(3.0, 40.0, 90.0, Motion::spring(0.35, 0.7));
        let curve = timed(Motion::Medium, 3.0, 90.0);
        for time in [0, 1, 77_000_000, 150_000_000, 999_999_999] {
            assert_eq!(moving.sample(time), moving.sample(time));
            assert_eq!(curve.sample(time), curve.sample(time));
        }
    }

    #[test]
    fn sampling_frame_by_frame_equals_sampling_at_the_end_directly() {
        let moving = springing(0.0, 0.0, 100.0, Motion::spring(0.4, 0.6));
        let mut last = moving.sample(0);
        for frame in 1..=40 {
            last = moving.sample(frame * FRAME);
        }
        assert_eq!(last, moving.sample(40 * FRAME));
    }

    #[test]
    fn a_springing_value_advanced_by_frames_matches_one_advance_over_all_of_them() {
        let spring = Spring::new(0.4, 0.6);
        let mut by_frames = Springing::new(spring, 0.0);
        for _ in 0..40 {
            by_frames.advance(100.0, Duration::from_nanos(FRAME));
        }
        let mut at_once = Springing::new(spring, 0.0);
        at_once.advance(100.0, Duration::from_nanos(40 * FRAME));
        assert!((by_frames.position() - at_once.position()).abs() < 1e-9);
        assert!((by_frames.velocity() - at_once.velocity()).abs() < 1e-7);
    }

    #[test]
    fn a_springing_value_moves_toward_a_target_and_keeps_its_velocity() {
        let mut value = Springing::new(Spring::new(0.4, 1.0), 0.0);
        assert_eq!(value.velocity(), 0.0);
        let position = value.advance(100.0, Duration::from_millis(50));
        assert_eq!(position, value.position());
        assert!(position > 0.0 && position < 100.0);
        assert!(value.velocity() > 0.0);
        let after_turn = value.advance(0.0, Duration::from_millis(5));
        assert!(after_turn > position, "turned back at once");
    }

    #[test]
    fn an_instant_change_settles_at_once_on_the_target() {
        let mut moving = Moving::new(Motion::None, 10.0, 99.0, 20.0, 0.5);
        let before = moving.sample(0);
        assert_eq!(before, Sample { value: 20.0, velocity: 0.0, settled: true });
        moving.start_at(5);
        assert_eq!(moving.sample(5), before);
    }

    #[test]
    fn a_motion_before_its_start_shows_where_it_began() {
        let moving = Moving::new(Motion::Long, 10.0, 7.0, 20.0, 0.5);
        let sample = moving.sample(123_456_789);
        assert_eq!(sample, Sample { value: 10.0, velocity: 7.0, settled: false });
        let spring = Moving::new(Motion::spring(0.4, 0.9), 10.0, 7.0, 20.0, 0.5);
        assert_eq!(spring.sample(9), Sample { value: 10.0, velocity: 7.0, settled: false });
    }

    #[test]
    fn a_second_start_does_nothing() {
        let mut moving = Moving::new(Motion::Short, 0.0, 0.0, 1.0, 0.01);
        moving.start_at(100);
        moving.start_at(900);
        assert_eq!(moving.start(), Some(100));
    }

    #[test]
    fn a_time_before_the_start_shows_the_first_instant() {
        let moving = timed(Motion::Medium, 0.0, 50.0);
        assert_eq!(moving.sample(10), moving.sample(1_000));
        assert_eq!(moving.sample(1_000).value, 0.0);
    }

    #[test]
    fn timed_motions_reach_the_target_just_before_their_duration() {
        for (motion, duration) in
            [(Motion::Short, SHORT), (Motion::Medium, MEDIUM), (Motion::Long, LONG)]
        {
            assert_eq!(motion.duration(), Some(duration));
            let moving = timed(motion, 3.7, 91.3);
            let end = 1_000 + u64::try_from(duration.as_nanos()).unwrap() - NEAR_END;
            let before = moving.sample(end - 1);
            assert!(!before.settled);
            assert!((before.value - 91.3).abs() < 0.01, "{motion:?} jumps at its end");
            let at = moving.sample(end);
            assert_eq!(at, Sample { value: 91.3, velocity: 0.0, settled: true });
            assert_eq!(moving.sample(u64::MAX), at);
        }
    }

    #[test]
    fn a_fade_draws_as_many_frames_whichever_refresh_it_begins_with() {
        const SECOND: u64 = 1_000_000_000;
        for (rate, frames) in [(60, 6), (120, 12), (240, 24)] {
            // When a refresh is, and when a frame that is planned for it is thought to show: a
            // period after the one before, to the nearest nanosecond.
            let shown = |count: u64| count * SECOND / rate;
            let planned = |count: u64| shown(count - 1) + (SECOND + rate / 2) / rate;
            for first in 1..=6 {
                for start in [shown(first), planned(first)] {
                    let mut fade = Moving::new(Motion::Short, 0.0, 0.0, 1.0, 0.002);
                    fade.start_at(start);
                    let last = |time: &dyn Fn(u64) -> u64| {
                        (0..100).find(|count| fade.sample(time(first + count)).settled)
                    };
                    assert_eq!(last(&shown), Some(frames), "{rate} Hz from {first}");
                    assert_eq!(last(&planned), Some(frames), "{rate} Hz from {first}, planned");
                }
            }
        }
    }

    #[test]
    fn a_timed_motion_follows_the_curve_and_ignores_the_start_velocity() {
        let mut moving = Moving::new(Motion::Medium, 10.0, 5_000.0, 30.0, 0.5);
        moving.start_at(0);
        let half = u64::try_from(MEDIUM.as_nanos()).unwrap() / 2;
        let sample = moving.sample(half);
        assert!((sample.value - (10.0 + 20.0 * ease(0.5))).abs() < 1e-12);
        let expected_speed = 20.0 * ease_slope(0.5) / MEDIUM.as_secs_f64();
        assert!((sample.velocity - expected_speed).abs() < 1e-9);
        assert_eq!(moving.sample(0).velocity, 0.0);
    }

    #[test]
    fn a_spring_ends_on_the_target_with_no_speed() {
        let moving = springing(0.0, 0.0, 100.0, Motion::spring(0.4, 0.9));
        let end = moving.sample(3_000_000_000);
        assert_eq!(end, Sample { value: 100.0, velocity: 0.0, settled: true });
    }

    #[test]
    fn a_spring_that_is_near_but_still_fast_has_not_settled() {
        // Passing through the target at speed is not arriving.
        let moving = springing(0.0, 0.0, 100.0, Motion::spring(0.4, 0.3));
        let passing = (0..2_000)
            .map(|ms| moving.sample(ms * 1_000_000))
            .find(|sample| (sample.value - 100.0).abs() <= 0.5 && sample.velocity.abs() > 5.0);
        assert!(passing.is_some_and(|sample| !sample.settled));
    }

    #[test]
    fn a_property_at_rest_is_settled_on_its_value() {
        let moving = Moving::still(42.0, 0.5);
        assert_eq!(moving.target(), 42.0);
        assert_eq!(moving.sample(0), Sample { value: 42.0, velocity: 0.0, settled: true });
    }

    #[test]
    fn only_timed_motions_have_a_duration() {
        assert_eq!(Motion::None.duration(), None);
        assert_eq!(Motion::spring(0.4, 0.9).duration(), None);
        assert_eq!(Motion::spring(0.4, 0.9), Motion::Spring(Spring::new(0.4, 0.9)));
    }

    #[test]
    fn the_duration_tokens_are_the_design_tokens() {
        assert_eq!(SHORT.as_millis(), 100);
        assert_eq!(MEDIUM.as_millis(), 160);
        assert_eq!(LONG.as_millis(), 240);
    }

    #[test]
    fn a_spring_that_has_arrived_stays_arrived_at_every_later_time() {
        for (response, damping) in [(0.4, 0.9), (0.3, 0.5), (0.5, 1.0), (0.2, 0.05)] {
            let mut moving = springing(0.0, 900.0, 300.0, Motion::spring(response, damping));
            moving.start_at(0);
            let first =
                (0..20_000).map(|step| step * 250_000).find(|time| moving.sample(*time).settled);
            let first = first.expect("every spring settles within five seconds");
            for time in (first..first + 2_000_000_000).step_by(97_331) {
                assert!(moving.sample(time).settled, "({response}, {damping}) at {time}");
            }
        }
    }

    #[test]
    fn a_coast_slows_to_where_its_speed_takes_it_and_stays_there() {
        let coast = Coast::new(0.325);
        let mut moving = Moving::new(Motion::Coast(coast), 100.0, 2_000.0, 0.0, 0.5);
        assert_eq!(moving.target(), 100.0 + 2_000.0 * 0.325);
        moving.start_at(5);
        let at = |time: u64| moving.sample(5 + time);
        assert_eq!(at(0).value, 100.0);
        assert!(at(FRAME).value > 100.0 && at(FRAME).velocity < 2_000.0);
        let mut last = at(0);
        let mut settled_at = None;
        for frame in 1..600 {
            let now = at(frame * FRAME);
            assert!(now.value >= last.value, "a coast never turns back");
            if now.settled && settled_at.is_none() {
                settled_at = Some(frame);
            }
            assert_eq!(now.settled, settled_at.is_some(), "frame {frame}");
            last = now;
        }
        assert_eq!(last.value, moving.target());
        assert!(settled_at.is_some_and(|frame| frame < 240), "a coast stops within 4 s");
    }

    #[test]
    fn a_coast_sent_elsewhere_goes_on_from_where_it_is_and_stops_there() {
        let coast = Motion::Coast(Coast::new(0.325));
        let mut moving = Moving::new(coast, 100.0, -2_000.0, 0.0, 0.5);
        moving.start_at(0);
        let here = moving.sample(6 * FRAME).value;
        let mut nearer = moving.retarget(6 * FRAME, coast, 0.0);
        nearer.start_at(6 * FRAME);
        assert_eq!(nearer.sample(6 * FRAME).value, here);
        assert_eq!(nearer.target(), 0.0);
        let rest = nearer.sample(300 * FRAME);
        assert!(rest.settled);
        assert_eq!(rest.value, 0.0);
    }

    #[test]
    fn a_delayed_motion_stays_where_it_starts_until_its_time_comes() {
        for motion in [Motion::Medium, Motion::spring(0.3, 0.8)] {
            let mut moving = Moving::new(motion, 100.0, 0.0, 0.0, 0.5).with_delay(3 * FRAME);
            moving.start_at(FRAME);
            let waits = moving.sample(4 * FRAME);
            assert_eq!((waits.value, waits.settled), (100.0, false));
            assert!(moving.sample(6 * FRAME).value < 100.0);
            assert!(moving.sample(100 * FRAME).settled);
        }
    }

    #[test]
    fn a_coast_has_no_duration_and_its_shortest_time_constant_holds() {
        assert_eq!(Motion::Coast(Coast::new(0.0)).duration(), None);
        assert_eq!(Coast::new(0.0).distance(100.0), 100.0 * MIN_TIME_CONSTANT);
    }
}
