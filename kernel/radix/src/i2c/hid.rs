// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! HID over I2C (Phase 11e, ADR 0235), through `radix_i2c::hid`: a
//! laptop's touchpad, and any keyboard or touchscreen on a DesignWare
//! bus that the ACPI namespace names as `PNP0C50` (or `ACPI0C50`), by its
//! `_HID` or its `_CID`.
//!
//! [`start`] runs once the buses are found, and starts the thread
//! `i2c-hid`, which sets each device up as Linux's `i2c-hid-acpi` and
//! `i2c-hid-core` do: it runs the device's `_PS0`, asks its `_DSM` where
//! its HID descriptor is, reads it, takes the interrupt its `_CRS` names
//! ([`interrupt`]): its own, as a firmware that routes the pin to the
//! I/O APIC gives it, or else a GPIO pin's ([`gpio::request`]), as Linux
//! takes them. It then wakes and resets the device, waits a second at
//! most for the interrupt that says it has, and reads
//! its report descriptor and lays it out (`radix_hid::Layout`). A mouse
//! is asked to count its wheels finer than a notch, with GET_REPORT and
//! SET_REPORT ([`ask_feature`]). A Precision Touchpad (ADR 1131) is
//! turned on with the same requests (`crate::hid::touchpad_on`) and its
//! fingers are read as a touchpad (`crate::hid::TouchpadPort`); one
//! without an Input Mode, or that refuses it, stays a mouse, and the log
//! says which. While its fingers are down the thread wakes when the
//! decoder asks, so that a lift that never came is let go after 100 ms.
//! Under the boot setting
//! `i2c-hid.touchpads=off` a device whose layout has the Touch Pad
//! application is read no further: it is not woken, reset or bound to its
//! interrupt, and has no input device, so that a pad that also answers on
//! PS/2 can be tried there. Its report descriptor is kept all the same.
//!
//! Each device that reports keys or a pointer is an input device
//! (`crate::hid::Port`, ADR 0706), and each device's report descriptor is
//! shown at `/kernel/bus/hid/devices` (`crate::hid::keep`), also when its
//! layout is not one the decoder reads, so that a person can see why.
//! Each interrupt of a device is noted with its time and wakes the
//! thread, which reads the device's input register once, decodes the
//! report (`radix_hid::Decoder`) and hands the input hub what it said as
//! one frame with that time, as USB's HID interfaces do; a
//! level-triggered pin is unmasked once its report is read. A device
//! whose reads fail more than three times in a row is given up, and its
//! input device and its descriptor go.

use alloc::vec::Vec;
use core::ffi::CStr;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use radix_abi::input::BUS_I2C;
use radix_acpi::resources::{self, DeviceInterrupt, GpioUsage, Polarity, Signal};
use radix_hal::Devices;
use radix_hid::touchpad::Pad;
use radix_hid::{Decoder, Layout, usage};
use radix_i2c::hid::{self as protocol, Descriptor, Failed, Input, Reply};
use radix_i2c::{Error, Message};
use radix_klog::{TextBuf, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::Once;

use super::designware::{self, Device};
use crate::hid::{BoxedLayout, Feature, Identity, Kept, Port, TouchpadPort};
use crate::sched::{self, Options, Policy, ThreadRef, wait};
use crate::{Arch, acpi, gpio};

/// The IDs a HID over I2C device has as its `_HID` or `_CID`.
const IDS: [&CStr; 2] = [c"PNP0C50", c"ACPI0C50"];

/// The most devices kept: a bit each in [`PENDING`].
const MAX_HIDS: usize = 4;

/// How long a device has to say it has reset.
const RESET_NS: u64 = 1_000_000_000;

/// Failed reads in a row before a device is given up.
const READ_ERRORS: u8 = 3;

// A thread's buffer holds the room for a Feature report and the room that
// reads it, which is that and two bytes of length.
const _: () = assert!(protocol::MAX_INPUT > 2 * protocol::MAX_SET_FEATURE + 2);

/// The devices found, by their bit in [`PENDING`].
static CANDIDATES: Once<[Option<Device>; MAX_HIDS]> = Once::new();
/// The devices whose interrupts came, waiting for the thread.
static PENDING: AtomicU32 = AtomicU32::new(0);
/// When each device's interrupt last came, on the kernel's clock: the
/// time its report carries.
static CAME_NS: [AtomicU64; MAX_HIDS] = [const { AtomicU64::new(0) }; MAX_HIDS];
/// Each device's global system interrupt, when it has its own and it is
/// level-triggered: masked as it comes, until the device is read.
static GSIS: [AtomicU32; MAX_HIDS] = [const { AtomicU32::new(0) }; MAX_HIDS];
static THREAD: Once<ThreadRef> = Once::new();
/// How long the thread has to have the touchpads rest or wake.
const REST_NS: u64 = 1_000_000_000;

/// Whether the touchpads are to rest, as the machine sleeps, and whether
/// they do.
static REST: AtomicBool = AtomicBool::new(false);
static RESTED: AtomicBool = AtomicBool::new(false);
/// Whether the thread has a touchpad.
static HAS_TOUCHPAD: AtomicBool = AtomicBool::new(false);
/// Whether the thread has set up every device it could.
static SETTLED: AtomicBool = AtomicBool::new(false);
/// Whether the boot setting `i2c-hid.touchpads=off` was given.
static TOUCHPADS_OFF: AtomicBool = AtomicBool::new(false);

/// A device's transfers, on its bus at its address.
#[derive(Clone, Copy)]
struct Target {
    bus: usize,
    address: u16,
    ten_bit: bool,
}

impl Target {
    fn of(device: &Device) -> Target {
        Target { bus: device.bus, address: device.address, ten_bit: device.ten_bit }
    }
}

impl protocol::Device for Target {
    fn transfer(&mut self, messages: &mut [Message<'_>]) -> Result<(), Error> {
        designware::transfer(self.bus, self.address, self.ten_bit, messages)
    }
}

/// A device set up.
struct Hid {
    index: usize,
    device: Device,
    descriptor: Descriptor,
    interrupt: Irq,
    level: bool,
    layout: BoxedLayout,
    decoder: Decoder,
    /// Its input device, if anything it reports is read, until it stops.
    port: Option<Port>,
    /// Its touchpad, if it is one and was turned on, until it stops.
    touchpad: Option<TouchpadPort>,
    /// Its report descriptor, shown until it stops.
    kept: Option<Kept>,
    errors: u8,
    stopped: bool,
}

/// A device's interrupt.
#[derive(Clone, Copy)]
enum Irq {
    /// A GPIO controller's pin.
    Pin(gpio::Interrupt),
    /// A global system interrupt of its own: the pin routed to the I/O
    /// APIC, as Dell's firmware has it when its setup's touchpad
    /// interrupt mode is APIC.
    Gsi(u32),
}

impl Irq {
    /// Lets a level-triggered interrupt come again: a level that is still
    /// active comes at once.
    fn unmask(self) {
        match self {
            Irq::Pin(pin) => pin.unmask(),
            Irq::Gsi(gsi) => Arch::mask_interrupt(gsi, false),
        }
    }
}

/// Why a device is not used.
enum Why {
    NoRegister(radix_uacpi::Error),
    BadRegister(u64),
    Descriptor(u16, Failed),
    NoInterrupt,
    Interrupt(gpio::Failed),
    Gsi(u32),
    Shared(u32),
    Power(Error),
    Report(Failed),
    Layout(radix_hid::Error),
    NoMemory,
    /// It is a touchpad, and the boot setting leaves those alone.
    TouchpadsOff,
}

impl core::fmt::Display for Why {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Why::NoRegister(error) => {
                write!(f, "its _DSM gives no HID descriptor register ({error})")
            }
            Why::BadRegister(value) => {
                write!(f, "its _DSM gives {value:#x} as its HID descriptor register")
            }
            Why::Descriptor(register, Failed::Bus(error)) => {
                write!(f, "its HID descriptor at {register:#06x} could not be read ({error})")
            }
            Why::Report(Failed::Bus(error)) => {
                write!(f, "its report descriptor could not be read ({error})")
            }
            Why::Descriptor(_, failed) | Why::Report(failed) => write!(f, "{failed}"),
            Why::NoInterrupt => f.write_str("its resources name no interrupt"),
            Why::Interrupt(failed) => write!(f, "its interrupt cannot be had: {failed}"),
            Why::Gsi(gsi) => write!(f, "its interrupt {gsi} cannot be routed"),
            Why::Shared(gsi) => write!(f, "its interrupt {gsi} is shared, which it cannot be"),
            Why::Power(error) => write!(f, "it could not be woken and reset ({error})"),
            Why::Layout(error) => write!(f, "{error}"),
            Why::NoMemory => f.write_str("there was no memory for it"),
            Why::TouchpadsOff => {
                f.write_str("it is a touchpad, and i2c-hid.touchpads=off leaves it unpowered")
            }
        }
    }
}

/// Why a read of a device's input register failed.
enum ReadFailed {
    Bus(Error),
    Length(usize),
}

impl core::fmt::Display for ReadFailed {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ReadFailed::Bus(error) => write!(f, "{error}"),
            ReadFailed::Length(length) => {
                write!(f, "a report's length ({length}) is not one its descriptor allows")
            }
        }
    }
}

/// Finds the HID over I2C devices on the buses found, and starts the
/// thread that sets them up and reads them; it leaves the touchpads
/// alone if `touchpads_off`.
pub fn start(touchpads_off: bool) {
    TOUCHPADS_OFF.store(touchpads_off, Ordering::Release);
    // Without the firmware's AML there are no buses, and uACPI is not to
    // be asked.
    if !acpi::running() {
        SETTLED.store(true, Ordering::Release);
        return;
    }
    let mut candidates = [None; MAX_HIDS];
    let mut count = 0;
    for id in IDS {
        radix_uacpi::find_devices(id, &mut |node| {
            designware::devices(&mut |device| {
                let known = candidates[..count].iter().flatten().any(|d: &Device| d.node == node);
                if device.node != node || known {
                    return;
                }
                if count == MAX_HIDS {
                    warn!(
                        "I2C-HID: more devices than the kernel keeps; {} is not used",
                        node.path()
                    );
                    return;
                }
                candidates[count] = Some(*device);
                count += 1;
            });
        });
    }
    if count == 0 {
        SETTLED.store(true, Ordering::Release);
        return;
    }
    CANDIDATES.call_once(|| candidates);
    let options = Options::new().policy(Policy::Fair { nice: -5 });
    if let Err(err) = sched::spawn("i2c-hid", run, 0, options) {
        warn!("I2C-HID: could not start the thread `i2c-hid`: {err}; its devices are not used");
        SETTLED.store(true, Ordering::Release);
    }
}

/// Puts the touchpads to sleep as the machine goes to sleep, or wakes them
/// when `rests` is false, and waits until they are. Other devices go on:
/// a keyboard's keys wake the machine.
pub fn rest(rests: bool) {
    let Some(thread) = THREAD.get().filter(|_| HAS_TOUCHPAD.load(Ordering::Acquire)) else {
        return;
    };
    REST.store(rests, Ordering::Release);
    sched::wake(thread);
    let deadline = sched::now_ns().saturating_add(REST_NS);
    if !wait::wait_until_or_timeout(rested_key(), "i2c-hid", deadline, || {
        RESTED.load(Ordering::Acquire) == rests
    }) {
        warn!("I2C-HID: the touchpads did not answer in time");
    }
}

/// What [`rest`] waits on.
fn rested_key() -> usize {
    &raw const RESTED as usize
}

/// Whether every device found has been set up, or given up.
pub fn settled() -> bool {
    SETTLED.load(Ordering::Acquire)
}

/// Takes device `index`'s interrupt, the one `node`'s `_CRS` names for it
/// ([`resources::device_interrupt`]). Returns it and whether it is
/// level-triggered.
fn interrupt(node: radix_uacpi::Node, index: usize) -> Result<(Irq, bool), Why> {
    node.bytes(c"_CRS", |bytes| match resources::device_interrupt(bytes)? {
        DeviceInterrupt::Own(gsi, signal) => Some(route(index, gsi, signal)),
        DeviceInterrupt::Pin(pin) => {
            let GpioUsage::Interrupt(signal) = pin.usage else { return None };
            Some(
                gpio::request(node, &pin, on_interrupt, index)
                    .map(|pin| (Irq::Pin(pin), !signal.edge))
                    .map_err(Why::Interrupt),
            )
        }
    })
    .ok()
    .flatten()
    .unwrap_or(Err(Why::NoInterrupt))
}

/// Routes global system interrupt `gsi`, which signals as `signal` says,
/// to device `index`: a level-triggered one is masked as it comes. One
/// that other devices share is refused: another's level would have the
/// thread read this device for as long as it lasts.
fn route(index: usize, gsi: u32, signal: Signal) -> Result<(Irq, bool), Why> {
    if signal.shared {
        return Err(Why::Shared(gsi));
    }
    let level = !signal.edge;
    let low = signal.polarity == Polarity::Low;
    let handler: fn(usize) = if level {
        GSIS.get(index).ok_or(Why::Gsi(gsi))?.store(gsi, Ordering::Release);
        on_level_gsi
    } else {
        on_interrupt
    };
    Arch::route_interrupt(gsi, level, low, handler, index).ok_or(Why::Gsi(gsi))?;
    Ok((Irq::Gsi(gsi), level))
}

/// A device's level-triggered interrupt of its own came: it is masked
/// until the thread has read the device, which only then stops asking.
fn on_level_gsi(index: usize) {
    if let Some(gsi) = GSIS.get(index) {
        Arch::mask_interrupt(gsi.load(Ordering::Acquire), true);
    }
    on_interrupt(index);
}

/// A device interrupted: the time is noted, and the thread reads the
/// device.
fn on_interrupt(index: usize) {
    if let Some(came) = CAME_NS.get(index) {
        came.store(sched::now_ns(), Ordering::Release);
    }
    PENDING.fetch_or(1 << index, Ordering::AcqRel);
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
}

/// The thread `i2c-hid`: sets the devices up, then reads each whose
/// interrupt came.
fn run(_: usize) {
    if let Some(me) = sched::current() {
        let _ = THREAD.set(me);
    }
    let Some(candidates) = CANDIDATES.get() else { return };
    let heap = HEAP.with(Flags::MAY_SLEEP);
    let mut buffer: Vec<u8, Kmalloc> = Vec::new_in(heap);
    let mut hids: Vec<Hid, Kmalloc> = Vec::new_in(heap);
    if buffer.try_reserve_exact(protocol::MAX_INPUT).is_err()
        || hids.try_reserve_exact(MAX_HIDS).is_err()
    {
        warn!("I2C-HID: there was no memory for its thread; its devices are not used");
        SETTLED.store(true, Ordering::Release);
        return;
    }
    while buffer.len() < protocol::MAX_INPUT {
        // Room was reserved above.
        let _ = buffer.push_within_capacity(0);
    }
    for (index, device) in candidates.iter().enumerate() {
        let Some(device) = device else { continue };
        match set_up(index, device, &mut buffer) {
            Ok(hid) => {
                let _ = hids.push_within_capacity(hid);
            }
            // Asked for by the person who booted, so no warning.
            Err(why @ Why::TouchpadsOff) => info!(
                "I2C-HID: {} on i2c-{} at {:#04x}: {why}",
                device.node.path(),
                device.bus,
                device.address
            ),
            Err(why) => warn!(
                "I2C-HID: {} on i2c-{} at {:#04x}: {why}; it is not used",
                device.node.path(),
                device.bus,
                device.address
            ),
        }
    }
    SETTLED.store(true, Ordering::Release);
    if hids.is_empty() {
        return;
    }
    HAS_TOUCHPAD.store(hids.iter().any(|hid| hid.touchpad.is_some()), Ordering::Release);
    loop {
        let rests = REST.load(Ordering::Acquire);
        if rests != RESTED.load(Ordering::Relaxed) {
            for hid in hids.iter_mut().filter(|hid| hid.touchpad.is_some()) {
                rest_touchpad(hid, rests, &mut buffer);
            }
            RESTED.store(rests, Ordering::Release);
            wait::wake_all(rested_key());
        }
        let pending = PENDING.swap(0, Ordering::AcqRel);
        for hid in hids.iter_mut().filter(|hid| pending & (1 << hid.index) != 0) {
            serve(hid, &mut buffer);
        }
        let due = touchpads(&mut hids);
        if PENDING.load(Ordering::Acquire) == 0 && REST.load(Ordering::Acquire) == rests {
            match due {
                Some(due) => sched::block_until(due, "i2c-hid"),
                None => sched::block("i2c-hid"),
            }
        }
    }
}

/// Puts the touchpad of `hid` to sleep (SET_POWER), or wakes it and turns
/// it on again, as one that slept may have gone back to being a mouse.
#[inline(never)]
fn rest_touchpad(hid: &mut Hid, rests: bool, buffer: &mut [u8]) {
    let path = hid.device.node.path();
    let mut target = Target::of(&hid.device);
    let mut power = hid.descriptor.set_power(&mut target, !rests);
    if !rests && power == Err(Error::NoDevice) {
        // The first request may only wake it.
        sched::sleep_ns(1_000_000);
        power = hid.descriptor.set_power(&mut target, true);
    }
    if let Err(why) = power {
        warn!(
            "I2C-HID: {path} could not be {}: {why}",
            if rests { "put to sleep" } else { "woken" }
        );
        return;
    }
    if !rests && let Err(why) = turn_on(&hid.descriptor, &mut target, &hid.layout, buffer) {
        warn!("I2C-HID: {path} did not turn on again as a touchpad: {why}");
    }
}

/// Lets go of the fingers of each touchpad that has said nothing for
/// 100 ms while they were down; gives when the next is to be looked at, if
/// any has fingers down.
fn touchpads(hids: &mut [Hid]) -> Option<u64> {
    let now = sched::now_ns();
    let mut next: Option<u64> = None;
    for touchpad in hids.iter_mut().filter_map(|hid| hid.touchpad.as_mut()) {
        touchpad.expire(now);
        if let Some(due) = touchpad.deadline() {
            next = Some(next.map_or(due, |next| next.min(due)));
        }
    }
    next
}

/// Sets up device `index`, `device`, with `buffer` for its input.
#[inline(never)]
fn set_up(index: usize, device: &Device, buffer: &mut [u8]) -> Result<Hid, Why> {
    let node = device.node;
    if node.find("_PS0").is_some()
        && let Err(error) = node.run(c"_PS0")
    {
        warn!("I2C-HID: {}'s _PS0 failed: {error}", node.path());
    }
    let register = node
        .dsm(&protocol::DSM_UUID, protocol::DSM_REVISION, protocol::DSM_FUNCTION)
        .map_err(Why::NoRegister)?;
    let register = u16::try_from(register).map_err(|_| Why::BadRegister(register))?;
    let mut target = Target::of(device);
    let descriptor = Descriptor::read(&mut target, register)
        .map_err(|failed| Why::Descriptor(register, failed))?;
    // Whether it is a touchpad is known only from its report descriptor,
    // which is read before anything wakes the device: the setting wants
    // a touchpad left as the firmware left it.
    let mut early = None;
    if TOUCHPADS_OFF.load(Ordering::Acquire) {
        match read_layout(device, &descriptor, &mut target) {
            Ok((layout, kept)) if layout.applications().contains(&usage::TOUCH_PAD) => {
                // What its descriptor says is what a person who tries it
                // on PS/2 reads of it.
                if let Some(kept) = kept {
                    kept.stay();
                }
                return Err(Why::TouchpadsOff);
            }
            Ok(read) => early = Some(read),
            // Asleep, a device may not answer: it is woken as any other
            // is, and read then. Only a touchpad is left alone.
            Err(Why::Report(_)) => {}
            Err(why) => return Err(why),
        }
    }
    let bit = 1 << index;
    PENDING.fetch_and(!bit, Ordering::AcqRel);
    let (interrupt, level) = interrupt(node, index)?;
    // Some devices sleep so deeply that the first request wakes them
    // without being acknowledged.
    if descriptor.set_power(&mut target, true) == Err(Error::NoDevice) {
        sched::sleep_ns(1_000_000);
    }
    descriptor.set_power(&mut target, true).map_err(Why::Power)?;
    descriptor.reset(&mut target).map_err(Why::Power)?;
    let deadline = sched::now_ns().saturating_add(RESET_NS);
    while PENDING.load(Ordering::Acquire) & bit == 0 && sched::now_ns() < deadline {
        sched::block_until(deadline, "i2c-hid");
    }
    if PENDING.fetch_and(!bit, Ordering::AcqRel) & bit != 0 {
        // What it read after resetting: a length of 0.
        let _ = descriptor.read_input(&mut target, buffer);
        if level {
            interrupt.unmask();
        }
    } else {
        warn!("I2C-HID: {} did not say it had reset; it is read anyway", node.path());
    }
    let (layout, kept) = match early {
        Some(early) => early,
        None => read_layout(device, &descriptor, &mut target)?,
    };
    let (what, read) = crate::hid::what(&layout);
    let touchpad =
        if read { touchpad(device, &descriptor, &mut target, &layout, buffer) } else { None };
    if touchpad.is_none() {
        info!(
            "I2C-HID: {} ({:04x}:{:04x}) on i2c-{} at {:#04x}: {what}",
            node.path(),
            descriptor.vendor,
            descriptor.product,
            device.bus,
            device.address
        );
    }
    let mut decoder = Decoder::new();
    if read && fine_wheels(&descriptor, &mut target, &layout, &mut decoder, buffer) {
        info!("I2C-HID: {}: its wheel counts finer than a notch", node.path());
    }
    let port =
        if read { with_identity(device, &descriptor, |id| Port::add(&layout, id)) } else { None };
    let number = touchpad.as_ref().map(TouchpadPort::number).or(port.as_ref().map(Port::number));
    if let (Some(kept), Some(number)) = (&kept, number) {
        kept.set_input(number);
    }
    Ok(Hid {
        index,
        device: *device,
        descriptor,
        interrupt,
        level,
        layout,
        decoder,
        port,
        touchpad,
        kept,
        errors: 0,
        stopped: false,
    })
}

/// Reads `device`'s report descriptor, keeps it for
/// `/kernel/bus/hid/devices` (`crate::hid::keep`) and lays it out. The
/// entry stays when the layout cannot be read, and what the descriptor
/// says is what shows why.
#[inline(never)]
fn read_layout(
    device: &Device,
    descriptor: &Descriptor,
    target: &mut Target,
) -> Result<(BoxedLayout, Option<Kept>), Why> {
    let heap = HEAP.with(Flags::MAY_SLEEP);
    let length = usize::from(descriptor.report_length);
    let mut bytes: Vec<u8, Kmalloc> = Vec::new_in(heap);
    bytes.try_reserve_exact(length).map_err(|_| Why::NoMemory)?;
    while bytes.len() < length {
        // Room was reserved above.
        let _ = bytes.push_within_capacity(0);
    }
    let report = descriptor.read_report_descriptor(target, &mut bytes).map_err(Why::Report)?;
    let ids = (descriptor.vendor, descriptor.product);
    let kept = crate::hid::keep(BUS_I2C, ids, place_of(device).as_str(), report);
    match Layout::parse_boxed(report, heap) {
        Ok(layout) => Ok((layout, kept)),
        Err(error) => {
            if let Some(kept) = kept {
                kept.stay();
            }
            Err(Why::Layout(error))
        }
    }
}

/// Carries a Feature report of `crate::hid` (`Feature`) to `target` or
/// from it, as HID over I2C does with GET_REPORT and SET_REPORT: the
/// answer `crate::hid::fine_wheels` takes, the number of bytes of a
/// report that came (its ID counted, if it has one), 0 for a report sent,
/// `None` if the device refused or answered with nothing. `scratch` is
/// room for a report and the two bytes of length before it.
fn ask_feature(
    descriptor: &Descriptor,
    target: &mut Target,
    scratch: &mut [u8],
    request: Feature<'_>,
) -> Option<usize> {
    match request {
        Feature::Get(id, report) => {
            let room = scratch.get_mut(..report.len() + 2)?;
            let Ok(Reply::Report(came)) = descriptor.get_feature(target, id, room) else {
                return None;
            };
            // The reply fits the room that `report` and two bytes make.
            report[..came.len()].copy_from_slice(came);
            Some(came.len())
        }
        Feature::Set(id, report) => descriptor.set_feature(target, id, report).ok().map(|()| 0),
    }
}

/// Asks the wheels of the device laid out as `layout` to count finer than
/// a notch (`crate::hid::fine_wheels`), with `buffer` as room for the
/// reports it carries: its first `MAX_SET_FEATURE` bytes for a report, the
/// rest for what [`ask_feature`] reads it from. Returns whether a wheel
/// counts finer now.
#[inline(never)]
fn fine_wheels(
    descriptor: &Descriptor,
    target: &mut Target,
    layout: &Layout<Kmalloc>,
    decoder: &mut Decoder,
    buffer: &mut [u8],
) -> bool {
    let (report, scratch) = buffer.split_at_mut(protocol::MAX_SET_FEATURE);
    let mut ask = |request: Feature<'_>| ask_feature(descriptor, target, scratch, request);
    crate::hid::fine_wheels(layout, decoder, report, &mut ask)
}

/// Where `device` is plugged in, as `i2c-0-002c`: its bus and its
/// address.
fn place_of(device: &Device) -> TextBuf<32> {
    let mut place = TextBuf::new();
    let _ = write!(place, "i2c-{}-{:04x}", device.bus, device.address);
    place
}

/// Turns on the touchpad of `device`, laid out as `layout`, if it is one
/// (`crate::hid::touchpad_on`), and makes it an input device. `None`,
/// with a line in the log if it is a touchpad, if it stays a mouse.
/// `buffer` is room for the Feature reports it asks for; what reads them
/// is on the heap, as the vendor blob and its room are more than `buffer`
/// holds. Not inlined: where its fingers are is a frame of its own (ADR
/// 0058).
#[inline(never)]
fn touchpad(
    device: &Device,
    descriptor: &Descriptor,
    target: &mut Target,
    layout: &Layout<Kmalloc>,
    buffer: &mut [u8],
) -> Option<TouchpadPort> {
    let path = device.node.path();
    let pad = match turn_on(descriptor, target, layout, buffer) {
        Ok(pad) => pad?,
        Err(why) => {
            info!("I2C-HID: {path}: a touchpad that stays a mouse: {why}");
            return None;
        }
    };
    let fingers = pad.surface().slots;
    let touchpad = with_identity(device, descriptor, |identity| TouchpadPort::add(pad, identity))?;
    info!(
        "I2C-HID: {path} ({:04x}:{:04x}) on i2c-{} at {:#04x}: a touchpad of {fingers} fingers, \
         read into /devices/mouse",
        descriptor.vendor, descriptor.product, device.bus, device.address
    );
    Some(touchpad)
}

/// Turns on the touchpad that `layout` lays out (`crate::hid::touchpad_on`),
/// `None` if it lays out none, with `buffer` for the Feature reports.
///
/// # Errors
///
/// Why it stays a mouse, in words for the log.
#[inline(never)]
fn turn_on(
    descriptor: &Descriptor,
    target: &mut Target,
    layout: &Layout<Kmalloc>,
    buffer: &mut [u8],
) -> Result<Option<Pad>, &'static str> {
    let Some(mut pad) = Pad::find(layout) else { return Ok(None) };
    // A GET_REPORT answer: a report as long as `buffer`, after two bytes
    // of length.
    let mut scratch: Vec<u8, Kmalloc> = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    if scratch.try_reserve_exact(buffer.len() + 2).is_err() {
        return Err("there was no memory to turn it on");
    }
    while scratch.len() < buffer.len() + 2 {
        // Room was reserved above.
        let _ = scratch.push_within_capacity(0);
    }
    let mut ask = |request: Feature<'_>| ask_feature(descriptor, target, &mut scratch, request);
    crate::hid::touchpad_on(layout, &mut pad, buffer, &mut ask)?;
    Ok(Some(pad))
}

/// Gives `add` how `device` names itself as an input device: by its
/// place in the ACPI namespace, which is all it has for a name, and found
/// where [`place_of`] says.
fn with_identity<T>(
    device: &Device,
    descriptor: &Descriptor,
    add: impl FnOnce(&Identity<'_>) -> Option<T>,
) -> Option<T> {
    let mut name = TextBuf::<64>::new();
    let _ = write!(name, "{}", device.node.path());
    let place = place_of(device);
    let identity = Identity {
        bus: BUS_I2C,
        name: name.as_str(),
        place: place.as_str(),
        serial: "",
        vendor: descriptor.vendor,
        product: descriptor.product,
        version: descriptor.version,
        // It reports when its pin says so, at no rate it names.
        rate_hz: 0,
    };
    add(&identity)
}

/// Reads `hid`'s input register once, as its interrupt asks, and hands
/// on what its report said, with the interrupt's time.
#[inline(never)]
fn serve(hid: &mut Hid, buffer: &mut [u8]) {
    if hid.stopped {
        return;
    }
    let came_ns = match CAME_NS.get(hid.index).map(|came| came.swap(0, Ordering::AcqRel)) {
        Some(came) if came != 0 => came,
        _ => sched::now_ns(),
    };
    let mut target = Target::of(&hid.device);
    let failed = match hid.descriptor.read_input(&mut target, buffer) {
        Ok(Input::Report(report)) => {
            let touched = hid.touchpad.as_mut().is_some_and(|t| t.report(report, came_ns));
            if !touched && let Some(port) = &mut hid.port {
                port.report(&mut hid.decoder, &hid.layout, report, came_ns);
            }
            None
        }
        Ok(Input::Reset) => None,
        Ok(Input::Bad(length)) => Some(ReadFailed::Length(length)),
        Err(error) => Some(ReadFailed::Bus(error)),
    };
    match failed {
        None => hid.errors = 0,
        Some(why) => {
            hid.errors += 1;
            if hid.errors > READ_ERRORS {
                // Left masked, if its pin is level-triggered.
                hid.stopped = true;
                // Its input devices go, with what they held down, and
                // its descriptor with them.
                hid.port = None;
                hid.touchpad = None;
                hid.kept = None;
                warn!("I2C-HID: {} stopped reporting: {why}", hid.device.node.path());
                return;
            }
        }
    }
    if hid.level {
        hid.interrupt.unmask();
    }
}
