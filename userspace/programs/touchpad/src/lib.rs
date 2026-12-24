// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a laptop's touchpad and pointing stick feel on the desktop
//! (ADR 1132): what windowd(1) makes of the fingers a touchpad reports
//! and of a pointing stick's pushes.
//!
//! A touchpad reports where its fingers are, frame by frame, as Linux's
//! type B multi-touch protocol does (radix-input(2)). [`events::Frames`]
//! puts the events of a device's file together into [`Frame`]s, and an
//! [`Engine`] turns each frame into [`Act`]s: the pointer moves, a
//! button goes down or up, the view scrolls, a pinch zooms, a swipe of
//! three or four fingers acts. It works in millimeters and milliseconds,
//! so that every touchpad feels the same, whatever its resolution:
//!
//! - `motion` moves the pointer on a curve of the finger's speed;
//! - `tap` makes taps into clicks, and a tap and a touch into a drag;
//! - `click` says which button pressing a clickpad is;
//! - `scroll` scrolls with two fingers, and goes on by itself after
//!   they lift for programs that cannot;
//! - `palm` tells palms, thumbs and touches made while typing from
//!   fingers;
//! - `gesture` tells scrolling from pinching, and recognizes swipes.
//!
//! [`stick`] is a pointing stick's middle button, which scrolls while
//! the stick is pushed.
//!
//! Nothing here reads a device, keeps a clock or tells a program
//! anything: windowd gives an engine the frames and the time, and does
//! what the acts say. So every rule is a function of frames and times,
//! tested on the host with frames written by hand and with those a
//! laptop recorded.

#![forbid(unsafe_code)]

mod click;
mod contacts;
pub mod events;
mod gesture;
mod motion;
mod palm;
mod scroll;
pub mod stick;
mod tap;

#[cfg(test)]
mod tests;

use radix_abi::input::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT};

use contacts::{Role, Touches};
pub use gesture::{FLICK, SWIPE_BEGINS_AT};
use gesture::{Pinch, Swipe, Two};
use motion::Motion;
use palm::Palms;
use scroll::{Coast, Scroll};
use tap::{Fingers, Taps};

/// A millisecond, in nanoseconds.
pub const MS: u64 = 1_000_000;

/// The most fingers a touchpad tells apart in its slots: the kernel's
/// INPUT_SLOTS_MAX.
pub const SLOTS: usize = radix_abi::input::INPUT_SLOTS_MAX as usize;

// The slots of a frame's touches are kept as the bits of a u16.
const _: () = assert!(SLOTS <= 16);

/// One axis of a touchpad's surface, in the device's own units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    /// The least value it reports.
    pub min: i32,
    /// The most.
    pub max: i32,
    /// How many units make a millimeter; 0 where the device does not
    /// say, and the axis is then taken to be as long as
    /// [`Surface::new`] guesses.
    pub per_mm: i32,
}

/// A place on a touchpad's surface, or how far apart two places are:
/// millimeters from its left edge and down from its top edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// Rightwards.
    pub x: f64,
    /// Downwards.
    pub y: f64,
}

impl Place {
    /// How far `self` is from `from`, as a place relative to it.
    #[must_use]
    pub fn minus(self, from: Place) -> Place {
        Place { x: self.x - from.x, y: self.y - from.y }
    }

    /// The length of `self` taken as a distance from the corner.
    #[must_use]
    pub fn length(self) -> f64 {
        self.x.hypot(self.y)
    }

    /// The place halfway between the `places`; the corner if there are
    /// none.
    #[must_use]
    pub fn middle(places: impl IntoIterator<Item = Place>) -> Place {
        let (mut sum, mut count) = (Place::default(), 0.0);
        for place in places {
            (sum.x, sum.y, count) = (sum.x + place.x, sum.y + place.y, count + 1.0);
        }
        if count == 0.0 { sum } else { Place { x: sum.x / count, y: sum.y / count } }
    }
}

/// What a touchpad is: its surface and what it can report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// Across.
    pub x: Axis,
    /// Down.
    pub y: Axis,
    /// How many fingers it gives a place each, in slots: 1 to
    /// [`SLOTS`]. It may count more fingers than that
    /// ([`Frame::fingers`]).
    pub slots: usize,
    /// Whether pressing the surface itself is its one button, the left
    /// (INPUT_PROP_BUTTONPAD): a clickpad.
    pub clickpad: bool,
    /// Whether its two slots are the corners of a box around the
    /// fingers, not the fingers themselves (INPUT_PROP_SEMI_MT).
    pub semi_mt: bool,
    /// Whether its top 10 mm are a pointing stick's three buttons
    /// (INPUT_PROP_TOPBUTTONPAD).
    pub top_buttons: bool,
}

/// How wide a touchpad that does not say its resolution is taken to
/// be, in millimeters, as Linux's libinput takes it.
const GUESSED_WIDTH: f64 = 70.0;

/// How tall.
const GUESSED_HEIGHT: f64 = 50.0;

impl Surface {
    /// Where the device's `x` and `y` are, in millimeters from the top
    /// left corner.
    #[must_use]
    pub fn place(&self, x: i32, y: i32) -> Place {
        let along = |axis: &Axis, value: i32, guessed: f64| {
            f64::from(value.saturating_sub(axis.min)) / Surface::per_mm(axis, guessed)
        };
        Place { x: along(&self.x, x, GUESSED_WIDTH), y: along(&self.y, y, GUESSED_HEIGHT) }
    }

    /// How wide and tall the surface is, in millimeters.
    #[must_use]
    pub fn size(&self) -> Place {
        self.place(self.x.max, self.y.max)
    }

    /// The units a millimeter of `axis`, which is `guessed` millimeters
    /// long when it does not say.
    fn per_mm(axis: &Axis, guessed: f64) -> f64 {
        if axis.per_mm > 0 {
            return f64::from(axis.per_mm);
        }
        let span = f64::from(axis.max.saturating_sub(axis.min)).max(1.0);
        span / guessed
    }
}

/// One finger that touches, as the device reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Contact {
    /// Its slot.
    pub slot: usize,
    /// The number the device gave it when it landed
    /// (ABS_MT_TRACKING_ID): another number in the same slot is
    /// another finger.
    pub id: i32,
    /// Across, in the device's units.
    pub x: i32,
    /// Down.
    pub y: i32,
    /// Whether the device calls it a palm (MT_TOOL_PALM).
    pub palm: bool,
}

/// What a touchpad reported at once: the fingers on it, how many it
/// counts, and its buttons.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// When, on the monotonic clock.
    pub time_ns: u64,
    /// The fingers in its slots, in the order of the slots.
    pub contacts: Vec<Contact>,
    /// How many fingers it counts (BTN_TOOL_FINGER to
    /// BTN_TOOL_QUINTTAP), which may be more than its slots hold.
    pub fingers: usize,
    /// Its buttons that are down: bit 0 the left, bit 1 the right, bit
    /// 2 the middle. A clickpad has the left alone.
    pub buttons: u8,
}

/// A frame's buttons, by bit, as Linux numbers them.
const BUTTON_CODES: [u16; 3] = [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE];

/// Which way a swipe went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    /// Leftwards.
    Left,
    /// Rightwards.
    Right,
    /// Away from the person.
    Up,
    /// Towards the person.
    Down,
}

/// Where a swipe of three or four fingers is, for what acts in whole
/// steps. How far it has gone meanwhile is [`Act::SwipeMoved`]'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// It has gone far enough to act when the fingers lift: what it
    /// will choose may show.
    Armed,
    /// It went another step further, or back a step for `back`, while
    /// armed: what it will choose is the next or the one before.
    Step {
        /// Whether back.
        back: bool,
    },
    /// It acts: the fingers lifted while it was armed, or it went far
    /// enough fast enough to act at once.
    Done,
    /// It came back, and will not act unless it goes far enough again.
    Canceled,
}

/// What a touchpad's frame comes to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// The pointer moves `dx` logical pixels right and `dy` down. `raw`
    /// is the same motion before the curve, in the counts of a mouse of
    /// 1000 counts an inch, for a program that asks for motion as the
    /// device made it.
    Move {
        /// Rightwards.
        dx: f64,
        /// Downwards.
        dy: f64,
        /// Rightwards and downwards, before the curve.
        raw: (f64, f64),
    },
    /// A button of Linux code `code` goes down, or up.
    Button {
        /// BTN_LEFT, BTN_RIGHT or BTN_MIDDLE.
        code: u16,
        /// Whether down.
        pressed: bool,
    },
    /// A button of the pointing stick's, pressed on the top strip of a
    /// touchpad that has one ([`Surface::top_buttons`]): the stick's
    /// own rules take it ([`stick::Stick::button`]).
    StickButton {
        /// BTN_LEFT, BTN_RIGHT or BTN_MIDDLE.
        code: u16,
        /// Whether down.
        pressed: bool,
    },
    /// Fingers scroll the view under the pointer, in logical pixels
    /// along Wayland's axes: rightwards and downwards are more.
    Scroll {
        /// Along the horizontal axis.
        dx: f64,
        /// Along the vertical axis.
        dy: f64,
    },
    /// The fingers that scrolled lifted.
    ScrollStop,
    /// Scrolling that goes on by itself after the fingers lifted, for a
    /// program that makes none of its own ([`Engine::coast`]); as
    /// [`Act::Scroll`].
    Coast {
        /// Along the horizontal axis.
        dx: f64,
        /// Along the vertical axis.
        dy: f64,
    },
    /// Two fingers began to pinch.
    PinchBegin,
    /// The pinch made what is under the pointer `steps` tenths larger,
    /// or smaller where negative: a wheel's notch each, with Ctrl.
    Zoom {
        /// Tenths of the size.
        steps: i32,
    },
    /// The pinching fingers lifted.
    PinchEnd,
    /// Four fingers tapped.
    FourTap,
    /// A swipe of `fingers` fingers `toward` a side is at `phase`.
    Swipe {
        /// Three or four.
        fingers: usize,
        /// Which way.
        toward: Toward,
        /// Where it is.
        phase: Phase,
    },
    /// The fingers of a swipe have gone `share` of the way that arms it.
    /// It comes with each frame from the one that makes the fingers a
    /// swipe, at [`SWIPE_BEGINS_AT`], to the last, and before what the
    /// frame makes of the swipe ([`Act::Swipe`]); also when the swipe
    /// acted already.
    SwipeMoved {
        /// Three or four, or more on a touchpad that tells them.
        fingers: usize,
        /// Which way it began, which stays however the fingers go on.
        toward: Toward,
        /// 1 where the swipe is armed, more past that, and less than 0
        /// behind where the fingers landed.
        share: f64,
    },
    /// A swipe that said how far it went ([`Act::SwipeMoved`]) is over.
    /// It comes once, and last of all that is said of the swipe.
    SwipeEnded {
        /// As many as before.
        fingers: usize,
        /// Which way it began.
        toward: Toward,
        /// How far the fingers had gone.
        share: f64,
        /// How fast they went that way as they lifted, in ways that arm a
        /// swipe a second: [`FLICK`] and more is a flick, and less than 0
        /// is back. `None` when they did not lift, but others landed or a
        /// button went down, and the swipe is canceled.
        speed: Option<f64>,
    },
}

/// Whether three fingers tapped are a middle click.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThreeFingerTap {
    /// A middle click.
    #[default]
    Middle,
    /// Nothing.
    Off,
}

/// Which button pressing a clickpad is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClickMethod {
    /// By how many fingers touch: one the left, two the right, three
    /// the middle.
    Fingers,
    /// By where: the right of the bottom strip is the right button,
    /// the rest the left.
    Areas,
    /// Two fingers or more by fingers, one by where it is, as Windows
    /// has it.
    #[default]
    Both,
}

/// How hard palms are looked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PalmRule {
    /// The touchpad's own call alone.
    Off,
    /// Its own call, and fingers that land at its sides.
    #[default]
    Normal,
    /// Wider sides, and no taps just after typing.
    Strict,
}

/// What the person has set of how a touchpad feels (windowd.json(5)'s
/// `touchpad` keys).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How much faster or slower than as built the pointer moves: 2 to
    /// this power times as far, from -1 to 1.
    pub speed: f64,
    /// Whether a tap is a click.
    pub tap: bool,
    /// Whether three fingers tapped are a middle click.
    pub three_finger_tap: ThreeFingerTap,
    /// Whether a drag goes on after its finger lifts, until the next
    /// tap.
    pub tap_drag_lock: bool,
    /// Which button pressing a clickpad is.
    pub click: ClickMethod,
    /// How much faster or slower than as built fingers scroll: 2 to
    /// this power times as far, from -1 to 1.
    pub scroll_speed: f64,
    /// Whether the view goes the way the fingers go, as a page pushed
    /// by them would.
    pub natural_scroll: bool,
    /// How hard palms are looked for.
    pub palm: PalmRule,
    /// Whether swipes of three and four fingers act.
    pub gestures: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            speed: 0.0,
            tap: true,
            three_finger_tap: ThreeFingerTap::Middle,
            tap_drag_lock: false,
            click: ClickMethod::Both,
            scroll_speed: 0.0,
            natural_scroll: false,
            palm: PalmRule::Normal,
            gestures: true,
        }
    }
}

/// What the fingers are doing together.
#[derive(Debug)]
enum Mode {
    /// Nothing that counts touches.
    Idle,
    /// One finger moves the pointer.
    Pointer,
    /// Two fingers, not yet scrolling or pinching: where they landed,
    /// or where they were when they became two.
    Two([Place; 2]),
    /// Two fingers scroll.
    Scrolling(Scroll),
    /// Two fingers pinch.
    Pinching(Pinch),
    /// Three fingers or more, swiping or not yet.
    Swiping(Swipe),
    /// A gesture ended as fingers lifted: the fingers still down do
    /// nothing until another lands or they all lift, so that lifting a
    /// scroll's fingers one by one does not move the pointer.
    Spent,
}

/// A touchpad's rules, and what its fingers are doing.
#[derive(Debug)]
pub struct Engine {
    surface: Surface,
    settings: Settings,
    touches: Touches,
    palms: Palms,
    taps: Taps,
    motion: Motion,
    mode: Mode,
    /// How many fingers counted at the last frame.
    counted: usize,
    /// The touch that moves the pointer, by its slot, if one does.
    driver: Option<usize>,
    /// The buttons that were down at the last frame, by
    /// [`Frame::buttons`]' bits.
    buttons: u8,
    /// The button each of a clickpad's or a pad's buttons went down as,
    /// by the same bits, while it is down.
    pressed_as: [Option<Act>; 3],
    /// Whether no frame came since the engine let go: the fingers down
    /// in the first were not seen to land.
    afresh: bool,
    /// Scrolling that goes on by itself.
    coast: Option<Coast>,
    /// How fast the last scroll went when its fingers lifted, in
    /// logical pixels a second along each axis, for [`Engine::coast`].
    flung: Option<(u64, (f64, f64))>,
}

impl Engine {
    /// The rules for the touchpad `surface`, as `settings` has them.
    #[must_use]
    pub fn new(surface: Surface, settings: Settings) -> Engine {
        Engine {
            surface,
            settings,
            touches: Touches::default(),
            palms: Palms::new(settings.palm),
            taps: Taps::default(),
            motion: Motion::new(settings.speed),
            mode: Mode::Idle,
            counted: 0,
            driver: None,
            buttons: 0,
            pressed_as: [None; 3],
            afresh: false,
            coast: None,
            flung: None,
        }
    }

    /// The touchpad the engine is for.
    #[must_use]
    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    /// Feels as `settings` has it from here on.
    pub fn set(&mut self, settings: Settings) {
        self.settings = settings;
        self.palms.set_rule(settings.palm);
        self.motion.set_speed(settings.speed);
    }

    /// A key of the laptop's own keyboard went down, or up, at
    /// `time_ns`: a touch that lands just after is a hand that typed.
    pub fn key(&mut self, time_ns: u64, code: u16, pressed: bool) {
        self.palms.key(time_ns, code, pressed);
    }

    /// The laptop's own keyboard let go of its keys without saying so
    /// key by key: events were lost, or the desktop went to the back.
    pub fn keys_let_go(&mut self) {
        self.palms.keys_let_go();
    }

    /// When [`Engine::tick`] is next due, on the monotonic clock: a
    /// tap's release, or the next step of scrolling that goes on by
    /// itself.
    #[must_use]
    pub fn due(&self) -> Option<u64> {
        [self.taps.due(), self.coast.as_ref().map(Coast::due)].into_iter().flatten().min()
    }

    /// It is `now_ns`: what is due by then is added to `acts`.
    pub fn tick(&mut self, now_ns: u64, acts: &mut Vec<Act>) {
        self.taps.tick(now_ns, acts);
        if let Some(coast) = &mut self.coast
            && !coast.tick(now_ns, acts)
        {
            self.coast = None;
        }
    }

    /// Has the last scroll go on by itself from `now_ns`, slowing to a
    /// stop, for a program that makes none of its own: one that hears
    /// no [`Act::ScrollStop`]. A finger that lands ends it.
    pub fn coast(&mut self, now_ns: u64) {
        let Some((stopped_ns, velocity)) = self.flung.take() else { return };
        self.coast = Coast::new(now_ns.max(stopped_ns), velocity);
    }

    /// Everything the touchpad said is forgotten: events were lost, or
    /// the desktop went to the back, and windowd lets go of every
    /// button itself. What lands from here on starts afresh.
    pub fn let_go(&mut self) {
        // What was typed still counts for a touch that lands next.
        let palms = std::mem::replace(&mut self.palms, Palms::new(self.settings.palm));
        *self = Engine { palms, afresh: true, ..Engine::new(self.surface, self.settings) };
    }

    /// The touchpad is heard no more from `time_ns`: it was turned off.
    /// The buttons it holds go up and what its fingers were doing ends,
    /// in `acts`; what lands once it is heard again starts afresh.
    pub fn stop(&mut self, time_ns: u64, acts: &mut Vec<Act>) {
        self.taps.clicked(acts);
        self.release(u8::MAX, acts);
        self.end_mode(time_ns, false, acts);
        self.let_go();
    }

    /// Takes the touchpad's next `frame`: what it comes to is added to
    /// `acts`, the pointer's motion first, so that a button lands where
    /// the same frame moved the pointer to.
    pub fn frame(&mut self, frame: &Frame, acts: &mut Vec<Act>) {
        let time_ns = frame.time_ns;
        self.taps.tick(time_ns, acts);
        self.touches.take(frame, &self.surface);
        // Fingers down when the engine let go were not seen to land:
        // they are no tap.
        let unseen = std::mem::take(&mut self.afresh) && !frame.contacts.is_empty();
        if unseen {
            self.taps.down_unseen();
        }
        // A finger that lands stops the view, as on a phone; the last
        // finger of the scroll lifting a frame late does not.
        if self.touches.all().iter().any(|touch| touch.fresh) {
            (self.coast, self.flung) = (None, None);
        }
        let fingers_before = self.slots_of(Role::Finger, false);
        self.palms.classify(self.touches.all_mut(), &self.surface, time_ns);
        let dropped = fingers_before & !self.slots_of(Role::Finger, true) != 0;
        let counted = self.touches.count(Role::Finger) + self.extra(frame);
        let pressed = frame.buttons & !self.buttons;
        let released = self.buttons & !frame.buttons;
        self.buttons = frame.buttons;
        if self.buttons != 0 || released != 0 {
            self.hold_motion(time_ns, acts);
        } else {
            self.follow(time_ns, counted, acts);
        }
        self.release(released, acts);
        self.press(pressed, frame, acts);
        // A finger that lands as the pad is pressed is the click's.
        let may_tap = self.settings.tap
            && self.palms.taps_allowed(time_ns)
            && frame.buttons == 0
            && released == 0;
        let fingers = Fingers {
            count: counted,
            all_new: counted > 0 && self.touches.count_old() == 0 && !unseen,
            moved: self.touches.moved_far(tap::MOVE_MM),
            dropped,
        };
        self.taps.take(time_ns, fingers, may_tap, &self.settings, acts);
    }

    /// The slots of the touches taken for `role`, by bit: with those
    /// that landed in this frame if `fresh`, else without them.
    fn slots_of(&self, role: Role, fresh: bool) -> u16 {
        let touches = self.touches.all().iter();
        let of = touches.filter(|touch| touch.role == role && (fresh || !touch.fresh));
        of.fold(0, |slots, touch| slots | 1 << touch.slot)
    }

    /// Fingers the touchpad counts beyond those its slots hold: they
    /// stand at the middle of the known ones and count for taps,
    /// clicks and swipes.
    fn extra(&self, frame: &Frame) -> usize {
        let known = frame.contacts.len();
        let counted = self.touches.count(Role::Finger);
        if frame.fingers > self.surface.slots && counted > 0 {
            frame.fingers.saturating_sub(known)
        } else {
            0
        }
    }

    /// The fingers moved while a button is held or was let go this
    /// frame: the touch that moves most moves the pointer, so that a
    /// thumb presses a clickpad while a finger drags. Nothing scrolls
    /// or swipes. Once the button is let go, what the fingers do is
    /// looked at afresh.
    fn hold_motion(&mut self, time_ns: u64, acts: &mut Vec<Act>) {
        self.end_mode(time_ns, false, acts);
        // No count matches, so the first frame with no button held
        // looks at the fingers afresh.
        self.counted = usize::MAX;
        let mover = self.touches.most_moved(self.driver);
        self.drive(time_ns, mover, acts);
    }

    /// The fingers did what a frame says with no button held:
    /// `counted` of them count.
    fn follow(&mut self, time_ns: u64, counted: usize, acts: &mut Vec<Act>) {
        if counted != self.counted {
            self.recount(time_ns, counted, acts);
            self.counted = counted;
        }
        match &mut self.mode {
            Mode::Idle | Mode::Spent => {
                // A finger that landed at a side and came in moves the
                // pointer when nothing else counts.
                let edge = self.touches.single(Role::EdgeInside);
                let driver = if counted == 0 { edge } else { None };
                self.drive(time_ns, driver, acts);
            }
            Mode::Pointer => {
                let driver = self.touches.single(Role::Finger);
                self.drive(time_ns, driver, acts);
            }
            Mode::Two(start) => {
                let at = self.touches.places(Role::Finger);
                if let [first, second] = at[..] {
                    let decided = gesture::two(*start, [first, second], self.surface.semi_mt);
                    self.begin_two(decided, [first, second], acts);
                }
            }
            Mode::Scrolling(scroll) => {
                let middle = Place::middle(self.touches.places(Role::Finger));
                scroll.moved(time_ns, middle, acts);
            }
            Mode::Pinching(pinch) => {
                if let [first, second] = self.touches.places(Role::Finger)[..] {
                    pinch.moved([first, second], acts);
                }
            }
            Mode::Swiping(swipe) => {
                let middle = Place::middle(self.touches.places(Role::Finger));
                swipe.moved(time_ns, middle, acts);
            }
        }
    }

    /// Two undecided fingers were found to scroll or pinch, or not yet.
    fn begin_two(&mut self, decided: Option<Two>, at: [Place; 2], acts: &mut Vec<Act>) {
        match decided {
            Some(Two::Scroll) => {
                let middle = Place::middle(at);
                self.mode = Mode::Scrolling(Scroll::new(&self.settings, middle));
            }
            Some(Two::Pinch) => {
                acts.push(Act::PinchBegin);
                self.mode = Mode::Pinching(Pinch::new(at));
            }
            None => {}
        }
    }

    /// The number of fingers that count went from what it was to
    /// `counted`: what they did ends, and what they do now begins.
    fn recount(&mut self, time_ns: u64, counted: usize, acts: &mut Vec<Act>) {
        let fewer = counted < self.counted;
        // The finger left after two moves the pointer from where it is
        // now, not by all it moved while two were down.
        self.motion.restart();
        let gestured = matches!(self.mode, Mode::Scrolling(_) | Mode::Pinching(_) | Mode::Spent)
            || matches!(&self.mode, Mode::Swiping(swipe) if swipe.recognized());
        self.end_mode(time_ns, fewer, acts);
        let at = self.touches.places(Role::Finger);
        self.mode = match counted {
            0 => Mode::Idle,
            _ if fewer && gestured => Mode::Spent,
            1 => Mode::Pointer,
            2 => match at[..] {
                [first, second] => Mode::Two([first, second]),
                // One known finger and one the touchpad only counts:
                // they scroll together, as the known one moves.
                _ => Mode::Scrolling(Scroll::new(&self.settings, Place::middle(at))),
            },
            _ if self.settings.gestures => {
                Mode::Swiping(Swipe::new(time_ns, counted, Place::middle(at)))
            }
            _ => Mode::Spent,
        };
    }

    /// What the fingers were doing together ends, as fingers `lifted`
    /// or as others landed or a button went down.
    fn end_mode(&mut self, time_ns: u64, lifted: bool, acts: &mut Vec<Act>) {
        match std::mem::replace(&mut self.mode, Mode::Idle) {
            // Only fingers that lifted fling the view: one that landed,
            // or a press, ends the scroll where it is.
            Mode::Scrolling(mut scroll) => {
                scroll.stopped(time_ns, acts);
                self.flung = lifted.then(|| (time_ns, scroll.velocity()));
            }
            Mode::Pinching(_) => acts.push(Act::PinchEnd),
            Mode::Swiping(mut swipe) if lifted => swipe.lifted(time_ns, acts),
            Mode::Swiping(mut swipe) => swipe.cancel(acts),
            Mode::Idle | Mode::Pointer | Mode::Two(_) | Mode::Spent => {}
        }
    }

    /// The touch in slot `driver`, if any, moves the pointer.
    fn drive(&mut self, time_ns: u64, driver: Option<usize>, acts: &mut Vec<Act>) {
        if driver != self.driver {
            self.motion.restart();
            self.driver = driver;
        }
        let Some(at) = driver.and_then(|slot| self.touches.place_of(slot)) else { return };
        if let Some(step) = self.motion.moved(time_ns, at) {
            let raw = (step.mm.0 * motion::COUNTS_PER_MM, step.mm.1 * motion::COUNTS_PER_MM);
            acts.push(Act::Move { dx: step.px.0, dy: step.px.1, raw });
        }
    }

    /// The buttons whose bits `released` names went up: each goes up as
    /// what it went down as.
    fn release(&mut self, released: u8, acts: &mut Vec<Act>) {
        for (bit, pressed_as) in self.pressed_as.iter_mut().enumerate() {
            if released & (1 << bit) == 0 {
                continue;
            }
            match pressed_as.take() {
                Some(Act::Button { code, .. }) => acts.push(Act::Button { code, pressed: false }),
                Some(Act::StickButton { code, .. }) => {
                    acts.push(Act::StickButton { code, pressed: false });
                }
                _ => {}
            }
        }
    }

    /// The buttons whose bits `pressed` names went down. A clickpad's
    /// one button is the button [`click::button`] makes of where the
    /// fingers are; a touchpad's own buttons are themselves. A press
    /// ends a tap that was under way.
    fn press(&mut self, pressed: u8, frame: &Frame, acts: &mut Vec<Act>) {
        if pressed == 0 {
            return;
        }
        self.taps.clicked(acts);
        for (bit, code) in BUTTON_CODES.into_iter().enumerate() {
            if pressed & (1 << bit) == 0 {
                continue;
            }
            let as_act = if self.surface.clickpad || self.surface.top_buttons {
                let pressing = click::Pressing { extra: self.extra(frame), code };
                click::button(&self.surface, self.settings.click, &self.touches, pressing)
            } else {
                Act::Button { code, pressed: true }
            };
            self.pressed_as[bit] = Some(as_act);
            acts.push(as_act);
        }
    }
}
