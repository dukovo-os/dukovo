// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! HID reports for the Radix kernel (Phase 11a, ADR 0148): what a
//! keyboard, mouse or tablet says in its reports, as key events and
//! pointer motion.
//!
//! A HID device describes its reports in a report descriptor (*Device
//! Class Definition for Human Interface Devices 1.11*, 6.2.2): items that
//! set a global and a local state, and main items, each of which lays out
//! a field of `count` values of `size` bits in an Input, Output or
//! Feature report, named by usages (*HID Usage Tables 1.5*). A field is
//! variable, each value one usage's, or an array, each value naming the
//! usage that is on.
//!
//! - [`Layout::parse`] reads a report descriptor into the fields of its
//!   Input reports and the lock lights of its Output reports. It checks
//!   every item against the bytes there are, and a descriptor that
//!   describes more than it keeps is refused, not cut short.
//! - [`Decoder`] turns each Input report into what changed: keys going
//!   down and up (radix-input(2)'s key codes, Linux's, [`key`]), with the
//!   modifiers first, and the pointer's movement, wheels, buttons and,
//!   for a tablet, where it points.
//! - [`touchpad`] finds a Precision Touchpad's fingers in its reports,
//!   turns it on, and turns its reports into multi-touch events.
//! - [`power`] reads a UPS's charge, run time and flags from the Input
//!   and Feature reports of a HID power device (ADR 0741).
//! - [`BOOT_KEYBOARD`] and [`BOOT_MOUSE`] describe the boot protocol's
//!   fixed reports, for a device whose own descriptor cannot be read.
//!
//! The crate knows nothing of USB or of the kernel, so HID over I2C can
//! use it too, and its tests run on the host.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![feature(allocator_ext)]
#![feature(vec_push_within_capacity)]

extern crate alloc;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::alloc::Allocator;
use core::fmt;

use radix_abi::input::{LED_CAPS_LOCK, LED_NUM_LOCK, LED_SCROLL_LOCK, POSITION_MAX};

mod keys;
pub mod power;
#[cfg(test)]
mod tests;
pub mod touchpad;

pub use keys::key;

/// A usage: its page in the high 16 bits and its ID in the low 16, as a
/// four-byte Usage item writes it (HID 1.11, 6.2.2.8).
pub type Usage = u32;

/// The usage pages the decoder reads (HID Usage Tables 1.5, chapter 3).
pub mod page {
    /// Generic Desktop: pointers, their axes and wheels, system keys.
    pub const GENERIC_DESKTOP: u16 = 0x01;
    /// Keyboard/Keypad.
    pub const KEYBOARD: u16 = 0x07;
    /// LEDs.
    pub const LED: u16 = 0x08;
    /// Buttons, numbered from 1.
    pub const BUTTON: u16 = 0x09;
    /// Consumer: media and application keys, the horizontal wheel.
    pub const CONSUMER: u16 = 0x0c;
    /// Digitizers: touchpads, touchscreens and pens.
    pub const DIGITIZER: u16 = 0x0d;
    /// Power Device: a UPS and its outlets (*Universal Serial Bus Usage
    /// Tables for HID Power Devices 1.0*, 4).
    pub const POWER_DEVICE: u16 = 0x84;
    /// Battery System: a UPS's battery and its charger (the same, 5).
    pub const BATTERY_SYSTEM: u16 = 0x85;
}

/// The usages the decoder reads.
pub mod usage {
    use super::Usage;

    /// A pointer.
    pub const POINTER: Usage = 0x0001_0001;
    /// A mouse.
    pub const MOUSE: Usage = 0x0001_0002;
    /// A keyboard.
    pub const KEYBOARD: Usage = 0x0001_0006;
    /// A keypad.
    pub const KEYPAD: Usage = 0x0001_0007;
    /// The X axis: right is more.
    pub const X: Usage = 0x0001_0030;
    /// The Y axis: down is more.
    pub const Y: Usage = 0x0001_0031;
    /// The wheel: away from the user is more.
    pub const WHEEL: Usage = 0x0001_0038;
    /// A Feature value that makes the wheels of its collection count
    /// finer than a detent (HID Usage Tables 1.4, section 4.3.1).
    pub const RESOLUTION_MULTIPLIER: Usage = 0x0001_0048;
    /// The system keys: power, sleep and wake.
    pub const SYSTEM_CONTROL: Usage = 0x0001_0080;
    /// What a keyboard reports with too many keys down to say which.
    pub const ERROR_ROLL_OVER: Usage = 0x0007_0001;
    /// The Num Lock light.
    pub const NUM_LOCK: Usage = 0x0008_0001;
    /// The Caps Lock light.
    pub const CAPS_LOCK: Usage = 0x0008_0002;
    /// The Scroll Lock light.
    pub const SCROLL_LOCK: Usage = 0x0008_0003;
    /// The media and application keys.
    pub const CONSUMER_CONTROL: Usage = 0x000c_0001;
    /// The horizontal wheel (AC Pan): right is more.
    pub const AC_PAN: Usage = 0x000c_0238;
    /// A touchscreen.
    pub const TOUCH_SCREEN: Usage = 0x000d_0004;
    /// A touchpad, which reports its fingers when told to and is a mouse
    /// until then.
    pub const TOUCH_PAD: Usage = 0x000d_0005;
}

/// A main item's flags that the decoder reads (HID 1.11, 6.2.2.5).
pub mod flag {
    /// Constant: padding, which holds nothing.
    pub const CONSTANT: u16 = 1 << 0;
    /// Variable, not an array.
    pub const VARIABLE: u16 = 1 << 1;
    /// Relative to the last report, not absolute.
    pub const RELATIVE: u16 = 1 << 2;
}

/// The most Input fields a layout keeps: a Precision Touchpad's five
/// fingers, Mouse, Configuration and vendor collections fit.
pub const MAX_FIELDS: usize = 128;
/// The most usage ranges its Input and Feature fields name, together.
pub const MAX_USAGES: usize = 512;
/// The most Feature fields a layout keeps; those after are dropped. A
/// touchpad's Configuration collection may come after many of its maker's.
pub const MAX_FEATURES: usize = 64;
/// The most report IDs it uses.
pub const MAX_REPORTS: usize = 32;
/// The most usage ranges one main item names; those after are dropped.
const ITEM_USAGES: usize = 48;
/// The most lock lights a layout keeps.
const MAX_LIGHTS: usize = 8;
/// The most top-level collections a layout names.
const MAX_APPLICATIONS: usize = 8;
/// How deep Push can go.
const STACK: usize = 4;
/// The most collections the parser numbers, and how deep in one another
/// it follows them: a wheel in one past either counts in whole detents.
const MAX_COLLECTIONS: usize = 64;
const NEST_DEPTH: usize = 8;
/// The most Resolution Multipliers a layout keeps.
const MAX_MULTIPLIERS: usize = 4;
/// No collection, or no multiplier.
const NONE: u8 = u8::MAX;

/// What a wheel's detent is counted as: 120, so that a wheel that counts
/// finer says whole numbers too.
pub const DETENT: i32 = 120;
/// The most usages of a range the parser looks through for keys and
/// pointer usages.
const RANGE_LOOK: u32 = 1024;

/// Why a report descriptor was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// An item runs past its end.
    Truncated,
    /// It has more Input fields than a layout keeps.
    TooManyFields,
    /// Its Input fields name more usages than a layout keeps.
    TooManyUsages,
    /// A report is longer than 8 KiB.
    TooLong,
    /// It uses report ID 0, which is reserved, or one past 255.
    BadReportId,
    /// Its Push and Pop do not match.
    Stack,
    /// It describes no Input field the decoder can read.
    NoInputs,
    /// There was no memory for its layout.
    NoMemory,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Error::Truncated => "its report descriptor ends inside an item",
            Error::TooManyFields => "its report descriptor has more than 128 input fields",
            Error::TooManyUsages => "its report descriptor names more than 512 usage ranges",
            Error::TooLong => "it has a report longer than 8 KiB, or more than 32 reports",
            Error::BadReportId => "its report descriptor uses a reserved report ID",
            Error::Stack => "its report descriptor's Push and Pop do not match",
            Error::NoInputs => "its report descriptor describes no input",
            Error::NoMemory => "there was no memory for its report layout",
        })
    }
}

/// An Input field, or a variable Feature field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    /// The report it is in: its ID, or 0 when the device numbers none.
    pub report: u8,
    /// Where it starts, in bits from the start of the report's data
    /// (after the ID).
    pub offset: u32,
    /// Bits a value, 1 to 32.
    pub size: u8,
    /// Values.
    pub count: u16,
    /// Its main item's flags.
    pub flags: u16,
    /// The least and the most a value may be; an array's values outside
    /// this name no usage.
    pub logical_min: i32,
    /// The most.
    pub logical_max: i32,
    /// What the least logical value stands for, in `unit`: the logical
    /// extents where the descriptor says none (HID 1.11, 6.2.2.7).
    pub physical_min: i32,
    /// What the most stands for.
    pub physical_max: i32,
    /// Its Unit item: the system in the low nibble, then the exponent of
    /// each base unit, length first (6.2.2.7).
    pub unit: u32,
    /// The power of ten `unit` is multiplied by.
    pub unit_exponent: i8,
    /// Its usages: `usage_count` ranges from `first_usage` in the
    /// layout's.
    first_usage: u16,
    usage_count: u16,
    /// Whether one of its usages is a key.
    keys: bool,
    /// Whether one of its usages is a pointer's axis, wheel or button.
    pointer: bool,
    /// The collection it is in, of those the parser numbered, and the
    /// Resolution Multiplier its wheels count by, of the layout's:
    /// [`NONE`] for either.
    collection: u8,
    multiplier: u8,
}

impl Field {
    /// The collection it is in, of those [`Layout::collections`] lists.
    pub fn collection(&self) -> Option<u8> {
        (self.collection != NONE).then_some(self.collection)
    }
}

/// A collection a report descriptor opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Collection {
    /// Its usage.
    pub usage: Usage,
    /// The Collection item's data: 0 physical, 1 application, 2
    /// logical, and so on (HID 1.11, 6.2.2.6).
    pub kind: u8,
    /// The collection it is in, if any.
    pub parent: Option<u8>,
}

/// The kinds of collection the touchpad reads.
pub mod kind {
    /// A group of items that is one device: a mouse, a touchpad.
    pub const APPLICATION: u8 = 1;
    /// A group of items that belong together: a touchpad's finger.
    pub const LOGICAL: u8 = 2;
}

/// A range of usages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Range {
    first: Usage,
    last: Usage,
}

impl Range {
    fn len(self) -> u32 {
        self.last - self.first + 1
    }
}

/// A lock light: the bit of an Output report that lights it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Light {
    report: u8,
    /// In bits from the start of the report's data.
    offset: u32,
    /// LED_* bit of radix-input(2).
    led: u32,
}

/// A Resolution Multiplier: a Feature value that, at its most, makes the
/// wheels of its collection count `per_detent` to a detent. A device
/// starts with it at its least, where a count is a detent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Multiplier {
    report: u8,
    /// In bits from the start of the report's data.
    offset: u32,
    size: u8,
    /// The value that asks for the most.
    most: u32,
    per_detent: u16,
    collection: u8,
    /// Whether a wheel counts by it: one that no wheel does is left as
    /// the device has it.
    used: bool,
}

/// The collections a descriptor opens, each with the one it is in: how
/// a wheel finds the Resolution Multiplier of the nearest collection
/// around it.
struct Nest {
    parents: [u8; MAX_COLLECTIONS],
    count: usize,
    /// The collections open now, the innermost last, and how many are:
    /// more than it holds are open without a number.
    open: [u8; NEST_DEPTH],
    depth: usize,
}

impl Nest {
    const fn new() -> Nest {
        Nest { parents: [NONE; MAX_COLLECTIONS], count: 0, open: [NONE; NEST_DEPTH], depth: 0 }
    }

    /// The innermost collection open, or [`NONE`].
    fn inner(&self) -> u8 {
        match self.depth {
            0 => NONE,
            depth => self.open.get(depth - 1).copied().unwrap_or(NONE),
        }
    }

    /// A Collection item. Returns whether it was numbered.
    fn enter(&mut self) -> bool {
        let mut index = NONE;
        if self.count < MAX_COLLECTIONS && self.depth < NEST_DEPTH {
            self.parents[self.count] = self.inner();
            index = self.count as u8;
            self.count += 1;
        }
        if let Some(open) = self.open.get_mut(self.depth) {
            *open = index;
        }
        self.depth += 1;
        index != NONE
    }

    /// An End Collection item.
    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// Whether the collection `inner` is `outer` or in it.
    fn within(&self, mut inner: u8, outer: u8) -> Option<u32> {
        let mut steps = 0;
        while inner != NONE {
            if inner == outer {
                return Some(steps);
            }
            inner = self.parents[usize::from(inner)];
            steps += 1;
        }
        None
    }
}

/// How long the Input, Output and Feature reports of a report ID are, in
/// bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Report {
    id: u8,
    input: u16,
    output: u16,
    feature: u16,
}

/// What a report descriptor says of the reports the decoder reads, in
/// memory from `A`.
#[derive(Debug)]
pub struct Layout<A: Allocator> {
    fields: Vec<Field, A>,
    /// Its variable Feature fields that are not padding.
    features: Vec<Field, A>,
    collections: Vec<Collection, A>,
    usages: Vec<Range, A>,
    reports: Vec<Report, A>,
    lights: Vec<Light, A>,
    /// The values of a power device's Input and Feature reports
    /// ([`power`]).
    power: Vec<power::Value, A>,
    /// Its top-level collections' usages.
    applications: [Usage; MAX_APPLICATIONS],
    application_count: usize,
    /// Its Resolution Multipliers, the first `multiplier_count`.
    multipliers: [Multiplier; MAX_MULTIPLIERS],
    multiplier_count: usize,
    /// Whether its reports start with their ID.
    numbered: bool,
}

/// Pushes `value` onto `v`, if it has fewer than `max`; `full` if not.
fn push<T, A: Allocator>(
    v: &mut Vec<T, A>,
    value: T,
    max: usize,
    full: Error,
) -> Result<(), Error> {
    if v.len() >= max {
        return Err(full);
    }
    v.try_reserve(1).map_err(|_| Error::NoMemory)?;
    v.push_within_capacity(value).map(|_| ()).map_err(|_| Error::NoMemory)
}

/// The global items' state (HID 1.11, 6.2.2.7).
#[derive(Clone, Copy, Debug, Default)]
struct Globals {
    page: u16,
    logical_min: i32,
    logical_max: i32,
    /// The physical extents: what the logical ones stand for, and the
    /// most what a Resolution Multiplier's most value stands for.
    physical_min: i32,
    physical_max: i32,
    unit: u32,
    unit_exponent: i8,
    size: u32,
    count: u32,
    report: u8,
}

/// A usage range of a local item, and whether its page is still to be
/// settled: a one- or two-byte Usage takes the Usage Page in effect, which
/// a descriptor may change after it, before the main item.
#[derive(Clone, Copy, Debug, Default)]
struct Local {
    range: Range,
    short: bool,
}

/// The local items' state (HID 1.11, 6.2.2.8), which each main item ends.
struct Locals {
    usages: [Local; ITEM_USAGES],
    count: usize,
    /// A Usage Minimum, waiting for its Usage Maximum.
    minimum: Option<(Usage, bool)>,
}

impl Locals {
    const fn new() -> Locals {
        Locals {
            usages: [Local { range: Range { first: 0, last: 0 }, short: false }; ITEM_USAGES],
            count: 0,
            minimum: None,
        }
    }

    fn push(&mut self, first: Usage, last: Usage, short: bool) {
        if first <= last && first >> 16 == last >> 16 && self.count < ITEM_USAGES {
            self.usages[self.count] = Local { range: Range { first, last }, short };
            self.count += 1;
        }
    }

    /// Gives the usages written without a page the one in effect at the
    /// main item, back from the last, up to one already on it, as Linux
    /// does: so a Usage Page item between the usages and the main item
    /// applies to those after the last on the old page.
    fn settle(&mut self, page: u16) {
        let page = u32::from(page) << 16;
        for local in self.usages[..self.count].iter_mut().rev().filter(|l| l.short) {
            if local.range.first & 0xffff_0000 == page {
                break;
            }
            local.range.first = page | (local.range.first & 0xffff);
            local.range.last = page | (local.range.last & 0xffff);
        }
    }

    /// Its `index`th usage, counting through the ranges.
    fn usage(&self, mut index: u32) -> Option<Usage> {
        for local in &self.usages[..self.count] {
            if index < local.range.len() {
                return Some(local.range.first + index);
            }
            index -= local.range.len();
        }
        None
    }

    fn ranges(&self) -> impl Iterator<Item = Range> + '_ {
        self.usages[..self.count].iter().map(|l| l.range)
    }
}

impl<A: Allocator + Clone> Layout<A> {
    /// [`Layout::parse`], with the layout itself in memory from `alloc` as
    /// well: a kernel that keeps it for as long as the device is plugged
    /// in moves only the box, where the layout is a few hundred bytes each
    /// frame it passes through. Not inlined, so that the layout is on no
    /// frame but this one's.
    #[inline(never)]
    pub fn parse_boxed(bytes: &[u8], alloc: A) -> Result<Box<Layout<A>, A>, Error> {
        let layout = Layout::parse(bytes, alloc.clone())?;
        Box::try_new_in(layout, alloc).map_err(|_| Error::NoMemory)
    }

    /// Reads the report descriptor `bytes`, keeping its layout in memory
    /// from `alloc`. Not inlined: where the parser is is a frame of its
    /// own, apart from its callers' (ADR 0058).
    #[inline(never)]
    pub fn parse(bytes: &[u8], alloc: A) -> Result<Layout<A>, Error> {
        let mut layout = Layout {
            fields: Vec::new_in(alloc.clone()),
            features: Vec::new_in(alloc.clone()),
            collections: Vec::new_in(alloc.clone()),
            usages: Vec::new_in(alloc.clone()),
            reports: Vec::new_in(alloc.clone()),
            lights: Vec::new_in(alloc.clone()),
            power: Vec::new_in(alloc),
            applications: [0; MAX_APPLICATIONS],
            application_count: 0,
            multipliers: [Multiplier::default(); MAX_MULTIPLIERS],
            multiplier_count: 0,
            numbered: false,
        };
        layout.read(bytes)?;
        Ok(layout)
    }

    fn read(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let mut globals = Globals::default();
        let mut stack = [Globals::default(); STACK];
        let mut pushed = 0;
        let mut locals = Locals::new();
        let mut nest = Nest::new();
        let mut at = 0;
        while at < bytes.len() {
            let prefix = bytes[at];
            if prefix == 0xfe {
                // A long item (6.2.2.3): no tag of one is defined, so it
                // is skipped.
                let size = usize::from(*bytes.get(at + 1).ok_or(Error::Truncated)?);
                at += 3 + size;
                if at > bytes.len() {
                    return Err(Error::Truncated);
                }
                continue;
            }
            let size = [0, 1, 2, 4][usize::from(prefix & 3)];
            let data = bytes.get(at + 1..at + 1 + size).ok_or(Error::Truncated)?;
            at += 1 + size;
            let mut word = [0u8; 4];
            word[..size].copy_from_slice(data);
            let unsigned = u32::from_le_bytes(word);
            let signed = match size {
                1 => i32::from(unsigned as u8 as i8),
                2 => i32::from(unsigned as u16 as i16),
                _ => unsigned as i32,
            };
            let tag = prefix >> 4;
            match (prefix >> 2) & 3 {
                // Main.
                0 => {
                    locals.settle(globals.page);
                    match tag {
                        0x8 => self.input(&globals, &locals, unsigned as u16, nest.inner())?,
                        0x9 => self.output(&globals, &locals, unsigned as u16)?,
                        0xa => {
                            if nest.depth == 0
                                && self.application_count < MAX_APPLICATIONS
                                && let Some(usage) = locals.usage(0)
                            {
                                self.applications[self.application_count] = usage;
                                self.application_count += 1;
                            }
                            let parent = (nest.inner() != NONE).then_some(nest.inner());
                            if nest.enter() {
                                let usage = locals.usage(0).unwrap_or(0);
                                let collection = Collection { usage, kind: unsigned as u8, parent };
                                push(
                                    &mut self.collections,
                                    collection,
                                    MAX_COLLECTIONS,
                                    Error::NoMemory,
                                )?;
                            }
                        }
                        0xb => self.feature(&globals, &locals, unsigned as u16, nest.inner())?,
                        0xc => nest.leave(),
                        // The reserved tags.
                        _ => {}
                    }
                    locals = Locals::new();
                }
                // Global.
                1 => match tag {
                    0x0 => globals.page = unsigned as u16,
                    0x1 => globals.logical_min = signed,
                    // A maximum is read unsigned when the minimum is not
                    // negative, as many descriptors write 255 in one byte.
                    0x2 => {
                        globals.logical_max =
                            if globals.logical_min < 0 { signed } else { unsigned as i32 };
                    }
                    0x3 => globals.physical_min = signed,
                    0x4 => globals.physical_max = signed,
                    // A Unit Exponent of 0 to 15 is a signed nibble, as
                    // HID 1.11 writes it (0x0E is -2); some descriptors
                    // write a signed byte instead (0xFE).
                    0x5 => {
                        globals.unit_exponent = match unsigned {
                            0..=7 => unsigned as i8,
                            8..=15 => unsigned as i8 - 16,
                            _ => signed.clamp(-128, 127) as i8,
                        };
                    }
                    0x6 => globals.unit = unsigned,
                    0x7 => globals.size = unsigned,
                    0x8 => {
                        globals.report = u8::try_from(unsigned)
                            .ok()
                            .filter(|&id| id != 0)
                            .ok_or(Error::BadReportId)?;
                        self.numbered = true;
                    }
                    0x9 => globals.count = unsigned,
                    0xa => {
                        *stack.get_mut(pushed).ok_or(Error::Stack)? = globals;
                        pushed += 1;
                    }
                    0xb => {
                        pushed = pushed.checked_sub(1).ok_or(Error::Stack)?;
                        globals = stack[pushed];
                    }
                    _ => {}
                },
                // Local.
                2 => {
                    let full = |id: u32| {
                        if size == 4 { id } else { u32::from(globals.page) << 16 | (id & 0xffff) }
                    };
                    match tag {
                        0x0 => locals.push(full(unsigned), full(unsigned), size < 4),
                        0x1 => locals.minimum = Some((full(unsigned), size < 4)),
                        0x2 => {
                            let (first, short) = locals
                                .minimum
                                .take()
                                .unwrap_or((u32::from(globals.page) << 16, size < 4));
                            locals.push(first, full(unsigned), short && size < 4);
                        }
                        // Designators, strings and delimiters.
                        _ => {}
                    }
                }
                // Reserved.
                _ => {}
            }
        }
        if self.fields.is_empty() && self.power.is_empty() {
            return Err(Error::NoInputs);
        }
        self.pair_wheels(&nest);
        Ok(())
    }

    /// Gives each field with a wheel the Resolution Multiplier of the
    /// nearest collection around it that has one: the first of that
    /// collection. A descriptor may write the multiplier before the wheel
    /// or after it, so this waits for the whole of it.
    fn pair_wheels(&mut self, nest: &Nest) {
        let Layout { fields, usages, multipliers, multiplier_count, .. } = self;
        let multipliers = &mut multipliers[..*multiplier_count];
        for field in fields.iter_mut() {
            let ranges =
                &usages[usize::from(field.first_usage)..][..usize::from(field.usage_count)];
            let wheel = |r: &Range| {
                (r.first..=r.last).contains(&usage::WHEEL)
                    || (r.first..=r.last).contains(&usage::AC_PAN)
            };
            if !ranges.iter().any(wheel) {
                continue;
            }
            let nearest = multipliers
                .iter()
                .enumerate()
                .filter_map(|(at, m)| Some((nest.within(field.collection, m.collection)?, at)))
                .min();
            if let Some((_, at)) = nearest {
                field.multiplier = at as u8;
                multipliers[at].used = true;
            }
        }
    }

    /// The lengths of report `id`'s reports, kept from its first item.
    fn report(&mut self, id: u8) -> Result<&mut Report, Error> {
        let at = match self.reports.iter().position(|r| r.id == id) {
            Some(at) => at,
            None => {
                let report = Report { id, ..Report::default() };
                push(&mut self.reports, report, MAX_REPORTS, Error::TooLong)?;
                self.reports.len() - 1
            }
        };
        Ok(&mut self.reports[at])
    }

    /// An Input item, in the collection `collection`.
    fn input(
        &mut self,
        globals: &Globals,
        locals: &Locals,
        flags: u16,
        collection: u8,
    ) -> Result<(), Error> {
        let bits = bits(globals)?;
        let report = self.report(globals.report)?;
        let offset = u32::from(report.input);
        report.input = u16::try_from(offset + bits).map_err(|_| Error::TooLong)?;
        self.power_values(power::Kind::Input, globals, locals, flags, offset);
        if flags & flag::CONSTANT != 0
            || !(1..=32).contains(&globals.size)
            || globals.count == 0
            || locals.count == 0
        {
            return Ok(());
        }
        let first_usage = self.usages.len();
        let (mut keys, mut pointer) = (false, false);
        for range in locals.ranges() {
            push(&mut self.usages, range, MAX_USAGES, Error::TooManyUsages)?;
            for usage in (range.first..=range.last).take(RANGE_LOOK as usize) {
                keys |= key(usage).is_some();
                pointer |= matches!(usage, usage::X | usage::Y | usage::WHEEL | usage::AC_PAN)
                    || usage >> 16 == u32::from(page::BUTTON);
            }
        }
        let mut field = Field::new(globals, offset, flags, collection);
        (field.first_usage, field.usage_count) = (first_usage as u16, locals.count as u16);
        (field.keys, field.pointer) = (keys, pointer);
        push(&mut self.fields, field, MAX_FIELDS, Error::TooManyFields)
    }

    /// A Feature item, in the collection `collection`: keeps a power
    /// device's values, and a Resolution Multiplier.
    fn feature(
        &mut self,
        globals: &Globals,
        locals: &Locals,
        flags: u16,
        collection: u8,
    ) -> Result<(), Error> {
        let bits = bits(globals)?;
        let report = self.report(globals.report)?;
        let offset = u32::from(report.feature);
        report.feature = u16::try_from(offset + bits).map_err(|_| Error::TooLong)?;
        self.power_values(power::Kind::Feature, globals, locals, flags, offset);
        self.multiplier(globals, locals, flags, (offset, collection));
        if flags & (flag::CONSTANT | flag::VARIABLE) != flag::VARIABLE
            || !(1..=32).contains(&globals.size)
            || globals.count == 0
            || locals.count == 0
            || self.features.len() == MAX_FEATURES
        {
            return Ok(());
        }
        let first_usage = self.usages.len();
        for range in locals.ranges() {
            push(&mut self.usages, range, MAX_USAGES, Error::TooManyUsages)?;
        }
        let mut field = Field::new(globals, offset, flags, collection);
        (field.first_usage, field.usage_count) = (first_usage as u16, locals.count as u16);
        push(&mut self.features, field, MAX_FEATURES, Error::TooManyFields)
    }

    /// Keeps a Resolution Multiplier among the values of a variable
    /// Feature item at `place`, its offset in its report and its
    /// collection, if its most makes a wheel count finer: its physical
    /// extent's most is how many counts a detent is then. Those past
    /// [`MAX_MULTIPLIERS`], and one outside every numbered collection, are
    /// left as the device has them.
    fn multiplier(&mut self, globals: &Globals, locals: &Locals, flags: u16, place: (u32, u8)) {
        let (offset, collection) = place;
        let per_detent = u16::try_from(globals.physical_max).unwrap_or(0);
        if flags & (flag::CONSTANT | flag::VARIABLE) != flag::VARIABLE
            || !(1..=32).contains(&globals.size)
            || globals.logical_max <= globals.logical_min
            || per_detent < 2
            || collection == NONE
        {
            return;
        }
        for i in 0..globals.count.min(MAX_MULTIPLIERS as u32) {
            if locals.usage(i) != Some(usage::RESOLUTION_MULTIPLIER)
                || self.multiplier_count == MAX_MULTIPLIERS
            {
                continue;
            }
            self.multipliers[self.multiplier_count] = Multiplier {
                report: globals.report,
                offset: offset + i * globals.size,
                size: globals.size as u8,
                most: globals.logical_max as u32,
                per_detent,
                collection,
                used: false,
            };
            self.multiplier_count += 1;
        }
    }

    /// Keeps the values of a variable Input or Feature item at `offset` of
    /// its report whose usages are among those a power device's state is
    /// read from ([`power::WANTED`]), each the first of its usage: a UPS
    /// says its charge in more than one collection, the first the one
    /// that sums up the rest. Those past [`power::MAX_VALUES`] are not
    /// kept.
    fn power_values(
        &mut self,
        kind: power::Kind,
        globals: &Globals,
        locals: &Locals,
        flags: u16,
        offset: u32,
    ) {
        if flags & (flag::CONSTANT | flag::VARIABLE) != flag::VARIABLE
            || !(1..=32).contains(&globals.size)
        {
            return;
        }
        for i in 0..globals.count.min(power::MAX_VALUES as u32) {
            let Some(usage) = locals.usage(i) else { break };
            if !power::WANTED.contains(&usage) || self.power.iter().any(|v| v.usage == usage) {
                continue;
            }
            let value = power::Value {
                usage,
                kind,
                report: globals.report,
                offset: offset + i * globals.size,
                size: globals.size as u8,
                signed: globals.logical_min < 0,
            };
            let _ = push(&mut self.power, value, power::MAX_VALUES, Error::TooManyFields);
        }
    }

    /// An Output item: keeps the lock lights among its one-bit values.
    fn output(&mut self, globals: &Globals, locals: &Locals, flags: u16) -> Result<(), Error> {
        let bits = bits(globals)?;
        let report = self.report(globals.report)?;
        let offset = u32::from(report.output);
        report.output = u16::try_from(offset + bits).map_err(|_| Error::TooLong)?;
        if flags & (flag::CONSTANT | flag::VARIABLE) != flag::VARIABLE || globals.size != 1 {
            return Ok(());
        }
        for i in 0..globals.count.min(32) {
            let led = match locals.usage(i) {
                Some(usage::NUM_LOCK) => LED_NUM_LOCK,
                Some(usage::CAPS_LOCK) => LED_CAPS_LOCK,
                Some(usage::SCROLL_LOCK) => LED_SCROLL_LOCK,
                _ => continue,
            };
            let light = Light { report: globals.report, offset: offset + i, led };
            // Lights past the eighth are not lit.
            let _ = push(&mut self.lights, light, MAX_LIGHTS, Error::TooManyFields);
        }
        Ok(())
    }

    /// Its Input fields.
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    /// Its variable Feature fields, but padding: the first
    /// [`MAX_FEATURES`].
    pub fn features(&self) -> &[Field] {
        &self.features
    }

    /// The collections it opens, numbered as [`Field::collection`] names
    /// them: the first 64, nested at most 8 deep.
    pub fn collections(&self) -> &[Collection] {
        &self.collections
    }

    /// The bytes of the Input report `id` without its ID; 0 for a report
    /// it does not have.
    pub fn input_len(&self, id: u8) -> usize {
        self.reports.iter().find(|r| r.id == id).map_or(0, |r| usize::from(r.input).div_ceil(8))
    }

    /// The bytes of the Feature report `id` without its ID; 0 for a
    /// report it does not have.
    pub fn feature_len(&self, id: u8) -> usize {
        self.reports.iter().find(|r| r.id == id).map_or(0, |r| usize::from(r.feature).div_ceil(8))
    }

    /// The usage of value `index` of `field`: a variable field's `index`th
    /// value, or what an array's value `index` (less its minimum) names.
    pub fn usage(&self, field: &Field, mut index: u32) -> Option<Usage> {
        let ranges = self.ranges(field);
        for range in ranges {
            if index < range.len() {
                return Some(range.first + index);
            }
            index -= range.len();
        }
        None
    }

    /// The usage ranges of `field`.
    fn ranges(&self, field: &Field) -> &[Range] {
        let first = usize::from(field.first_usage);
        self.usages.get(first..first + usize::from(field.usage_count)).unwrap_or(&[])
    }

    /// The last usage of `field`, which a variable field's values past its
    /// usages take (6.2.2.8).
    fn last_usage(&self, field: &Field) -> Option<Usage> {
        self.ranges(field).last().map(|r| r.last)
    }

    /// Whether its reports start with their ID.
    pub fn numbered(&self) -> bool {
        self.numbered
    }

    /// Whether it reports keys of a keyboard, not only media or system
    /// keys.
    pub fn is_keyboard(&self) -> bool {
        self.fields().iter().any(|f| {
            f.keys && self.ranges(f).iter().any(|r| r.first >> 16 == u32::from(page::KEYBOARD))
        })
    }

    /// Whether it reports keys of any kind.
    pub fn has_keys(&self) -> bool {
        self.fields().iter().any(|f| f.keys)
    }

    /// Whether it reports a pointer.
    pub fn is_pointer(&self) -> bool {
        self.fields().iter().any(|f| f.pointer)
    }

    /// Whether its pointer says where it points, as a tablet's does, not
    /// how far it moved.
    pub fn is_absolute(&self) -> bool {
        self.fields().iter().any(|f| {
            f.pointer
                && f.flags & flag::RELATIVE == 0
                && (0..u32::from(f.count))
                    .any(|i| matches!(self.usage(f, i), Some(usage::X | usage::Y)))
        })
    }

    /// Whether it has lock lights.
    pub fn has_lights(&self) -> bool {
        !self.lights.is_empty()
    }

    /// The lock lights it has: LED_* bits of radix-input(2).
    pub fn lights(&self) -> u32 {
        self.lights.iter().fold(0, |all, light| all | light.led)
    }

    /// What its Input reports can say, for whoever lists the device: the
    /// keys, the buttons, and how its pointer tells where it is. The
    /// fields of a Touch Pad application are left out: only the touchpad
    /// decoder reads them, as an input device of its own, and a touchpad
    /// that stays a mouse sends its Mouse application's reports instead.
    pub fn says(&self) -> Says {
        let mut says = Says::default();
        for field in self.fields() {
            if self.application_of(field.collection()) == Some(usage::TOUCH_PAD) {
                continue;
            }
            let relative = field.flags & flag::RELATIVE != 0;
            let usages = self.ranges(field).iter().flat_map(|range| {
                (0..range.len().min(RANGE_LOOK)).map(move |index| range.first + index)
            });
            for usage in usages {
                match usage {
                    usage::X | usage::Y if relative => says.moves = true,
                    usage::X | usage::Y => says.points = true,
                    usage::WHEEL => says.wheel = true,
                    usage::AC_PAN => says.pan = true,
                    _ if usage >> 16 == u32::from(page::BUTTON) => {
                        let number = (usage & 0xffff).min(32);
                        says.buttons = says.buttons.max(number as u8);
                    }
                    _ => {
                        // The decoder follows the keys below 256.
                        if let Some(code) = key(usage).filter(|&code| code < 256) {
                            set_key(&mut says.keys, code);
                        }
                    }
                }
            }
        }
        says
    }

    /// The usage of the top-level collection that collection `at` is in,
    /// itself if it is one; `None` for a field in none the parser numbered.
    fn application_of(&self, mut at: Option<u8>) -> Option<Usage> {
        let mut found = None;
        // A parent comes before what it holds, so this ends; the count
        // bounds it all the same.
        for _ in 0..self.collections.len() {
            let Some(collection) = at.and_then(|at| self.collections.get(usize::from(at))) else {
                break;
            };
            found = Some(collection.usage);
            at = collection.parent;
        }
        found
    }

    /// Its top-level collections' usages.
    pub fn applications(&self) -> &[Usage] {
        &self.applications[..self.application_count]
    }

    /// The most bytes an Input report of it takes, with its ID.
    pub fn input_bytes(&self) -> usize {
        let bits = self.reports.iter().map(|r| r.input).max().unwrap_or(0);
        usize::from(bits).div_ceil(8) + usize::from(self.numbered)
    }

    /// The Resolution Multipliers a wheel counts by.
    fn used_multipliers(&self) -> impl Iterator<Item = (usize, &Multiplier)> + '_ {
        self.multipliers[..self.multiplier_count].iter().enumerate().filter(|(_, m)| m.used)
    }

    /// The Feature reports that hold a Resolution Multiplier one of its
    /// wheels counts by, each once: a report's ID, and its length in
    /// bytes without the ID. A driver asks the device for each, has
    /// [`Layout::set_fine`] change it, sends it back, asks again to see
    /// that the device took it ([`Layout::is_fine`]), and tells the
    /// decoder if it did ([`Decoder::fine`]).
    pub fn fine_reports(&self) -> impl Iterator<Item = (u8, usize)> + '_ {
        self.used_multipliers()
            .filter(|&(at, m)| {
                !self.used_multipliers().any(|(e, earlier)| e < at && earlier.report == m.report)
            })
            .map(|(_, m)| {
                let bits = self.reports.iter().find(|r| r.id == m.report).map_or(0, |r| r.feature);
                (m.report, usize::from(bits).div_ceil(8))
            })
    }

    /// Sets every Resolution Multiplier one of its wheels counts by in
    /// the Feature report `id` to its most, in `data`: the report as the
    /// device gave it, without its ID. The report's other values stay as
    /// they are. Returns false, with nothing changed, if the report has
    /// none or `data` is too short for one.
    pub fn set_fine(&self, id: u8, data: &mut [u8]) -> bool {
        let here = || self.used_multipliers().map(|(_, m)| m).filter(|m| m.report == id);
        let fits = |m: &Multiplier| (m.offset + u32::from(m.size)) as usize <= data.len() * 8;
        if here().next().is_none() || !here().all(fits) {
            return false;
        }
        for m in here() {
            put(data, m.offset, m.size, m.most);
        }
        true
    }

    /// Whether every Resolution Multiplier one of its wheels counts by in
    /// the Feature report `id` is at its most in `data`, the report
    /// without its ID: what a device that took the report answers when it
    /// is asked again. False if the report has none or `data` is too
    /// short for one.
    pub fn is_fine(&self, id: u8, data: &[u8]) -> bool {
        let mut here =
            self.used_multipliers().map(|(_, m)| m).filter(|m| m.report == id).peekable();
        here.peek().is_some()
            && here.all(|m| {
                let most = u64::from(m.most) & ((1u64 << m.size) - 1);
                value(data, m.offset, m.size, false).is_some_and(|v| u64::from(v as u32) == most)
            })
    }

    /// Writes into `out` the Output report that lights the lights of
    /// `leds` (LED_* bits of radix-input(2)) and puts the others out.
    /// Returns its report ID and length with the ID, or None if it has no
    /// lights or `out` is too short.
    pub fn lights_report(&self, leds: u32, out: &mut [u8]) -> Option<(u8, usize)> {
        let report = self.lights.first()?.report;
        let skip = usize::from(self.numbered);
        let bits = self.reports.iter().find(|r| r.id == report).map_or(0, |r| r.output);
        let len = usize::from(bits).div_ceil(8) + skip;
        let out = out.get_mut(..len)?;
        out.fill(0);
        if self.numbered {
            out[0] = report;
        }
        for light in self.lights.iter().filter(|l| l.report == report) {
            if leds & light.led != 0 {
                let bit = light.offset as usize;
                out[skip + bit / 8] |= 1 << (bit % 8);
            }
        }
        Some((report, len))
    }
}

impl Field {
    /// The field of a main item of `globals` at bit `offset` of its
    /// report, in `collection`, with no usages yet.
    fn new(globals: &Globals, offset: u32, flags: u16, collection: u8) -> Field {
        let (physical_min, physical_max) = match (globals.physical_min, globals.physical_max) {
            (0, 0) => (globals.logical_min, globals.logical_max),
            extents => extents,
        };
        Field {
            report: globals.report,
            offset,
            size: globals.size as u8,
            count: globals.count as u16,
            flags,
            logical_min: globals.logical_min,
            logical_max: globals.logical_max,
            physical_min,
            physical_max,
            unit: globals.unit,
            unit_exponent: globals.unit_exponent,
            first_usage: 0,
            usage_count: 0,
            keys: false,
            pointer: false,
            collection,
            multiplier: NONE,
        }
    }
}

/// The bits of a main item of `globals`, checked.
fn bits(globals: &Globals) -> Result<u32, Error> {
    globals.size.checked_mul(globals.count).filter(|&b| b <= 0xffff).ok_or(Error::TooLong)
}

/// The value of `size` bits at bit `at` of `data`, sign-extended if
/// `signed`; None past its end, for a short report.
fn value(data: &[u8], at: u32, size: u8, signed: bool) -> Option<i32> {
    let (at, size) = (at as usize, u32::from(size));
    let end = at + size as usize;
    if end > data.len() * 8 || size == 0 {
        return None;
    }
    let mut bits = 0u64;
    for (k, &byte) in data[at / 8..end.div_ceil(8)].iter().enumerate() {
        bits |= u64::from(byte) << (8 * k);
    }
    bits = (bits >> (at % 8)) & ((1u64 << size) - 1);
    if signed && size < 64 && bits & (1 << (size - 1)) != 0 {
        bits |= !0u64 << size;
    }
    Some(bits as i32)
}

/// Writes the low `size` bits of `value` at bit `at` of `data`, which
/// has room for them.
fn put(data: &mut [u8], at: u32, size: u8, value: u32) {
    for bit in 0..u32::from(size) {
        let (byte, mask) = (((at + bit) / 8) as usize, 1u8 << ((at + bit) % 8));
        if value >> bit & 1 != 0 {
            data[byte] |= mask;
        } else {
            data[byte] &= !mask;
        }
    }
}

/// `value` of an absolute axis from `min` to `max`, from 0 to
/// POSITION_MAX.
fn scale(value: i32, min: i32, max: i32) -> u32 {
    if max <= min {
        return 0;
    }
    let from = i64::from(value.clamp(min, max)) - i64::from(min);
    (from * i64::from(POSITION_MAX) / (i64::from(max) - i64::from(min))) as u32
}

/// What a device's Input reports can say ([`Layout::says`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Says {
    /// The keys it has: a bit for each KEY_* code below 256.
    pub keys: [u64; 4],
    /// How many buttons its pointer has, 32 at most.
    pub buttons: u8,
    /// Whether its pointer says how far it moved.
    pub moves: bool,
    /// Whether its pointer says where it points.
    pub points: bool,
    /// Whether it has a wheel.
    pub wheel: bool,
    /// Whether it has a horizontal wheel.
    pub pan: bool,
}

impl Says {
    /// Calls `each` with every key it has.
    pub fn each_key(&self, each: &mut dyn FnMut(u16)) {
        each_key(self.keys, each);
    }
}

/// What a pointer did in one report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointer {
    /// How far it moved: right and down are more.
    pub dx: i32,
    /// Down.
    pub dy: i32,
    /// How far the wheel turned, in 120ths of a detent ([`DETENT`]): away
    /// from the user is more.
    pub wheel: i32,
    /// The horizontal wheel, likewise: right is more.
    pub pan: i32,
    /// Whether it says where it points, in `x` and `y`.
    pub absolute: bool,
    /// Where, from 0 to POSITION_MAX across: left to right.
    pub x: u32,
    /// Top to bottom.
    pub y: u32,
    /// The buttons down: bit `n` for button `n + 1`.
    pub buttons: u32,
}

/// What changed, in the order it is to be told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// A key went down or up.
    Key {
        /// Its KEY_* code.
        code: u16,
        /// Whether it went down.
        down: bool,
    },
    /// The pointer moved, or a button or wheel changed.
    Pointer(Pointer),
}

/// The report IDs whose keys a decoder follows.
const KEY_REPORTS: usize = 8;

/// Turns a device's Input reports into what changed.
#[derive(Clone, Debug)]
pub struct Decoder {
    /// The keys down, a bit per KEY_* code, of each report ID in
    /// `reports`, the first `used`.
    down: [[u64; 4]; KEY_REPORTS],
    reports: [u8; KEY_REPORTS],
    used: usize,
    buttons: u32,
    position: (u32, u32),
    /// The Resolution Multipliers the device took at their most, a bit
    /// for each of the layout's.
    fine: u8,
    /// What the wheel and the horizontal wheel turned that has not made
    /// a 120th of a detent yet, in counts times 120.
    rest: [i32; 2],
}

impl Default for Decoder {
    fn default() -> Decoder {
        Decoder::new()
    }
}

/// Calls `each` with every KEY_* code whose bit is set in `bits`.
fn each_key(bits: [u64; 4], each: &mut dyn FnMut(u16)) {
    for (word, &w) in bits.iter().enumerate() {
        let mut w = w;
        while w != 0 {
            let bit = w.trailing_zeros();
            w &= w - 1;
            each((word * 64) as u16 + bit as u16);
        }
    }
}

fn set_key(bits: &mut [u64; 4], code: u16) {
    bits[usize::from(code / 64)] |= 1 << (code % 64);
}

fn and(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    core::array::from_fn(|i| a[i] & b[i])
}

fn and_not(a: [u64; 4], b: [u64; 4]) -> [u64; 4] {
    core::array::from_fn(|i| a[i] & !b[i])
}

impl Decoder {
    /// A decoder with no key or button down.
    pub const fn new() -> Decoder {
        Decoder {
            down: [[0; 4]; KEY_REPORTS],
            reports: [0; KEY_REPORTS],
            used: 0,
            buttons: 0,
            position: (0, 0),
            fine: 0,
            rest: [0; 2],
        }
    }

    /// The device took its Feature report `id` as [`Layout::set_fine`]
    /// made it: the wheels that count by that report's multipliers count
    /// finer than a detent from here on.
    pub fn fine<A: Allocator + Clone>(&mut self, layout: &Layout<A>, id: u8) {
        for (at, _) in layout.used_multipliers().filter(|(_, m)| m.report == id) {
            self.fine |= 1 << at;
        }
    }

    /// `counts` of a wheel of `field`, in 120ths of a detent; `which` is
    /// 0 for the wheel and 1 for the horizontal one. A wheel whose
    /// multiplier the device took counts that many to a detent, and what
    /// does not make a 120th yet is kept for its next report, so that
    /// nothing a wheel turned is lost to rounding.
    fn detents<A: Allocator + Clone>(
        &mut self,
        layout: &Layout<A>,
        field: &Field,
        which: usize,
        counts: i32,
    ) -> i32 {
        let multiplier = layout.multipliers[..layout.multiplier_count]
            .get(usize::from(field.multiplier))
            .filter(|_| self.fine & 1 << field.multiplier != 0);
        let per = multiplier.map_or(1, |m| i64::from(m.per_detent));
        let total = i64::from(counts) * i64::from(DETENT) + i64::from(self.rest[which]);
        self.rest[which] = (total % per) as i32;
        (total / per).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    /// Where report `id`'s keys are kept, if a place is left for them.
    fn slot(&mut self, id: u8) -> Option<usize> {
        if let Some(at) = self.reports[..self.used].iter().position(|&r| r == id) {
            return Some(at);
        }
        let at = self.used;
        if at == KEY_REPORTS {
            return None;
        }
        self.reports[at] = id;
        self.used += 1;
        Some(at)
    }

    /// Reads the Input report `report` of a device described by `layout`,
    /// telling `out` what changed: the modifiers that went down or up,
    /// then the other keys that went up, then those that went down, then
    /// the pointer.
    pub fn report<A: Allocator + Clone>(
        &mut self,
        layout: &Layout<A>,
        report: &[u8],
        out: &mut dyn FnMut(Input),
    ) {
        let (id, data) = if layout.numbered {
            match report.split_first() {
                Some((&id, rest)) => (id, rest),
                None => return,
            }
        } else {
            (0, report)
        };
        let mut now = [0u64; 4];
        let (mut has_keys, mut rolled_over) = (false, false);
        let mut pointer = Pointer::default();
        let (mut has_pointer, mut has_buttons) = (false, false);
        let (mut x, mut y) = (None, None);
        for field in layout.fields().iter().filter(|f| f.report == id) {
            has_keys |= field.keys;
            has_pointer |= field.pointer;
            let signed = field.logical_min < 0;
            for i in 0..u32::from(field.count) {
                let at = field.offset + i * u32::from(field.size);
                let Some(value) = value(data, at, field.size, signed) else { break };
                if field.flags & flag::VARIABLE == 0 {
                    // An array: the value names the usage that is on.
                    if value < field.logical_min || value > field.logical_max {
                        continue;
                    }
                    let index = value.wrapping_sub(field.logical_min) as u32;
                    match layout.usage(field, index) {
                        Some(usage::ERROR_ROLL_OVER) => rolled_over = true,
                        Some(usage) => {
                            if let Some(code) = key(usage) {
                                set_key(&mut now, code);
                            }
                        }
                        None => {}
                    }
                    continue;
                }
                let Some(usage) = layout.usage(field, i).or_else(|| layout.last_usage(field))
                else {
                    break;
                };
                let relative = field.flags & flag::RELATIVE != 0;
                match usage {
                    usage::X if relative => pointer.dx = pointer.dx.wrapping_add(value),
                    usage::Y if relative => pointer.dy = pointer.dy.wrapping_add(value),
                    usage::X => x = Some(scale(value, field.logical_min, field.logical_max)),
                    usage::Y => y = Some(scale(value, field.logical_min, field.logical_max)),
                    usage::WHEEL => {
                        let turned = self.detents(layout, field, 0, value);
                        pointer.wheel = pointer.wheel.wrapping_add(turned);
                    }
                    usage::AC_PAN => {
                        let turned = self.detents(layout, field, 1, value);
                        pointer.pan = pointer.pan.wrapping_add(turned);
                    }
                    _ if usage >> 16 == u32::from(page::BUTTON) => {
                        has_buttons = true;
                        let n = usage & 0xffff;
                        if (1..=32).contains(&n) && value != 0 {
                            pointer.buttons |= 1 << (n - 1);
                        }
                    }
                    _ => {
                        if value != 0
                            && let Some(code) = key(usage)
                        {
                            set_key(&mut now, code);
                        }
                    }
                }
            }
        }
        if has_keys && let Some(slot) = self.slot(id) {
            let old = self.down[slot];
            if rolled_over {
                // Too many keys down to say which: the others stay as they
                // were.
                now = core::array::from_fn(|i| {
                    now[i] & keys::MODIFIERS[i] | old[i] & !keys::MODIFIERS[i]
                });
            }
            let changed: [u64; 4] = core::array::from_fn(|i| old[i] ^ now[i]);
            each_key(and(changed, keys::MODIFIERS), &mut |code| {
                out(Input::Key { code, down: now[usize::from(code / 64)] & 1 << (code % 64) != 0 });
            });
            let others = and_not(changed, keys::MODIFIERS);
            each_key(and(others, old), &mut |code| out(Input::Key { code, down: false }));
            each_key(and(others, now), &mut |code| out(Input::Key { code, down: true }));
            self.down[slot] = now;
        }
        if has_pointer {
            if !has_buttons {
                pointer.buttons = self.buttons;
            }
            let moved = (x.is_some() || y.is_some()) && {
                let position = (x.unwrap_or(self.position.0), y.unwrap_or(self.position.1));
                let moved = position != self.position;
                self.position = position;
                moved
            };
            pointer.absolute = x.is_some() || y.is_some();
            (pointer.x, pointer.y) = if pointer.absolute { self.position } else { (0, 0) };
            if pointer.dx != 0
                || pointer.dy != 0
                || pointer.wheel != 0
                || pointer.pan != 0
                || pointer.buttons != self.buttons
                || moved
            {
                self.buttons = pointer.buttons;
                out(Input::Pointer(pointer));
            }
        }
    }

    /// Lets go of every key and button down, telling `out`: the device
    /// is gone.
    pub fn release_all(&mut self, out: &mut dyn FnMut(Input)) {
        for slot in 0..self.used {
            let down = core::mem::take(&mut self.down[slot]);
            each_key(and_not(down, keys::MODIFIERS), &mut |code| {
                out(Input::Key { code, down: false });
            });
            each_key(and(down, keys::MODIFIERS), &mut |code| out(Input::Key { code, down: false }));
        }
        if self.buttons != 0 {
            self.buttons = 0;
            out(Input::Pointer(Pointer::default()));
        }
    }
}

/// The boot protocol's keyboard reports (HID 1.11, appendix B.1): the
/// modifiers' eight bits, a byte kept for the maker, and six keys down;
/// and the five lights of its Output report.
pub const BOOT_KEYBOARD: &[u8] = &[
    0x05, 0x01, // Usage Page (Generic Desktop)
    0x09, 0x06, // Usage (Keyboard)
    0xa1, 0x01, // Collection (Application)
    0x05, 0x07, //   Usage Page (Keyboard/Keypad)
    0x19, 0xe0, //   Usage Minimum (Left Control)
    0x29, 0xe7, //   Usage Maximum (Right GUI)
    0x15, 0x00, //   Logical Minimum (0)
    0x25, 0x01, //   Logical Maximum (1)
    0x75, 0x01, //   Report Size (1)
    0x95, 0x08, //   Report Count (8)
    0x81, 0x02, //   Input (Data, Variable, Absolute): the modifiers
    0x95, 0x01, //   Report Count (1)
    0x75, 0x08, //   Report Size (8)
    0x81, 0x01, //   Input (Constant): the byte kept
    0x95, 0x05, //   Report Count (5)
    0x75, 0x01, //   Report Size (1)
    0x05, 0x08, //   Usage Page (LEDs)
    0x19, 0x01, //   Usage Minimum (Num Lock)
    0x29, 0x05, //   Usage Maximum (Kana)
    0x91, 0x02, //   Output (Data, Variable, Absolute): the lights
    0x95, 0x01, //   Report Count (1)
    0x75, 0x03, //   Report Size (3)
    0x91, 0x01, //   Output (Constant)
    0x95, 0x06, //   Report Count (6)
    0x75, 0x08, //   Report Size (8)
    0x15, 0x00, //   Logical Minimum (0)
    0x26, 0xff, 0x00, // Logical Maximum (255)
    0x05, 0x07, //   Usage Page (Keyboard/Keypad)
    0x19, 0x00, //   Usage Minimum (0)
    0x2a, 0xff, 0x00, // Usage Maximum (255)
    0x81, 0x00, //   Input (Data, Array): the keys down
    0xc0, // End Collection
];

/// The boot protocol's mouse reports (HID 1.11, appendix B.2): three
/// buttons, then how far it moved, a byte each way.
pub const BOOT_MOUSE: &[u8] = &[
    0x05, 0x01, // Usage Page (Generic Desktop)
    0x09, 0x02, // Usage (Mouse)
    0xa1, 0x01, // Collection (Application)
    0x09, 0x01, //   Usage (Pointer)
    0xa1, 0x00, //   Collection (Physical)
    0x05, 0x09, //     Usage Page (Button)
    0x19, 0x01, //     Usage Minimum (1)
    0x29, 0x03, //     Usage Maximum (3)
    0x15, 0x00, //     Logical Minimum (0)
    0x25, 0x01, //     Logical Maximum (1)
    0x95, 0x03, //     Report Count (3)
    0x75, 0x01, //     Report Size (1)
    0x81, 0x02, //     Input (Data, Variable, Absolute): the buttons
    0x95, 0x01, //     Report Count (1)
    0x75, 0x05, //     Report Size (5)
    0x81, 0x01, //     Input (Constant)
    0x05, 0x01, //     Usage Page (Generic Desktop)
    0x09, 0x30, //     Usage (X)
    0x09, 0x31, //     Usage (Y)
    0x15, 0x81, //     Logical Minimum (-127)
    0x25, 0x7f, //     Logical Maximum (127)
    0x75, 0x08, //     Report Size (8)
    0x95, 0x02, //     Report Count (2)
    0x81, 0x06, //     Input (Data, Variable, Relative): how far
    0xc0, //   End Collection
    0xc0, // End Collection
];
