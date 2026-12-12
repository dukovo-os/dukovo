// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What HID devices report, wherever they sit: USB's HID interfaces
//! (ADR 0148) and HID over I2C's devices (ADR 0235), whose reports
//! `radix_hid` decodes.
//!
//! Each interface that reports keys or a pointer is an input device of
//! its own ([`Port`], `crate::input`, ADR 0706). What one report said is
//! handed to the input hub as one frame, with the time of the interrupt
//! that brought the report: the keys that went down or up, how far the
//! pointer moved in the counts the device reported, where a tablet
//! points, the wheels in 120ths of a notch, and the buttons that
//! changed.
//!
//! A mouse whose wheels can count finer than a notch is asked to
//! ([`fine_wheels`]), by the Resolution Multipliers of its report
//! descriptor.
//!
//! A Precision Touchpad (ADR 1131, `radix_hid::touchpad`) is a mouse
//! until it is turned on ([`touchpad_on`]); then its fingers are an
//! input device of their own ([`TouchpadPort`]), in Linux's type B
//! multi-touch events, and its other reports, as a keyboard's in the
//! same device, go on through its [`Port`]. Its driver's thread calls
//! [`TouchpadPort::expire`] by [`TouchpadPort::deadline`], so that a
//! lost lift lets go of the fingers after 100 ms.
//!
//! The bytes of each device's report descriptor are kept as long as the
//! device is ([`keep`]), whether or not anything it reports is read, and
//! shown at `/kernel/bus/hid/devices` ([`crate::fs::sysfs`]), so that a
//! device that misbehaves can be reported with its descriptor, which
//! `hardware inputs --hid` prints. If a descriptor is not there, the
//! driver's log line says why: no memory, or [`MAX_KEPT`] devices'.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::fmt;

use radix_abi::input::{
    ABS_X, ABS_Y, BTN_LEFT, EV_SYN, LED_CAPS_LOCK, LED_CAPSL, LED_NUM_LOCK, LED_NUML,
    LED_SCROLL_LOCK, LED_SCROLLL, POSITION_MAX, REL_HWHEEL_HI_RES, REL_WHEEL_HI_RES, REL_X, REL_Y,
};
use radix_hid::touchpad::{self, Pad, Touchpad};
use radix_hid::{Decoder, Input, Layout, Pointer, usage};
use radix_input::device::padded;
use radix_klog::{TextBuf, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::Mutex;

use crate::input::{self, About, Axis, FRAME_MAX, Said};

/// The buttons a pointer's reports tell of: BTN_LEFT and the fifteen
/// codes after it, as Linux numbers a mouse's.
const BUTTONS: u16 = 16;

/// What its driver knows of a HID interface, for whoever lists the input
/// devices.
pub struct Identity<'a> {
    /// How it is connected: a BUS_* of radix-input(2).
    pub bus: u16,
    /// What it calls itself.
    pub name: &'a str,
    /// Where it is plugged in: `usb-1-2`.
    pub place: &'a str,
    /// Its serial number, or nothing.
    pub serial: &'a str,
    /// Its maker's and its model's numbers, and its version.
    pub vendor: u16,
    pub product: u16,
    pub version: u16,
    /// How many reports a second it asks to be read for, or 0.
    pub rate_hz: u32,
}

/// What a device laid out as `layout` says of itself to the input hub.
fn about(layout: &Layout<Kmalloc>, identity: &Identity<'_>) -> About {
    let says = layout.says();
    let mut about = About::new(identity.bus, identity.name, identity.place);
    about.serial = padded(identity.serial);
    about.vendor = identity.vendor;
    about.product = identity.product;
    about.version = identity.version;
    about.rate_hz = identity.rate_hz;
    says.each_key(&mut |code| {
        about.keys.set(code, true);
    });
    for button in 0..u16::from(says.buttons).min(BUTTONS) {
        about.keys.set(BTN_LEFT + button, true);
    }
    for (has, code) in [
        (says.moves, REL_X),
        (says.moves, REL_Y),
        (says.wheel, REL_WHEEL_HI_RES),
        (says.pan, REL_HWHEEL_HI_RES),
    ] {
        about.moves.set(code, has);
    }
    if says.points {
        // `radix_hid` scales a position to this, whatever the device
        // counts in.
        for code in [ABS_X, ABS_Y] {
            let axis = Axis { code, min: 0, max: POSITION_MAX as i32, ..Axis::default() };
            about.add_axis(axis);
        }
    }
    let lights = layout.lights();
    for (bit, code) in
        [(LED_NUM_LOCK, LED_NUML), (LED_CAPS_LOCK, LED_CAPSL), (LED_SCROLL_LOCK, LED_SCROLLL)]
    {
        about.lights.set(code, lights & bit != 0);
    }
    about
}

/// A HID interface as an input device, until it is dropped: when the
/// interface goes, the device goes, with every key and button it held.
pub struct Port {
    /// Its number in the input hub.
    number: u32,
    /// The buttons its last report had down.
    buttons: u32,
    /// What its report said so far, on the heap: a frame of it is more
    /// than a frame of the kernel's stack is for (ADR 0058).
    said: Vec<Said, Kmalloc>,
}

/// Room for a frame of what a report says; `None`, with a line in the
/// log, if there is no memory for it.
fn frame_room(place: &str) -> Option<Vec<Said, Kmalloc>> {
    let mut said = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    if said.try_reserve_exact(FRAME_MAX).is_err() {
        warn!("HID: {place}: there is no memory for its reports");
        return None;
    }
    Some(said)
}

impl Port {
    /// Adds the interface laid out as `layout` to the input devices.
    /// `None`, with a line in the log, if there is no room for it.
    ///
    /// Not inlined: what the device says of itself is a frame of its own
    /// (ADR 0058).
    #[inline(never)]
    pub fn add(layout: &Layout<Kmalloc>, identity: &Identity<'_>) -> Option<Port> {
        let said = frame_room(identity.place)?;
        let number = input::add(&about(layout, identity))?;
        Some(Port { number, buttons: 0, said })
    }

    /// Its number in the input hub, which names its file,
    /// `/devices/input/N`.
    pub fn number(&self) -> u32 {
        self.number
    }

    /// Reads `report`, an Input report of the interface that came at
    /// `time_ns`, and hands the input hub what it said as one frame.
    pub fn report(
        &mut self,
        decoder: &mut Decoder,
        layout: &Layout<Kmalloc>,
        report: &[u8],
        time_ns: u64,
    ) {
        let mut frame = Frame { number: self.number, time_ns, said: &mut self.said };
        let buttons = &mut self.buttons;
        decoder.report(layout, report, &mut |input| match input {
            Input::Key { code, down } => frame.push(Said::key(code, down)),
            Input::Pointer(pointer) => {
                frame.pointer(&pointer, *buttons);
                *buttons = pointer.buttons;
            }
        });
        frame.send();
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        input::remove(self.number);
    }
}

/// A device's HID layout as its driver keeps it: on the heap, where
/// [`Layout::parse_boxed`] puts it, so that moving it from frame to frame
/// moves only the box (ADR 0058).
pub type BoxedLayout = Box<Layout<Kmalloc>, Kmalloc>;

/// A touchpad turned on, as an input device of its own, until it is
/// dropped.
pub struct TouchpadPort {
    /// Its number in the input hub.
    number: u32,
    /// On the heap, as the frame being read is: they are more than a
    /// frame of the kernel's stack is for (ADR 0058).
    touchpad: Box<Touchpad, Kmalloc>,
    said: Vec<Said, Kmalloc>,
}

/// Adds the touchpad that `pad` lays out to the input devices, and
/// gives its number. Not inlined, as what it says of itself is a frame
/// of its own (ADR 0058).
#[inline(never)]
fn add_touchpad(pad: &Pad, identity: &Identity<'_>) -> Option<u32> {
    input::add(&touchpad_about(pad, identity))
}

/// The decoder of `pad`, on the heap. Not inlined, for the same reason.
#[inline(never)]
fn boxed(pad: Pad) -> Option<Box<Touchpad, Kmalloc>> {
    Box::try_new_in(Touchpad::new(pad), HEAP.with(Flags::MAY_SLEEP)).ok()
}

/// What a touchpad that `pad` lays out says of itself to the input hub.
fn touchpad_about(pad: &Pad, identity: &Identity<'_>) -> About {
    let surface = pad.surface();
    let mut about = About::new(identity.bus, identity.name, identity.place);
    about.serial = padded(identity.serial);
    about.vendor = identity.vendor;
    about.product = identity.product;
    about.version = identity.version;
    about.rate_hz = identity.rate_hz;
    for &code in surface.keys() {
        about.keys.set(code, true);
    }
    for axis in surface.axes() {
        let touchpad::Axis { code, min, max, resolution } = *axis;
        about.add_axis(Axis { code, min, max, resolution, ..Axis::default() });
    }
    for prop in (0..32).filter(|prop| surface.props & (1 << prop) != 0) {
        about.props.set(prop, true);
    }
    about.slots = surface.slots;
    about
}

impl TouchpadPort {
    /// Adds the touchpad that `pad` lays out, which is turned on, to the
    /// input devices. `None`, with a line in the log, if there is no room
    /// for it.
    pub fn add(pad: Pad, identity: &Identity<'_>) -> Option<TouchpadPort> {
        let said = frame_room(identity.place)?;
        let number = add_touchpad(&pad, identity)?;
        let Some(touchpad) = boxed(pad) else {
            warn!("HID: {}: there is no memory for its touchpad", identity.place);
            input::remove(number);
            return None;
        };
        Some(TouchpadPort { number, touchpad, said })
    }

    /// Its number in the input hub, which names its file,
    /// `/devices/input/N`.
    pub fn number(&self) -> u32 {
        self.number
    }

    /// Reads `report`, an Input report of the device that came at
    /// `time_ns`, and hands the input hub each frame it ends. Returns
    /// false if it is not the touchpad's, for its [`Port`] to read.
    pub fn report(&mut self, report: &[u8], time_ns: u64) -> bool {
        let TouchpadPort { number, touchpad, said } = self;
        touchpad.report(report, time_ns, &mut |event| hand_on(*number, said, time_ns, event))
    }

    /// When [`TouchpadPort::expire`] is to be called, while fingers are
    /// down.
    pub fn deadline(&self) -> Option<u64> {
        self.touchpad.deadline()
    }

    /// It is `now_ns`: lets go of every finger if no report has come for
    /// 100 ms while they are down.
    pub fn expire(&mut self, now_ns: u64) {
        let TouchpadPort { number, touchpad, said } = self;
        touchpad.expire(now_ns, &mut |event| hand_on(*number, said, now_ns, event));
    }
}

/// Adds `event` of the touchpad `number` to `said`, and hands the input
/// hub the frame a SYN_REPORT ends, or one that fills `said`.
fn hand_on(number: u32, said: &mut Vec<Said, Kmalloc>, time_ns: u64, event: touchpad::Event) {
    if event.kind == EV_SYN || said.len() == said.capacity() {
        if !said.is_empty() {
            input::frame(number, time_ns, &said[..]);
        }
        said.clear();
    }
    if event.kind != EV_SYN {
        // Room is left above.
        let _ = said.push_within_capacity(Said {
            kind: event.kind,
            code: event.code,
            value: event.value,
        });
    }
}

impl Drop for TouchpadPort {
    fn drop(&mut self) {
        input::remove(self.number);
    }
}

/// Turns on the touchpad that `pad` finds in a HID device laid out as
/// `layout`, as Microsoft's Precision Touchpad collections say: reads its
/// vendor blob once if it has one, as Linux does, and the Feature reports
/// that say how many fingers it tells apart and where its button is,
/// then sets its Input Mode to a touchpad's and its surface and button
/// switches on. Each of those reports is read, changed and sent back; one
/// the device will not give whole is sent from nothing but the ID and the
/// field set, as Linux sends it to any device not known to need the read.
/// `ask` and `buffer` are [`fine_wheels`]'s.
///
/// # Errors
///
/// Why it stays a mouse, in words for the log: it has no Input Mode, its
/// Input Mode report is longer than `buffer`, or it refused it.
#[inline(never)]
pub fn touchpad_on(
    layout: &Layout<Kmalloc>,
    pad: &mut Pad,
    buffer: &mut [u8],
    ask: &mut dyn FnMut(Feature<'_>) -> Option<usize>,
) -> Result<(), &'static str> {
    let [Some(mode), switches @ ..] = pad.on_reports() else {
        if layout.features().len() == radix_hid::MAX_FEATURES {
            return Err("it names no Input Mode among the feature fields the kernel keeps");
        }
        return Err("it has no Input Mode feature");
    };
    let skip = usize::from(layout.numbered());
    let room = |id: u8| layout.feature_len(id) + skip;
    if let Some(id) = pad.blob_report()
        && let Some(bytes) = buffer.get_mut(..room(id))
    {
        // A touchpad that will not give it is turned on all the same.
        let _ = ask(Feature::Get(id, bytes));
    }
    for id in pad.capability_reports().into_iter().flatten() {
        let Some(bytes) = buffer.get_mut(..room(id)) else { continue };
        if let Some(came) = ask(Feature::Get(id, &mut *bytes)) {
            let came = came.min(bytes.len());
            pad.capabilities(id, &bytes[skip.min(came)..came]);
        }
    }
    for (at, id) in core::iter::once(Some(mode)).chain(switches).enumerate() {
        let Some(id) = id else { continue };
        let Some(bytes) = buffer.get_mut(..room(id)) else {
            if at == 0 {
                return Err("its Input Mode report is longer than the kernel reads");
            }
            continue;
        };
        if ask(Feature::Get(id, &mut *bytes)) != Some(bytes.len()) {
            bytes.fill(0);
            if let Some(first) = bytes.first_mut().filter(|_| skip == 1) {
                *first = id;
            }
        }
        let on = pad.set_on(id, &mut bytes[skip..]) && ask(Feature::Set(id, bytes)).is_some();
        // The switches are on until told otherwise: only the mode counts.
        if !on && at == 0 {
            return Err("it refused its Input Mode");
        }
    }
    Ok(())
}

/// The most devices whose report descriptors are kept at once.
pub const MAX_KEPT: usize = 32;

/// The longest place that is kept whole: `usb-1-2.3.4.5.6/0` fits.
const PLACE_LEN: usize = 32;

/// A HID device as `/kernel/bus/hid/devices` names it, as Linux does: its
/// bus, its maker's and its model's numbers, each of four digits, and the
/// number the kernel gave it, which counts from 1 and is never given again.
#[derive(Clone, Copy)]
pub struct Id {
    number: u32,
    bus: u16,
    vendor: u16,
    product: u16,
}

impl Id {
    /// The number the kernel gave the device.
    pub fn number(&self) -> u32 {
        self.number
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04X}:{:04X}:{:04X}.{:04X}", self.bus, self.vendor, self.product, self.number)
    }
}

/// What is kept of one HID device.
pub struct Entry {
    id: Id,
    place: TextBuf<PLACE_LEN>,
    descriptor: Vec<u8, Kmalloc>,
    input: Option<u32>,
}

impl Entry {
    /// The bytes of its report descriptor, as the device gave them.
    pub fn descriptor(&self) -> &[u8] {
        &self.descriptor
    }

    /// Where it is plugged in, as its input device's place says: `usb-1-2/0`.
    pub fn place(&self) -> &str {
        self.place.as_str()
    }

    /// Its input device's number in the input hub, if it is one.
    pub fn input(&self) -> Option<u32> {
        self.input
    }
}

/// The descriptors kept, oldest first.
struct Registry {
    /// The number the next device gets.
    next: u32,
    entries: Vec<Entry, Kmalloc>,
}

static REGISTRY: Mutex<Registry> =
    Mutex::new(Registry { next: 1, entries: Vec::new_in(HEAP.with(Flags::MAY_SLEEP)) });

impl Registry {
    /// Adds a device and its descriptor, and gives the device the next
    /// number.
    fn add(
        &mut self,
        bus: u16,
        ids: (u16, u16),
        place: &str,
        descriptor: Vec<u8, Kmalloc>,
    ) -> Result<u32, &'static str> {
        if self.entries.len() == MAX_KEPT {
            return Err("the descriptors of as many devices are kept already");
        }
        self.entries.try_reserve(1).map_err(|_| "there is no memory for it")?;
        let number = self.next;
        self.next += 1;
        let id = Id { number, bus, vendor: ids.0, product: ids.1 };
        let mut at = TextBuf::new();
        at.push_str(place);
        let _ = self.entries.push_within_capacity(Entry { id, place: at, descriptor, input: None });
        Ok(number)
    }
}

/// A HID device's report descriptor, shown at `/kernel/bus/hid/devices`
/// until this is dropped: a driver keeps it beside the device's [`Port`],
/// and the entry goes when the device does.
pub struct Kept {
    number: u32,
}

impl Kept {
    /// Says that the device is the input device `number`.
    pub fn set_input(&self, number: u32) {
        let mut registry = REGISTRY.lock();
        if let Some(entry) = registry.entries.iter_mut().find(|e| e.id.number == self.number) {
            entry.input = Some(number);
        }
    }

    /// Leaves the entry in place for good, for a device that stays
    /// though no driver uses it.
    pub fn stay(self) {
        core::mem::forget(self);
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let mut registry = REGISTRY.lock();
        if let Some(at) = registry.entries.iter().position(|e| e.id.number == self.number) {
            registry.entries.remove(at);
        }
    }
}

/// Keeps `descriptor`, the report descriptor of the HID device of `bus`
/// (a BUS_* of radix-input(2)) whose maker's and model's numbers are
/// `ids`, plugged in at `place`. `None`, with a line in the log, if there
/// is no room for it: the device is used all the same.
pub fn keep(bus: u16, ids: (u16, u16), place: &str, descriptor: &[u8]) -> Option<Kept> {
    let mut bytes = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    let kept = match radix_mm::bytes::extend(&mut bytes, descriptor) {
        Ok(()) => REGISTRY.lock().add(bus, ids, place, bytes),
        Err(_) => Err("there is no memory for it"),
    };
    match kept {
        Ok(number) => Some(Kept { number }),
        Err(why) => {
            warn!("HID: {place}: its report descriptor is not kept: {why}");
            None
        }
    }
}

/// The ID of the `position`th device kept, oldest first.
pub fn nth(position: usize) -> Option<Id> {
    REGISTRY.lock().entries.get(position).map(|entry| entry.id)
}

/// Calls `read` with the device numbered `number`, if it is still kept.
pub fn with<R>(number: u32, read: impl FnOnce(&Entry) -> R) -> Option<R> {
    let registry = REGISTRY.lock();
    registry.entries.iter().find(|entry| entry.id.number == number).map(read)
}

/// A Feature report asked of a HID interface, or sent to it, as HID over
/// USB carries one: its ID first, if the device numbers its reports.
pub enum Feature<'a> {
    /// The report of this ID is read into these bytes.
    Get(u8, &'a mut [u8]),
    /// These bytes are the report of this ID to send.
    Set(u8, &'a [u8]),
}

/// Asks the wheels of a HID interface laid out as `layout` to count
/// finer than a notch (ADR 0706). Each Feature report that holds a
/// Resolution Multiplier of a wheel's is read, its multipliers are set
/// to their most with its other values as they were, and it is sent
/// back and read again. `decoder` is told of each report the device
/// answers with the multipliers at their most; if it will not say again,
/// that it took the report is enough. A device that refuses any of it
/// is read in whole notches, as it starts. Returns whether a wheel
/// counts finer now.
///
/// `ask` carries a report out: it returns how many bytes of one came, or
/// 0 for one sent, and `None` if the device refused. `buffer` is room
/// for a report with its ID.
pub fn fine_wheels(
    layout: &Layout<Kmalloc>,
    decoder: &mut Decoder,
    buffer: &mut [u8],
    ask: &mut dyn FnMut(Feature<'_>) -> Option<usize>,
) -> bool {
    let skip = usize::from(layout.numbered());
    let mut finer = false;
    for (id, bytes) in layout.fine_reports() {
        let Some(report) = buffer.get_mut(..bytes + skip) else { continue };
        let whole = |came: Option<usize>| came == Some(bytes + skip);
        if !whole(ask(Feature::Get(id, report))) || !layout.set_fine(id, &mut report[skip..]) {
            continue;
        }
        if ask(Feature::Set(id, report)).is_none() {
            continue;
        }
        if !whole(ask(Feature::Get(id, report))) || layout.is_fine(id, &report[skip..]) {
            decoder.fine(layout, id);
            finer = true;
        }
    }
    finer
}

/// What one report said so far, in its port's room for it.
struct Frame<'a> {
    number: u32,
    time_ns: u64,
    said: &'a mut Vec<Said, Kmalloc>,
}

impl Frame<'_> {
    /// Adds `said`; a report that says more than a frame holds is handed
    /// over in parts.
    fn push(&mut self, said: Said) {
        if self.said.len() == self.said.capacity() {
            self.send();
        }
        // Room is left above.
        let _ = self.said.push_within_capacity(said);
    }

    /// Adds what `pointer` did, whose buttons were `buttons` before.
    fn pointer(&mut self, pointer: &Pointer, buttons: u32) {
        for (code, by) in [
            (REL_X, pointer.dx),
            (REL_Y, pointer.dy),
            (REL_WHEEL_HI_RES, pointer.wheel),
            (REL_HWHEEL_HI_RES, pointer.pan),
        ] {
            if by != 0 {
                self.push(Said::moved(code, by));
            }
        }
        if pointer.absolute {
            self.push(Said::at(ABS_X, pointer.x as i32));
            self.push(Said::at(ABS_Y, pointer.y as i32));
        }
        let changed = buttons ^ pointer.buttons;
        for button in (0..BUTTONS).filter(|button| changed & (1 << button) != 0) {
            self.push(Said::key(BTN_LEFT + button, pointer.buttons & (1 << button) != 0));
        }
    }

    /// Hands the input hub what was said, and starts anew.
    fn send(&mut self) {
        if !self.said.is_empty() {
            input::frame(self.number, self.time_ns, &self.said[..]);
            self.said.clear();
        }
    }
}

/// What a device laid out as `layout` is, and where it is read, for the
/// log; and whether anything it reports is read.
pub fn what(layout: &Layout<Kmalloc>) -> (&'static str, bool) {
    let touchpad = layout.applications().contains(&usage::TOUCH_PAD);
    let what = if layout.is_keyboard() {
        "a keyboard, read into /devices/kbd"
    } else if touchpad && layout.is_pointer() {
        // Until it is told to report its fingers, it is its mouse.
        "a touchpad, read as a mouse into /devices/mouse"
    } else if layout.is_pointer() && layout.is_absolute() {
        "a tablet, read into /devices/mouse"
    } else if layout.is_pointer() {
        "a mouse, read into /devices/mouse"
    } else if layout.has_keys() {
        "media keys, read into /devices/kbd"
    } else {
        return ("nothing it reports is read", false);
    };
    (what, true)
}
