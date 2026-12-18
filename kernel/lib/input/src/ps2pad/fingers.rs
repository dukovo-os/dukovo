// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A PS/2 pad's fingers as Linux's type B multi-touch events, the codes a
//! Precision Touchpad reports (ADR 1131).
//!
//! Each protocol decodes its packets into a [`Frame`]: the finger in each
//! slot, how many fingers are down, and the buttons. A [`Reporter`] turns
//! each frame into what changed since the last: ABS_MT_SLOT when the slot
//! changes, ABS_MT_TRACKING_ID (a new number when a finger lands, -1 when
//! it lifts) and the finger's values, then BTN_TOUCH, BTN_TOOL_FINGER to
//! BTN_TOOL_QUINTTAP for the fingers down, ABS_X and ABS_Y for the one
//! down longest, and the buttons. A pad that counts more fingers than it
//! has slots says so only by BTN_TOOL_*, as on Linux.

use radix_abi::input::{
    ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_PRESSURE, ABS_MT_SLOT, ABS_MT_TOOL_TYPE,
    ABS_MT_TOUCH_MAJOR, ABS_MT_TRACKING_ID, ABS_PRESSURE, ABS_X, ABS_Y, BTN_0, BTN_LEFT,
    BTN_MIDDLE, BTN_RIGHT, BTN_TOOL_DOUBLETAP, BTN_TOOL_FINGER, BTN_TOOL_QUADTAP,
    BTN_TOOL_QUINTTAP, BTN_TOOL_TRIPLETAP, BTN_TOUCH, BUS_I8042, INPUT_PROP_POINTER,
    MT_TOOL_FINGER, MT_TOOL_PALM,
};

use crate::device::{About, Axis};
use crate::event::Said;

/// The most fingers a PS/2 pad tells apart, each in a slot: Elantech
/// version 4's five.
pub const SLOTS: usize = 5;

/// The buttons of [`Frame::buttons`], a bit each: left, right, middle,
/// then the extra buttons a Synaptics pad counts, BTN_0 upward.
pub const BUTTONS: [u16; 11] = [
    BTN_LEFT,
    BTN_RIGHT,
    BTN_MIDDLE,
    BTN_0,
    BTN_0 + 1,
    BTN_0 + 2,
    BTN_0 + 3,
    BTN_0 + 4,
    BTN_0 + 5,
    BTN_0 + 6,
    BTN_0 + 7,
];
/// The bit of [`Frame::buttons`] for the left button.
pub const LEFT: u16 = 1 << 0;
/// The right button's.
pub const RIGHT: u16 = 1 << 1;
/// The middle button's.
pub const MIDDLE: u16 = 1 << 2;
/// Where the extra buttons start in [`Frame::buttons`].
pub const EXTRA_SHIFT: u32 = 3;

/// BTN_TOOL_* for each count of fingers down, QUINTTAP for five or more.
const TOOLS: [u16; 5] =
    [BTN_TOOL_FINGER, BTN_TOOL_DOUBLETAP, BTN_TOOL_TRIPLETAP, BTN_TOOL_QUADTAP, BTN_TOOL_QUINTTAP];
/// The most a tracking ID is; the next after it is 0.
const TRACKING_MAX: i32 = 0xffff;

/// The most one frame says: a slot's seven values in each slot, BTN_TOUCH,
/// a BTN_TOOL_* let go and one pressed, ABS_X, ABS_Y and ABS_PRESSURE,
/// and every button.
pub const SAID_MAX: usize = SLOTS * 7 + 1 + 2 + 3 + BUTTONS.len();

/// One frame's events for the hub.
#[derive(Clone, Copy, Debug)]
pub struct Saids {
    said: [Said; SAID_MAX],
    len: usize,
}

impl Saids {
    /// None yet.
    pub const fn new() -> Saids {
        Saids { said: [Said::key(0, false); SAID_MAX], len: 0 }
    }

    /// Adds `said`. A frame never says more than [`SAID_MAX`] events.
    pub fn push(&mut self, said: Said) {
        self.said[self.len] = said;
        self.len += 1;
    }

    /// The events, in order.
    pub fn as_slice(&self) -> &[Said] {
        &self.said[..self.len]
    }

    /// Forgets them.
    pub fn clear(&mut self) {
        self.len = 0;
    }
}

impl Default for Saids {
    fn default() -> Saids {
        Saids::new()
    }
}

/// A finger as a packet places it, in the pad's units, Y counting down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Touch {
    /// ABS_MT_POSITION_X.
    pub x: i32,
    /// ABS_MT_POSITION_Y.
    pub y: i32,
    /// ABS_MT_PRESSURE, where the pad says it.
    pub pressure: i32,
    /// ABS_MT_TOUCH_MAJOR, where the pad says it.
    pub major: i32,
    /// The pad takes it for a palm: MT_TOOL_PALM.
    pub palm: bool,
}

/// Everything on a pad after a packet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The finger in each slot.
    pub touches: [Option<Touch>; SLOTS],
    /// How many fingers are down that are not palms, those beyond the
    /// slots too.
    pub fingers: u8,
    /// The buttons down, as [`BUTTONS`].
    pub buttons: u16,
}

/// What a pad says of itself, for [`about`] and its [`Reporter`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Shape {
    /// The least and the most X says.
    pub x: (i32, i32),
    /// The least and the most Y says.
    pub y: (i32, i32),
    /// Units in a millimeter of X and of Y.
    pub resolution: (i32, i32),
    /// The most ABS_MT_PRESSURE says, or 0 for a pad that does not say
    /// it.
    pub pressure_max: i32,
    /// The most ABS_MT_TOUCH_MAJOR says, or 0.
    pub major_max: i32,
    /// Whether the pad calls some fingers palms.
    pub palms: bool,
    /// How many fingers it places, each in a slot.
    pub slots: u8,
    /// The most fingers it counts: BTN_TOOL_* up to this many.
    pub fingers: u8,
    /// The buttons it has, as [`Frame::buttons`].
    pub buttons: u16,
    /// A bit for each INPUT_PROP_* besides INPUT_PROP_POINTER.
    pub props: u32,
}

/// What the hub is told of a pad named `name` at `place` shaped `shape`.
pub fn about(name: &str, place: &str, shape: &Shape) -> About {
    let mut about = About::new(BUS_I8042, name, place);
    about.keys.set(BTN_TOUCH, true);
    for &tool in &TOOLS[..usize::from(shape.fingers).min(TOOLS.len())] {
        about.keys.set(tool, true);
    }
    for (bit, &button) in BUTTONS.iter().enumerate() {
        if shape.buttons & (1 << bit) != 0 {
            about.keys.set(button, true);
        }
    }
    let axis = |code, min, max, resolution| Axis { code, min, max, resolution, ..Axis::default() };
    let ((x_min, x_max), (y_min, y_max)) = (shape.x, shape.y);
    let (x_resolution, y_resolution) = shape.resolution;
    let mut axes = [
        Some(axis(ABS_X, x_min, x_max, x_resolution)),
        Some(axis(ABS_Y, y_min, y_max, y_resolution)),
        Some(axis(ABS_MT_SLOT, 0, i32::from(shape.slots) - 1, 0)),
        Some(axis(ABS_MT_POSITION_X, x_min, x_max, x_resolution)),
        Some(axis(ABS_MT_POSITION_Y, y_min, y_max, y_resolution)),
        Some(axis(ABS_MT_TRACKING_ID, 0, TRACKING_MAX, 0)),
        (shape.pressure_max > 0).then(|| axis(ABS_PRESSURE, 0, shape.pressure_max, 0)),
        (shape.pressure_max > 0).then(|| axis(ABS_MT_PRESSURE, 0, shape.pressure_max, 0)),
        (shape.major_max > 0).then(|| axis(ABS_MT_TOUCH_MAJOR, 0, shape.major_max, 0)),
        shape.palms.then(|| axis(ABS_MT_TOOL_TYPE, MT_TOOL_FINGER, MT_TOOL_PALM, 0)),
    ];
    for axis in axes.iter_mut().filter_map(Option::take) {
        // Ten axes, and a device has room for more.
        about.add_axis(axis);
    }
    about.props.set(INPUT_PROP_POINTER, true);
    for prop in (0..32).filter(|prop| shape.props & (1 << prop) != 0) {
        about.props.set(prop, true);
    }
    about.slots = shape.slots;
    about
}

/// An ABS_MT_* code, whether the pad says it, and where a touch holds it.
type Value = (u16, bool, fn(&Touch) -> i32);

/// Turns a pad's frames into the events of what changed.
#[derive(Clone, Copy, Debug)]
pub struct Reporter {
    slots: usize,
    has_pressure: bool,
    has_major: bool,
    has_palms: bool,
    /// The last frame written.
    sent: Frame,
    /// Each slot's ABS_MT_TRACKING_ID, and when its finger landed, in the
    /// order fingers land.
    tracking: [i32; SLOTS],
    landed: [u32; SLOTS],
    landings: u32,
    next_tracking: i32,
    /// The slot the last ABS_MT_SLOT named; none at first, as a device
    /// that a pad probed again keeps has the slot its last frames chose.
    selected: Option<usize>,
    /// ABS_X, ABS_Y and ABS_PRESSURE as last said.
    pointer: [i32; 3],
}

impl Reporter {
    /// The reporter of a pad shaped `shape`, with nothing down.
    pub fn new(shape: &Shape) -> Reporter {
        Reporter {
            slots: usize::from(shape.slots).min(SLOTS),
            has_pressure: shape.pressure_max > 0,
            has_major: shape.major_max > 0,
            has_palms: shape.palms,
            sent: Frame::default(),
            tracking: [-1; SLOTS],
            landed: [0; SLOTS],
            landings: 0,
            next_tracking: 0,
            selected: None,
            pointer: [0; 3],
        }
    }

    /// The frame last written.
    pub fn sent(&self) -> &Frame {
        &self.sent
    }

    /// Writes to `out` what changed from the last frame to `frame`.
    pub fn write(&mut self, frame: &Frame, out: &mut Saids) {
        for slot in 0..self.slots {
            match (self.sent.touches[slot], frame.touches[slot]) {
                (None, None) => {}
                (Some(_), None) => self.lift(slot, out),
                (None, Some(touch)) => {
                    self.land(slot, out);
                    self.values(slot, None, &touch, out);
                }
                (Some(was), Some(touch)) => self.values(slot, Some(&was), &touch, out),
            }
        }
        self.point(frame, out);
        for (bit, &button) in BUTTONS.iter().enumerate() {
            let (was, is) = (self.sent.buttons & (1 << bit), frame.buttons & (1 << bit));
            if was != is {
                out.push(Said::key(button, is != 0));
            }
        }
        self.sent = *frame;
    }

    /// Names `slot` for the ABS_MT_* events after it, if the last
    /// ABS_MT_SLOT named another.
    fn select(&mut self, slot: usize, out: &mut Saids) {
        if self.selected != Some(slot) {
            self.selected = Some(slot);
            // At most SLOTS.
            out.push(Said::at(ABS_MT_SLOT, slot as i32));
        }
    }

    fn land(&mut self, slot: usize, out: &mut Saids) {
        self.landings = self.landings.wrapping_add(1);
        self.landed[slot] = self.landings;
        self.tracking[slot] = self.next_tracking;
        self.next_tracking =
            if self.next_tracking == TRACKING_MAX { 0 } else { self.next_tracking + 1 };
        self.select(slot, out);
        out.push(Said::at(ABS_MT_TRACKING_ID, self.tracking[slot]));
    }

    fn lift(&mut self, slot: usize, out: &mut Saids) {
        self.tracking[slot] = -1;
        self.select(slot, out);
        out.push(Said::at(ABS_MT_TRACKING_ID, -1));
    }

    /// Says the values of the finger in `slot` that differ from `was`;
    /// every one for a finger that just landed.
    fn values(&mut self, slot: usize, was: Option<&Touch>, touch: &Touch, out: &mut Saids) {
        let tool = |touch: &Touch| if touch.palm { MT_TOOL_PALM } else { MT_TOOL_FINGER };
        let values: [Value; 5] = [
            (ABS_MT_POSITION_X, true, |t: &Touch| t.x),
            (ABS_MT_POSITION_Y, true, |t: &Touch| t.y),
            (ABS_MT_PRESSURE, self.has_pressure, |t: &Touch| t.pressure),
            (ABS_MT_TOUCH_MAJOR, self.has_major, |t: &Touch| t.major),
            (ABS_MT_TOOL_TYPE, self.has_palms, tool),
        ];
        for (code, has, value) in values {
            let now = value(touch);
            if has && was.is_none_or(|was| value(was) != now) {
                self.select(slot, out);
                out.push(Said::at(code, now));
            }
        }
    }

    /// Says BTN_TOUCH and BTN_TOOL_* for the fingers down, then ABS_X,
    /// ABS_Y and ABS_PRESSURE for the one down longest that is not a palm.
    fn point(&mut self, frame: &Frame, out: &mut Saids) {
        let (was, is) = (self.sent.fingers, frame.fingers);
        if (was > 0) != (is > 0) {
            out.push(Said::key(BTN_TOUCH, is > 0));
        }
        let tool = |fingers: u8| TOOLS.get(usize::from(fingers).checked_sub(1)?.min(4)).copied();
        if tool(was) != tool(is) {
            if let Some(code) = tool(was) {
                out.push(Said::key(code, false));
            }
            if let Some(code) = tool(is) {
                out.push(Said::key(code, true));
            }
        }
        let first = (0..self.slots)
            .filter_map(|slot| Some((slot, frame.touches[slot]?)))
            .filter(|(_, touch)| !touch.palm)
            .max_by_key(|&(slot, _)| self.landings.wrapping_sub(self.landed[slot]));
        let Some((_, touch)) = first else { return };
        let codes = [(ABS_X, touch.x, true), (ABS_Y, touch.y, true)];
        let pressure = [(ABS_PRESSURE, touch.pressure, self.has_pressure)];
        for (at, (code, value, has)) in codes.into_iter().chain(pressure).enumerate() {
            if has && self.pointer[at] != value {
                self.pointer[at] = value;
                out.push(Said::at(code, value));
            }
        }
    }
}

/// Puts `points`, the fingers of a pad that tells two apart without
/// naming them, into the two slots so that each stays in the slot it was
/// in: the order that keeps more slots filled, and of those the one whose
/// fingers moved the least from `was`.
pub fn place_two(was: &[Option<Touch>; SLOTS], points: [Option<Touch>; 2]) -> [Option<Touch>; 2] {
    let distance = |a: &Touch, b: &Touch| {
        let (dx, dy) = (i64::from(a.x - b.x), i64::from(a.y - b.y));
        dx * dx + dy * dy
    };
    let score = |order: &[Option<Touch>; 2]| {
        let kept = (0..2).filter(|&slot| was[slot].is_some() && order[slot].is_some()).count();
        let moved: i64 = (0..2)
            .filter_map(|slot| Some(distance(was[slot].as_ref()?, order[slot].as_ref()?)))
            .sum();
        (core::cmp::Reverse(kept), moved)
    };
    let [first, second] = points;
    let (straight, crossed) = ([first, second], [second, first]);
    if score(&crossed) < score(&straight) { crossed } else { straight }
}
