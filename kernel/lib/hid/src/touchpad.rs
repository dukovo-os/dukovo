// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Precision Touchpads (ADR 1131): where a touchpad's fingers are in its
//! reports, how to turn it on, and its reports as Linux's type B
//! multi-touch events.
//!
//! A touchpad is a Touch Pad application collection (Digitizers 0x05)
//! with finger collections (0x22), each with a Tip Switch and an X and a
//! Y, as Microsoft's *Windows Precision Touchpad* collections describe
//! one. It is a mouse until its Input Mode feature is set to 3
//! ([`Pad::set_on`]); then it reports its fingers.
//!
//! - [`Pad::find`] finds the touchpad in a [`Layout`]: where each
//!   finger's values are, the contact count, the buttons, and the
//!   features that say how many fingers it tells apart and whether its
//!   button is under its surface.
//! - [`Touchpad`] turns its reports into events ([`Event`]), a frame at a
//!   time, each ended by SYN_REPORT: ABS_MT_SLOT, ABS_MT_TRACKING_ID and
//!   the other ABS_MT_* values of each finger, then BTN_TOUCH and
//!   BTN_TOOL_FINGER to BTN_TOOL_QUINTTAP for the fingers that are not
//!   palms, ABS_X and ABS_Y for the one down longest, and the buttons.
//!
//! In hybrid reporting a frame of more fingers than one report holds
//! comes in several: the first says how many fingers there are and which
//! buttons are down, the others say a count of 0 and buttons to be
//! ignored. The frame ends when as many fingers as counted have come, or
//! when a report with a count begins the next. A contact the frame did
//! not report is lifted, and if no report comes for
//! [`RELEASE_AFTER_NS`] while fingers are down, every one is
//! ([`Touchpad::expire`]): a lost lift never leaves a finger down. Scan
//! Time is not read.

use radix_abi::input::{
    ABS_MT_ORIENTATION, ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_PRESSURE, ABS_MT_SLOT,
    ABS_MT_TOOL_TYPE, ABS_MT_TOUCH_MAJOR, ABS_MT_TOUCH_MINOR, ABS_MT_TRACKING_ID, ABS_PRESSURE,
    ABS_X, ABS_Y, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, BTN_TOOL_DOUBLETAP, BTN_TOOL_FINGER,
    BTN_TOOL_QUADTAP, BTN_TOOL_QUINTTAP, BTN_TOOL_TRIPLETAP, BTN_TOUCH, EV_ABS, EV_KEY, EV_SYN,
    INPUT_PROP_BUTTONPAD, INPUT_PROP_POINTER, INPUT_SLOTS_MAX, MT_TOOL_FINGER, MT_TOOL_PALM,
    SYN_REPORT,
};

use super::{Field, Layout, Usage, kind, page, put, usage, value};
use core::alloc::Allocator;

#[cfg(test)]
mod tests;

/// The usages of a touchpad (HID Usage Tables 1.5, chapter 16; and the
/// vendor blob of Microsoft's *Windows Precision Touchpad* collections).
pub mod usages {
    use super::Usage;

    /// A finger's collection.
    pub const FINGER: Usage = 0x000d_0022;
    /// How hard a finger presses.
    pub const TIP_PRESSURE: Usage = 0x000d_0030;
    /// The angle of a finger's long side.
    pub const AZIMUTH: Usage = 0x000d_003f;
    /// Whether a finger touches.
    pub const TIP_SWITCH: Usage = 0x000d_0042;
    /// Whether a touch is a finger: 0 for a palm.
    pub const CONFIDENCE: Usage = 0x000d_0047;
    /// How wide a touch is.
    pub const WIDTH: Usage = 0x000d_0048;
    /// How tall.
    pub const HEIGHT: Usage = 0x000d_0049;
    /// A contact's number, the same from landing to lifting.
    pub const CONTACT_ID: Usage = 0x000d_0051;
    /// The feature that says what the device reports: 0 a mouse, 3 a
    /// touchpad.
    pub const INPUT_MODE: Usage = 0x000d_0052;
    /// How many fingers a report or a frame holds.
    pub const CONTACT_COUNT: Usage = 0x000d_0054;
    /// The feature that says how many fingers it tells apart.
    pub const CONTACT_COUNT_MAXIMUM: Usage = 0x000d_0055;
    /// The feature that turns its surface's reports on.
    pub const SURFACE_SWITCH: Usage = 0x000d_0057;
    /// The feature that turns its buttons' reports on.
    pub const BUTTON_SWITCH: Usage = 0x000d_0058;
    /// The feature that says what its button is: 0 the surface itself (a
    /// clickpad), 1 a pressure pad, 2 buttons of their own.
    pub const BUTTON_TYPE: Usage = 0x000d_0059;
    /// The vendor's certification blob, 256 bytes.
    pub const CERTIFICATION_BLOB: Usage = 0xff00_00c5;
}

/// The most slots a touchpad has, and the most finger collections read.
pub const SLOTS_MAX: usize = INPUT_SLOTS_MAX as usize;
/// How long a touchpad may say nothing while fingers are down before they
/// are all lifted.
pub const RELEASE_AFTER_NS: u64 = 100_000_000;
/// Input Mode's value for a touchpad.
const MODE_TOUCHPAD: u32 = 3;
/// The buttons a touchpad has, by Button page usage from 1.
const BUTTONS: [u16; 3] = [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE];
/// The most a tracking ID is; the next after it is 0.
const TRACKING_MAX: i32 = 0xffff;

/// One event of a frame: a kind (an EV_*), a code and a value, as
/// radix-input(2)'s events have them. EV_SYN's SYN_REPORT ends a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// An EV_*.
    pub kind: u16,
    /// An ABS_*, a BTN_*, or SYN_REPORT.
    pub code: u16,
    /// What it is now.
    pub value: i32,
}

/// Where a value is in a report: its offset in bits from the start of
/// the report's data, after the ID, and its size; size 0 for a value the
/// touchpad does not have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    offset: u16,
    size: u8,
    signed: bool,
}

impl Place {
    fn of(field: &Field, index: u32) -> Place {
        Place {
            offset: (field.offset + index * u32::from(field.size)) as u16,
            size: field.size,
            signed: field.logical_min < 0,
        }
    }

    fn is_there(self) -> bool {
        self.size != 0
    }

    fn read(self, data: &[u8]) -> Option<i32> {
        if !self.is_there() {
            return None;
        }
        value(data, self.offset.into(), self.size, self.signed)
    }
}

/// What a value's field says of its range, for the axis it becomes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Range {
    min: i32,
    max: i32,
    /// Units in a millimeter, or 0.
    resolution: i32,
}

impl Range {
    fn of(field: &Field) -> Range {
        Range { min: field.logical_min, max: field.logical_max, resolution: resolution(field) }
    }
}

/// Units in a millimeter of `field`, from its logical and physical
/// extents, its unit and its unit exponent (HID 1.11, 6.2.2.7): 0 for a
/// unit that is not a length in centimeters (0x11) or inches (0x13).
fn resolution(field: &Field) -> i32 {
    // Tenths of a millimeter in the unit.
    let tenths: i128 = match field.unit {
        0x11 => 100,
        0x13 => 254,
        _ => return 0,
    };
    let logical = i128::from(field.logical_max) - i128::from(field.logical_min);
    let physical = i128::from(field.physical_max) - i128::from(field.physical_min);
    if logical <= 0 || physical <= 0 {
        return 0;
    }
    // logical units over physical * 10^exponent units of tenths / 10 mm.
    let exponent = i32::from(field.unit_exponent).clamp(-20, 20);
    let (mut over, mut under) = (logical * 10, physical * tenths);
    if exponent < 0 {
        over *= 10i128.pow(exponent.unsigned_abs());
    } else {
        under *= 10i128.pow(exponent.unsigned_abs());
    }
    i32::try_from((over + under / 2) / under).unwrap_or(i32::MAX)
}

/// The values of one finger collection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Finger {
    tip: Place,
    confidence: Place,
    contact: Place,
    /// X, Y, Tip Pressure, Width, Height and Azimuth, as [`VALUES`].
    values: [Place; VALUE_COUNT],
}

/// How many values of a finger become ABS_MT_* axes.
const VALUE_COUNT: usize = 6;
/// The usage of each value of a finger, and the axis it becomes.
const VALUES: [(Usage, u16); VALUE_COUNT] = [
    (usage::X, ABS_MT_POSITION_X),
    (usage::Y, ABS_MT_POSITION_Y),
    (usages::TIP_PRESSURE, ABS_MT_PRESSURE),
    (usages::WIDTH, ABS_MT_TOUCH_MAJOR),
    (usages::HEIGHT, ABS_MT_TOUCH_MINOR),
    (usages::AZIMUTH, ABS_MT_ORIENTATION),
];
const X: usize = 0;
const Y: usize = 1;
const PRESSURE: usize = 2;
const WIDTH: usize = 3;
const HEIGHT: usize = 4;
const AZIMUTH: usize = 5;

/// A Feature value: its report, and where it is in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Feature {
    report: u8,
    place: Place,
    /// The most it may be.
    max: i32,
}

/// The features a touchpad is read and turned on by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Features {
    contacts: Option<Feature>,
    button_type: Option<Feature>,
    input_mode: Option<Feature>,
    surface: Option<Feature>,
    buttons: Option<Feature>,
    blob: Option<u8>,
}

/// Where a touchpad's values are, in its reports and its features.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pad {
    /// The Input report its fingers are in, and its bytes without the ID.
    report: u8,
    len: usize,
    numbered: bool,
    fingers: [Finger; SLOTS_MAX],
    finger_count: usize,
    count: Place,
    buttons: [Place; BUTTONS.len()],
    /// The range of each of a finger's values, from the first finger
    /// that has it.
    ranges: [Option<Range>; VALUE_COUNT],
    features: Features,
    /// What its Contact Count Maximum and Button Type features said, once
    /// read.
    contacts_read: Option<i32>,
    button_type_read: Option<i32>,
}

/// Where in `layout`'s collections the collection `inner` is: the finger
/// collection it is in (or is), and the application.
fn placed<A: Allocator + Clone>(layout: &Layout<A>, inner: Option<u8>) -> (Option<u8>, Option<u8>) {
    let (mut finger, mut at) = (None, inner);
    while let Some(index) = at {
        let Some(collection) = layout.collections().get(usize::from(index)) else { break };
        if collection.usage == usages::FINGER && finger.is_none() {
            finger = Some(index);
        }
        if collection.parent.is_none() {
            return (finger, Some(index));
        }
        at = collection.parent;
    }
    (finger, None)
}

impl Pad {
    /// The touchpad of `layout`: its first Touch Pad application, with
    /// the finger collections in it that have a Tip Switch, an X and a Y
    /// in the report of the first. `None` if it has none.
    pub fn find<A: Allocator + Clone>(layout: &Layout<A>) -> Option<Pad> {
        let collections = layout.collections();
        let application = collections.iter().position(|collection| {
            collection.usage == usage::TOUCH_PAD
                && collection.kind == kind::APPLICATION
                && collection.parent.is_none()
        })?;
        let mut pad = Pad {
            report: 0,
            len: 0,
            numbered: layout.numbered(),
            fingers: [Finger::default(); SLOTS_MAX],
            finger_count: 0,
            count: Place::default(),
            buttons: [Place::default(); BUTTONS.len()],
            ranges: [None; VALUE_COUNT],
            features: Features::default(),
            contacts_read: None,
            button_type_read: None,
        };
        let application = u8::try_from(application).ok();
        let report = layout.fields().iter().find_map(|field| {
            let (finger, app) = placed(layout, field.collection());
            (finger.is_some() && app == application).then_some(field.report)
        })?;
        // Which finger collection each finger is, in the order they come.
        let mut finger_of = [u8::MAX; SLOTS_MAX];
        for field in layout.fields() {
            let (finger, app) = placed(layout, field.collection());
            if app != application || field.report != report {
                continue;
            }
            for index in 0..u32::from(field.count) {
                let Some(usage) = layout.usage(field, index) else { break };
                let place = Place::of(field, index);
                match finger {
                    Some(collection) => {
                        let at = match finger_of.iter().position(|&c| c == collection) {
                            Some(at) => at,
                            None if pad.finger_count < SLOTS_MAX => {
                                finger_of[pad.finger_count] = collection;
                                pad.finger_count += 1;
                                pad.finger_count - 1
                            }
                            None => continue,
                        };
                        pad.place_finger(at, usage, place, field);
                    }
                    None => pad.place_top(usage, place),
                }
            }
        }
        pad.keep_whole_fingers();
        if pad.finger_count == 0 {
            return None;
        }
        pad.report = report;
        pad.len = layout.input_len(pad.report);
        pad.find_features(layout);
        Some(pad)
    }

    /// Notes that `usage` of the finger `at` is at `place` of `field`.
    fn place_finger(&mut self, at: usize, usage: Usage, place: Place, field: &Field) {
        let finger = &mut self.fingers[at];
        match usage {
            usages::TIP_SWITCH => finger.tip = place,
            usages::CONFIDENCE => finger.confidence = place,
            usages::CONTACT_ID => finger.contact = place,
            _ => {
                let Some(value) = VALUES.iter().position(|&(of, _)| of == usage) else { return };
                finger.values[value] = place;
                self.ranges[value].get_or_insert(Range::of(field));
            }
        }
    }

    /// Notes that `usage`, outside the fingers, is at `place`.
    fn place_top(&mut self, usage: Usage, place: Place) {
        if usage == usages::CONTACT_COUNT {
            self.count = place;
        } else if usage >> 16 == u32::from(page::BUTTON)
            && let Some(button) = self.buttons.get_mut((usage & 0xffff).wrapping_sub(1) as usize)
        {
            *button = place;
        }
    }

    /// Drops the finger collections without a Tip Switch, an X or a Y.
    fn keep_whole_fingers(&mut self) {
        let whole =
            |f: &Finger| f.tip.is_there() && f.values[X].is_there() && f.values[Y].is_there();
        let mut kept = 0;
        for at in 0..self.finger_count {
            if whole(&self.fingers[at]) {
                self.fingers[kept] = self.fingers[at];
                kept += 1;
            }
        }
        self.finger_count = kept;
    }

    /// Finds the features that say what it is and turn it on, each the
    /// first of its usage.
    fn find_features<A: Allocator + Clone>(&mut self, layout: &Layout<A>) {
        let found = &mut self.features;
        for field in layout.features() {
            for index in 0..u32::from(field.count) {
                let Some(usage) = layout.usage(field, index) else { break };
                let feature = Feature {
                    report: field.report,
                    place: Place::of(field, index),
                    max: field.logical_max,
                };
                let slot = match usage {
                    usages::CONTACT_COUNT_MAXIMUM => &mut found.contacts,
                    usages::BUTTON_TYPE => &mut found.button_type,
                    usages::INPUT_MODE => &mut found.input_mode,
                    usages::SURFACE_SWITCH => &mut found.surface,
                    usages::BUTTON_SWITCH => &mut found.buttons,
                    usages::CERTIFICATION_BLOB => {
                        found.blob.get_or_insert(field.report);
                        continue;
                    }
                    _ => continue,
                };
                slot.get_or_insert(feature);
            }
        }
    }

    /// The Input report its fingers come in.
    pub fn report(&self) -> u8 {
        self.report
    }

    /// The Feature report that holds the vendor's certification blob, if
    /// it has one: read once before it is turned on, as Linux does, since
    /// some touchpads wait for it.
    pub fn blob_report(&self) -> Option<u8> {
        self.features.blob
    }

    /// The Feature reports to read for what it is, each once: where its
    /// Contact Count Maximum and its Button Type are. A driver gives each
    /// to [`Pad::capabilities`].
    pub fn capability_reports(&self) -> [Option<u8>; 2] {
        let contacts = self.features.contacts.map(|f| f.report);
        let button_type =
            self.features.button_type.map(|f| f.report).filter(|&r| Some(r) != contacts);
        [contacts, button_type]
    }

    /// Takes what the Feature report `id`, without its ID, says of what
    /// it is.
    pub fn capabilities(&mut self, id: u8, data: &[u8]) {
        let read = |feature: Option<Feature>| {
            feature.filter(|f| f.report == id).and_then(|f| f.place.read(data))
        };
        if let Some(contacts) = read(self.features.contacts) {
            self.contacts_read = Some(contacts);
        }
        if let Some(button_type) = read(self.features.button_type) {
            self.button_type_read = Some(button_type);
        }
    }

    /// The Feature reports that turn it on, each once: its Input Mode's
    /// first, then its switches'. None if it has no Input Mode: it stays
    /// a mouse. A driver asks the device for each, has [`Pad::set_on`]
    /// change it and sends it back.
    pub fn on_reports(&self) -> [Option<u8>; 3] {
        let Some(mode) = self.features.input_mode else { return [None; 3] };
        let surface = self.features.surface.map(|f| f.report).filter(|&r| r != mode.report);
        let buttons = self
            .features
            .buttons
            .map(|f| f.report)
            .filter(|&r| r != mode.report && Some(r) != surface);
        [Some(mode.report), surface, buttons]
    }

    /// Sets the Input Mode in the Feature report `id` to a touchpad's,
    /// and its surface and button switches to on, in `data`: the report
    /// as the device gave it, without its ID. Its other values stay as
    /// they are. Returns false, with nothing changed, if the report has
    /// none of them or `data` is too short for one.
    pub fn set_on(&self, id: u8, data: &mut [u8]) -> bool {
        let features = &self.features;
        let here =
            [(features.input_mode, MODE_TOUCHPAD), (features.surface, 1), (features.buttons, 1)]
                .map(|(feature, value)| {
                    feature.filter(|f| f.report == id).map(|f| (f.place, value))
                });
        let fits =
            |place: &Place| usize::from(place.offset) + usize::from(place.size) <= data.len() * 8;
        let mut here = here.into_iter().flatten().peekable();
        if here.peek().is_none() || !here.clone().all(|(place, _)| fits(&place)) {
            return false;
        }
        for (place, value) in here {
            put(data, place.offset.into(), place.size, value);
        }
        true
    }

    /// How many fingers it tells apart: what its Contact Count Maximum
    /// said, else the most that feature may say, else how many finger
    /// collections it has; [`SLOTS_MAX`] at most.
    fn slots(&self) -> u8 {
        let feature = self.features.contacts.map(|f| f.max);
        let said = [self.contacts_read, feature].into_iter().flatten().find(|&n| n > 0);
        let slots = said.map_or(self.finger_count, |n| usize::try_from(n).unwrap_or(SLOTS_MAX));
        slots.clamp(1, SLOTS_MAX) as u8
    }

    /// How many buttons it has: 1 for BTN_LEFT, 2 also BTN_RIGHT, 3 also
    /// BTN_MIDDLE.
    fn button_count(&self) -> usize {
        self.buttons.iter().rposition(|b| b.is_there()).map_or(0, |last| last + 1)
    }

    /// The range of the axis that value `value` of [`VALUES`] becomes, as
    /// [`Pad::shape`] makes it: the major and minor sides each have both
    /// sides' range, and ABS_MT_ORIENTATION is a quarter turn either way,
    /// as Linux declares it (a contact upside down goes past it), or 0
    /// and 1, wider or not, for a touchpad without Azimuth.
    fn shaped(&self, value: usize) -> Option<Range> {
        let [.., width, height, azimuth] = self.ranges;
        match (value, width.zip(height), azimuth) {
            (WIDTH | HEIGHT, Some((width, height)), _) => Some(Range {
                min: width.min.min(height.min),
                max: width.max.max(height.max),
                resolution: self.ranges[value]?.resolution,
            }),
            (AZIMUTH, _, Some(turn)) => {
                Some(Range { min: -(turn.max / 4), max: turn.max / 4, resolution: 0 })
            }
            (AZIMUTH, Some(_), None) => Some(Range { min: 0, max: 1, resolution: 0 }),
            _ => self.ranges[value],
        }
    }

    /// Turns a finger's Width, Height and Azimuth into ABS_MT_TOUCH_MAJOR,
    /// ABS_MT_TOUCH_MINOR and ABS_MT_ORIENTATION as Linux does, so that a
    /// program ported from it reads them unchanged: the longer side is the
    /// major one, and Azimuth, counterclockwise from 0 to a whole turn,
    /// becomes clockwise from half a turn back to half a turn on; without
    /// Azimuth the orientation is 1 for a contact wider than it is tall.
    fn shape(&self, values: &mut [Option<i32>; VALUE_COUNT]) {
        if let (Some(azimuth), Some(turn)) = (values[AZIMUTH], self.ranges[AZIMUTH]) {
            let half = turn.max / 2;
            values[AZIMUTH] = Some(if azimuth > half { turn.max - azimuth } else { -azimuth });
        }
        if let (Some(width), Some(height)) = (values[WIDTH], values[HEIGHT]) {
            values[WIDTH] = Some(width.max(height));
            values[HEIGHT] = Some(width.min(height));
            if self.ranges[AZIMUTH].is_none() {
                values[AZIMUTH] = Some(i32::from(width > height));
            }
        }
    }

    /// What it says of itself as an input device.
    pub fn surface(&self) -> Surface {
        let slots = self.slots();
        let mut surface = Surface { slots, ..Surface::default() };
        let mut key = |code| {
            surface.keys[surface.key_count] = code;
            surface.key_count += 1;
        };
        key(BTN_TOUCH);
        for (fingers, code) in TOOLS {
            if fingers <= usize::from(slots) {
                key(code);
            }
        }
        for &code in &BUTTONS[..self.button_count()] {
            key(code);
        }
        let mut axis = |code, range: Range| {
            surface.axes[surface.axis_count] =
                Axis { code, min: range.min, max: range.max, resolution: range.resolution };
            surface.axis_count += 1;
        };
        let [x, y, pressure, ..] = self.ranges;
        // Every finger kept has an X and a Y.
        axis(ABS_X, x.unwrap_or_default());
        axis(ABS_Y, y.unwrap_or_default());
        if let Some(pressure) = pressure {
            axis(ABS_PRESSURE, pressure);
        }
        axis(ABS_MT_SLOT, Range { min: 0, max: i32::from(slots) - 1, resolution: 0 });
        for (value, &(_, code)) in VALUES.iter().enumerate() {
            if let Some(range) = self.shaped(value) {
                axis(code, range);
            }
        }
        axis(ABS_MT_TOOL_TYPE, Range { min: MT_TOOL_FINGER, max: MT_TOOL_PALM, resolution: 0 });
        axis(ABS_MT_TRACKING_ID, Range { min: 0, max: TRACKING_MAX, resolution: 0 });
        surface.props = 1 << INPUT_PROP_POINTER;
        // A touchpad with one button has it under its surface, as Linux
        // takes it; Button Type 0 says so outright.
        if self.button_type_read == Some(0) || self.button_count() == 1 {
            surface.props |= 1 << INPUT_PROP_BUTTONPAD;
        }
        surface
    }
}

/// BTN_TOOL_* for each count of fingers down, QUINTTAP for five or more.
const TOOLS: [(usize, u16); 5] = [
    (1, BTN_TOOL_FINGER),
    (2, BTN_TOOL_DOUBLETAP),
    (3, BTN_TOOL_TRIPLETAP),
    (4, BTN_TOOL_QUADTAP),
    (5, BTN_TOOL_QUINTTAP),
];

/// An axis a touchpad has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Axis {
    /// An ABS_*.
    pub code: u16,
    /// The least it says.
    pub min: i32,
    /// The most.
    pub max: i32,
    /// Units in a millimeter, or 0.
    pub resolution: i32,
}

/// What a touchpad says of itself as an input device ([`Pad::surface`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Surface {
    /// How many fingers it tells apart, each in a slot.
    pub slots: u8,
    /// A bit for each INPUT_PROP_* it has.
    pub props: u32,
    keys: [u16; 9],
    key_count: usize,
    axes: [Axis; 12],
    axis_count: usize,
}

impl Surface {
    /// The keys and buttons it has.
    pub fn keys(&self) -> &[u16] {
        &self.keys[..self.key_count]
    }

    /// The ABS_* axes it has.
    pub fn axes(&self) -> &[Axis] {
        &self.axes[..self.axis_count]
    }
}

/// A finger in a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Contact {
    /// Its ABS_MT_TRACKING_ID; -1 for an empty slot.
    tracking: i32,
    /// The device's Contact Identifier for it.
    id: i32,
    palm: bool,
    /// What its readers last read of each of [`VALUES`].
    values: [i32; VALUE_COUNT],
    /// When it landed, in the order fingers land.
    landed: u32,
}

const EMPTY: Contact =
    Contact { tracking: -1, id: 0, palm: false, values: [0; VALUE_COUNT], landed: 0 };

/// A touchpad's reports as events, a frame at a time.
#[derive(Clone, Debug)]
pub struct Touchpad {
    pad: Pad,
    slots: u8,
    contacts: [Contact; SLOTS_MAX],
    /// The slot the last ABS_MT_SLOT named.
    selected: u8,
    next_tracking: i32,
    landings: u32,
    /// The open frame: how many fingers it counted, how many have come,
    /// and a bit for each slot it reported.
    expected: usize,
    received: usize,
    seen: u16,
    /// The buttons down in the open frame's first report, a bit each.
    buttons: u8,
    /// What its readers last read of the pointer: the buttons, BTN_TOUCH,
    /// the BTN_TOOL_* down, and ABS_X, ABS_Y and ABS_PRESSURE.
    sent_buttons: u8,
    touching: bool,
    tool: Option<u16>,
    pointer: [i32; 3],
    /// When its last report came.
    heard_ns: u64,
}

impl Touchpad {
    /// The decoder of `pad`, with no finger down.
    pub fn new(pad: Pad) -> Touchpad {
        Touchpad {
            slots: pad.slots(),
            pad,
            contacts: [EMPTY; SLOTS_MAX],
            selected: 0,
            next_tracking: 0,
            landings: 0,
            expected: 0,
            received: 0,
            seen: 0,
            buttons: 0,
            sent_buttons: 0,
            touching: false,
            tool: None,
            pointer: [0; 3],
            heard_ns: 0,
        }
    }

    /// Takes `report`, as the device sent it, which came at `now_ns`, and
    /// gives `out` the events of each frame it ends. Returns false if it
    /// is not the touchpad's report, for another decoder to read. A
    /// report shorter than its report's length is dropped.
    pub fn report(&mut self, report: &[u8], now_ns: u64, out: &mut dyn FnMut(Event)) -> bool {
        let data = match (self.pad.numbered, report.split_first()) {
            (false, _) => report,
            (true, Some((&id, data))) if id == self.pad.report => data,
            (true, _) => return false,
        };
        if data.len() < self.pad.len {
            return true;
        }
        self.heard_ns = now_ns;
        let in_report = self.pad.finger_count;
        let count = self.pad.count.read(data).map(|count| usize::try_from(count).unwrap_or(0));
        match count {
            Some(0) if self.received < self.expected => {}
            Some(count) => {
                if self.received < self.expected {
                    self.end(out);
                }
                (self.expected, self.received) = (count, 0);
                self.buttons = self.read_buttons(data);
            }
            None => {
                (self.expected, self.received) = (in_report, 0);
                self.buttons = self.read_buttons(data);
            }
        }
        let take = (self.expected - self.received).min(in_report);
        for at in 0..take {
            let finger = self.pad.fingers[at];
            self.contact(&finger, self.received + at, data, out);
        }
        self.received += take;
        if self.received >= self.expected {
            self.end(out);
        }
        true
    }

    fn read_buttons(&self, data: &[u8]) -> u8 {
        let down = |(at, place): (usize, &Place)| {
            (place.read(data).unwrap_or(0) != 0).then_some(1u8 << at)
        };
        self.pad.buttons.iter().enumerate().filter_map(down).fold(0, |all, bit| all | bit)
    }

    /// Names `slot` for the ABS_MT_* events after it, if the last
    /// ABS_MT_SLOT named another.
    fn select(&mut self, slot: usize, out: &mut dyn FnMut(Event)) {
        if usize::from(self.selected) != slot {
            self.selected = slot as u8;
            out(Event { kind: EV_ABS, code: ABS_MT_SLOT, value: slot as i32 });
        }
    }

    /// Reads `finger`, the `nth` of the frame, from `data`.
    fn contact(&mut self, finger: &Finger, nth: usize, data: &[u8], out: &mut dyn FnMut(Event)) {
        let tip = finger.tip.read(data).unwrap_or(0) != 0;
        // A touchpad without Contact Identifiers keeps its fingers in order.
        let id = finger.contact.read(data).unwrap_or(nth as i32);
        let slots = usize::from(self.slots);
        let held = self.contacts[..slots].iter().position(|c| c.tracking >= 0 && c.id == id);
        let landed = held.is_none();
        let slot = match (tip, held) {
            (false, None) => return,
            // A collection that says no finger, after the one that said
            // this finger touches: a device that fills the collections it
            // has no finger for with zeros, ID 0 among them.
            (false, Some(slot)) if self.seen & (1 << slot) != 0 => return,
            (false, Some(slot)) => {
                self.lift(slot, out);
                self.seen |= 1 << slot;
                return;
            }
            (true, Some(slot)) => slot,
            (true, None) => {
                // A slot that nobody left in this frame, so a reader sees
                // a lift and a landing in different slots.
                let free = (0..slots)
                    .find(|&s| self.contacts[s].tracking < 0 && self.seen & (1 << s) == 0);
                let Some(slot) = free else { return };
                self.land(slot, id, out);
                slot
            }
        };
        self.seen |= 1 << slot;
        let palm = finger.confidence.read(data) == Some(0);
        let contact = &mut self.contacts[slot];
        let mut changes = [None; VALUE_COUNT + 1];
        if contact.palm != palm || landed {
            contact.palm = palm;
            changes[0] = Some((ABS_MT_TOOL_TYPE, if palm { MT_TOOL_PALM } else { MT_TOOL_FINGER }));
        }
        let mut values = finger.values.map(|place| place.read(data));
        self.pad.shape(&mut values);
        for (value, now) in values.into_iter().enumerate() {
            let Some(now) = now else { continue };
            if landed || contact.values[value] != now {
                contact.values[value] = now;
                changes[value + 1] = Some((VALUES[value].1, now));
            }
        }
        for (code, value) in changes.into_iter().flatten() {
            self.select(slot, out);
            out(Event { kind: EV_ABS, code, value });
        }
    }

    /// A finger landed in `slot`, which was empty: it gets the next
    /// tracking ID.
    fn land(&mut self, slot: usize, id: i32, out: &mut dyn FnMut(Event)) {
        self.landings = self.landings.wrapping_add(1);
        let tracking = self.next_tracking;
        self.next_tracking = if tracking == TRACKING_MAX { 0 } else { tracking + 1 };
        self.contacts[slot] = Contact { tracking, id, landed: self.landings, ..EMPTY };
        self.select(slot, out);
        out(Event { kind: EV_ABS, code: ABS_MT_TRACKING_ID, value: tracking });
    }

    fn lift(&mut self, slot: usize, out: &mut dyn FnMut(Event)) {
        self.contacts[slot] = EMPTY;
        self.select(slot, out);
        out(Event { kind: EV_ABS, code: ABS_MT_TRACKING_ID, value: -1 });
    }

    /// Ends the open frame: lifts the contacts it did not report, and
    /// says the pointer's and the buttons' part.
    fn end(&mut self, out: &mut dyn FnMut(Event)) {
        for slot in 0..usize::from(self.slots) {
            if self.contacts[slot].tracking >= 0 && self.seen & (1 << slot) == 0 {
                self.lift(slot, out);
            }
        }
        (self.expected, self.received, self.seen) = (0, 0, 0);
        self.point(out);
        let buttons = BUTTONS.iter().enumerate().take(self.pad.button_count());
        for (at, &code) in buttons {
            let down = self.buttons & (1 << at) != 0;
            if (self.sent_buttons & (1 << at) != 0) != down {
                out(Event { kind: EV_KEY, code, value: i32::from(down) });
            }
        }
        self.sent_buttons = self.buttons;
        out(Event { kind: EV_SYN, code: SYN_REPORT, value: 0 });
    }

    /// Says BTN_TOUCH and BTN_TOOL_* for the fingers down that are not
    /// palms, then ABS_X, ABS_Y and ABS_PRESSURE for the one down
    /// longest.
    fn point(&mut self, out: &mut dyn FnMut(Event)) {
        let fingers = || self.contacts.iter().filter(|c| c.tracking >= 0 && !c.palm);
        let count = fingers().count();
        let first = fingers().max_by_key(|c| self.landings.wrapping_sub(c.landed)).copied();
        let touching = count > 0;
        if touching != self.touching {
            self.touching = touching;
            out(Event { kind: EV_KEY, code: BTN_TOUCH, value: i32::from(touching) });
        }
        let tool =
            TOOLS.iter().rev().find(|&&(fingers, _)| count >= fingers).map(|&(_, code)| code);
        let tool = tool.filter(|_| touching);
        if tool != self.tool {
            if let Some(code) = self.tool {
                out(Event { kind: EV_KEY, code, value: 0 });
            }
            if let Some(code) = tool {
                out(Event { kind: EV_KEY, code, value: 1 });
            }
            self.tool = tool;
        }
        let Some(first) = first else { return };
        let has_pressure =
            self.pad.fingers[..self.pad.finger_count].iter().any(|f| f.values[PRESSURE].is_there());
        let codes = [(ABS_X, X), (ABS_Y, Y), (ABS_PRESSURE, PRESSURE)];
        for (at, (code, value)) in codes.into_iter().enumerate() {
            if (code != ABS_PRESSURE || has_pressure) && self.pointer[at] != first.values[value] {
                self.pointer[at] = first.values[value];
                out(Event { kind: EV_ABS, code, value: first.values[value] });
            }
        }
    }

    /// When every finger is to be lifted if no report has come by then,
    /// while one is down.
    pub fn deadline(&self) -> Option<u64> {
        let down = self.contacts.iter().any(|c| c.tracking >= 0);
        down.then(|| self.heard_ns.saturating_add(RELEASE_AFTER_NS))
    }

    /// It is `now_ns`: if no report has come for [`RELEASE_AFTER_NS`]
    /// while fingers are down, lifts every one, in a frame of its own.
    /// The buttons stay as they are.
    pub fn expire(&mut self, now_ns: u64, out: &mut dyn FnMut(Event)) {
        if self.deadline().is_none_or(|at| now_ns < at) {
            return;
        }
        self.seen = 0;
        self.buttons = self.sent_buttons;
        self.end(out);
    }
}
