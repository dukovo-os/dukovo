// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The PS/2 mouse or touchpad on the i8042 controller's second port
//! (ADRs 1133 and 1138).
//!
//! [`start`] runs a thread, `ps2m`, that decides whether the second port
//! is turned on at all (`radix_input::ps2::aux_wanted`): when ACPI names a
//! present PS/2 mouse, as Linux decides, or `i8042.aux=on` says so, and
//! never with `i8042.aux=off`. Firmware of a laptop whose touchpad is on
//! I2C hides the pad's legacy PS/2 path by naming no mouse, and probing
//! it anyway can give a phantom pointer. The thread waits for ACPI to
//! have loaded the namespace for that, and for the USB controllers to
//! have taken themselves from the firmware (`crate::usb::wait_for_handoff`),
//! whose legacy emulation would otherwise answer the commands in the
//! device's place.
//!
//! Before the mouse knocks, the thread asks whether the device is a
//! Synaptics or an Elantech touchpad (`radix_input::ps2pad::find`), unless
//! `i8042.touchpad=mouse` says not to. A pad's questions are plain calls
//! through [`KernelPort`], which sends a byte and waits for the next one
//! the interrupt queued. A pad that answers is read in its own protocol,
//! its TrackPoint as a device of its own, and is set back to mouse mode
//! at shutdown ([`shutdown`]), so that firmware and the next system find
//! the mouse they expect. Anything else is probed as a mouse.
//!
//! The i8042's interrupt hands each byte the device sends to [`byte`],
//! which queues it with the time of the interrupt and wakes the thread.
//! A mouse's bytes go to `radix_input::ps2::Mouse`, which decides
//! everything (what a byte answers, what a packet says, when a device
//! has reset itself) and tells the thread what to do: send a byte
//! ([`radix_hal::Devices::mouse_send`]), add the device to the input hub
//! once the probe ends, hand a packet over as a frame, or take the device
//! away when it no longer answers.
//!
//! A device that resets itself in the middle of its packets is probed
//! again from the reset. If it comes back as the same kind, it keeps its
//! device numbers, and the buttons and fingers it held are let go first.
//!
//! A kernel started with `selftest=ps2-pad` has the root's file
//! `/kernel/test/ps2-pad` (`super::ps2hook`), which asks the thread
//! ([`ask`]) to put one of `radix_input::ps2pad::sim`'s simulated pads
//! behind the port in place of the device: the thread hands it the bytes
//! it sends and queues its answers as the interrupt queues the device's,
//! and the interrupt drops what the device sends meanwhile.
//!
//! The serial log's `Mouse:` lines say what the port and the probe found.
//! The boot tests that cover it are `input-ps2` and `input-ps2-pads`.

use alloc::boxed::Box;
use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering};

use radix_hal::Devices;
use radix_input::ps2::{
    Event, Failed, Failure, Feed, MOUSE_IDS, Mouse, Packet, Protocol, SAID_MAX, Setting, Stage,
    aux_wanted,
};
use radix_input::ps2pad::sim::{Kind, SimulatedPad};
use radix_input::ps2pad::{self, Fed, Found, Left, Machine, Maker, Out, Pad, Port};
use radix_klog::{TextBuf, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::{Mutex, Once, SpinLock};
use radix_uacpi::Hid;

use super::Said;
use crate::Arch;
use crate::sched::{self, Options, Policy, ThreadRef};

/// How long the thread waits for ACPI to have loaded its namespace.
const ACPI_NS: u64 = 30_000_000_000;
/// How long it waits for the USB controllers to have taken themselves
/// from the firmware.
const HANDOFF_NS: u64 = 5_000_000_000;
/// How often a device that keeps resetting itself is probed again within
/// [`REPROBES_WINDOW_NS`] before it is left alone.
const REPROBES_MAX: u32 = 8;
/// The time [`REPROBES_MAX`] counts within: a mouse behind a KVM switch
/// or a dock resets itself each time it is switched back, which over a
/// day is many times but never this often.
const REPROBES_WINDOW_NS: u64 = 60_000_000_000;
/// Where the device is, for `hardware inputs`.
const PLACE: &str = "ps2-aux";
/// Where a touchpad's TrackPoint is.
const STICK_PLACE: &str = "ps2-aux/trackpoint";
/// How long shutdown waits for the thread to set a touchpad back to
/// mouse mode: a few commands, each answered within milliseconds.
const SHUTDOWN_WAIT_NS: u64 = 1_000_000_000;
/// The longest name of a simulated pad's stream.
pub(super) const STREAM_NAME_MAX: usize = 32;

/// The bytes the interrupt keeps for the thread: far more than a mouse
/// sends before the thread runs.
const QUEUED: usize = 128;

/// The bytes the interrupt took that the thread has not read, with the
/// times they came at.
struct Queue {
    bytes: [(u64, u8); QUEUED],
    /// Where the oldest is, and how many there are.
    first: usize,
    len: usize,
}

impl Queue {
    const fn new() -> Queue {
        Queue { bytes: [(0, 0); QUEUED], first: 0, len: 0 }
    }

    /// Adds a byte; with no room the oldest goes, so that what the thread
    /// reads ends with the newest.
    fn push(&mut self, time_ns: u64, byte: u8) {
        if self.len == QUEUED {
            self.first = (self.first + 1) % QUEUED;
            self.len -= 1;
        }
        self.bytes[(self.first + self.len) % QUEUED] = (time_ns, byte);
        self.len += 1;
    }

    fn pop(&mut self) -> Option<(u64, u8)> {
        let next = (self.len > 0).then(|| self.bytes[self.first])?;
        self.first = (self.first + 1) % QUEUED;
        self.len -= 1;
        Some(next)
    }
}

/// Touched by the interrupt, which may come on any CPU, and the thread.
static QUEUE: SpinLock<Queue> = SpinLock::new(Queue::new());
/// The thread.
static THREAD: Once<ThreadRef> = Once::new();
/// What `i8042.aux` and `i8042.touchpad` said.
static SETTINGS: Once<Settings> = Once::new();
/// Whether the thread reads the port, and so answers asks.
static READING: AtomicBool = AtomicBool::new(false);
/// Whether a simulated pad stands in for the device, whose bytes the
/// interrupt then drops.
static SIMULATING: AtomicBool = AtomicBool::new(false);

/// What the boot flags said.
#[derive(Clone, Copy)]
struct Settings {
    /// `i8042.aux`.
    aux: Setting,
    /// Whether a device is asked whether it is a touchpad: not with
    /// `i8042.touchpad=mouse`.
    touchpads: bool,
}

/// Starts the thread that finds and reads the mouse, with the values of
/// the `i8042.aux` and `i8042.touchpad` flags.
pub fn start(aux: Option<&str>, touchpad: Option<&str>) {
    let setting = Setting::from_flag(aux);
    if setting == Setting::Off {
        info!("Mouse: the second PS/2 port is left off (i8042.aux=off)");
        return;
    }
    let touchpads = match touchpad {
        None => true,
        Some("mouse") => {
            info!(
                "Mouse: a touchpad on the second PS/2 port is read as a mouse (i8042.touchpad=mouse)"
            );
            false
        }
        Some(other) => {
            warn!("Mouse: i8042.touchpad={other} is not a setting; `mouse` is the only one");
            true
        }
    };
    let _ = SETTINGS.set(Settings { aux: setting, touchpads });
    let options = Options::new().policy(Policy::Fair { nice: -5 });
    match sched::spawn("ps2m", run, 0, options) {
        Ok(thread) => {
            let _ = THREAD.set(thread);
        }
        Err(err) => {
            warn!("Mouse: could not start the thread that reads the PS/2 mouse: {err}");
        }
    }
}

/// A byte from the device on the second port, in its interrupt.
fn byte(byte: u8) {
    if SIMULATING.load(Ordering::Acquire) {
        return;
    }
    QUEUE.lock_irq().push(sched::now_ns(), byte);
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
}

/// The oldest byte queued, with its time. The queue's lock is let go
/// before the byte is read.
fn next_byte() -> Option<(u64, u8)> {
    QUEUE.lock_irq().pop()
}

/// Drops what is queued: what came before a probe asks anything is not
/// an answer.
fn drop_queued() {
    while next_byte().is_some() {}
}

/// Sends `byte` to the device, or to the simulated pad that stands in
/// for it, whose answer is queued as the interrupt queues the device's.
/// Returns false if the controller does not take it.
fn send(simulated: &mut Option<SimulatedPad>, byte: u8) -> bool {
    let Some(pad) = simulated else { return Arch::mouse_send(byte) };
    let answer = pad.answer(byte);
    let now = sched::now_ns();
    {
        let mut queue = QUEUE.lock_irq();
        for &answered in answer.as_slice() {
            queue.push(now, answered);
        }
    }
    // The thread is the sender: woken, its next block returns at once, as
    // after the interrupt, so that answers queued after it last read the
    // queue are read.
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
    true
}

/// The port a touchpad's questions go through: the controller, or the
/// simulated pad.
struct KernelPort<'a> {
    simulated: &'a mut Option<SimulatedPad>,
}

impl Port for KernelPort<'_> {
    fn send(&mut self, byte: u8) -> bool {
        send(self.simulated, byte)
    }

    fn receive(&mut self, deadline_ns: u64) -> Option<(u64, u8)> {
        loop {
            if let Some(next) = next_byte() {
                return Some(next);
            }
            if sched::now_ns() >= deadline_ns {
                return None;
            }
            sched::block_until(deadline_ns, "ps2m");
        }
    }

    fn now_ns(&self) -> u64 {
        sched::now_ns()
    }
}

/// What the thread is asked to do besides reading the device.
pub(super) enum Ask {
    /// Put a simulated pad of this kind behind the port, and probe it.
    Simulate(Kind),
    /// Have the simulated pad send its stream of this name.
    Play(TextBuf<STREAM_NAME_MAX>),
    /// Give the port back to the device, and probe it.
    GiveBack,
    /// Set a touchpad back to mouse mode and read the device no more:
    /// the machine shuts down or restarts.
    ShutDown,
    /// Have a touchpad stop reporting, or report again when false: the
    /// machine sleeps, and nothing said by a touch is to be read. A mouse
    /// reports on, as its buttons wake the machine.
    Rest(bool),
}

/// What the thread answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answered {
    /// It did what was asked.
    Done,
    /// No simulated pad stands in for the device.
    NotSimulating,
    /// The simulated pad has no stream of that name.
    NoSuchStream,
}

/// The asks, and the answers, between the asker and the thread.
struct Asking {
    /// The number of the last ask, counted from 1, and the ask, until the
    /// thread takes it.
    number: u64,
    ask: Option<Ask>,
    /// The number of the last ask the thread answered, and its answer.
    answered: (u64, Answered),
}

static ASKING: SpinLock<Asking> =
    SpinLock::new(Asking { number: 0, ask: None, answered: (0, Answered::Done) });
/// One ask at a time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// Whether the thread reads the port: it is on.
pub(super) fn reading() -> bool {
    READING.load(Ordering::Acquire)
}

/// Asks the thread to do `ask`, and waits up to `wait_ns` for its answer.
/// `None` if it does not read the port, or did not answer in time.
pub(super) fn ask(ask: Ask, wait_ns: u64) -> Option<Answered> {
    let thread = THREAD.get().filter(|_| reading())?;
    let _one = ONE_AT_A_TIME.lock();
    let number = {
        let mut asking = ASKING.lock();
        asking.number += 1;
        asking.ask = Some(ask);
        asking.number
    };
    sched::wake(thread);
    let deadline = sched::now_ns().saturating_add(wait_ns);
    loop {
        {
            let mut asking = ASKING.lock();
            if asking.answered.0 == number {
                return Some(asking.answered.1);
            }
            if sched::now_ns() >= deadline {
                // Not left for the thread to do once its asker has gone.
                asking.ask = None;
                return None;
            }
        }
        sched::sleep_ns(1_000_000);
    }
}

/// The ask the thread has not taken, with its number.
fn take_ask() -> Option<(u64, Ask)> {
    let mut asking = ASKING.lock();
    let ask = asking.ask.take()?;
    Some((asking.number, ask))
}

/// Sets a touchpad on the second port back to mouse mode as the machine
/// shuts down or restarts, so that firmware and the next system find the
/// mouse they expect, and stops reading the device.
pub fn shutdown() {
    if reading() && ask(Ask::ShutDown, SHUTDOWN_WAIT_NS).is_none() {
        warn!("Mouse: the thread that reads the PS/2 port did not stop in time");
    }
}

/// Has a touchpad on the second port stop reporting while the machine
/// sleeps, or report again when `rests` is false.
pub fn rest(rests: bool) {
    if reading() && ask(Ask::Rest(rests), SHUTDOWN_WAIT_NS).is_none() {
        warn!("Mouse: the thread that reads the PS/2 port did not answer in time");
    }
}

/// Whether ACPI names a present PS/2 mouse, once it has loaded its
/// namespace; `hid` is set to the first one's `_HID`, which marks a few
/// touchpads. `radix_uacpi::find_devices_of` finds the devices whose
/// `_HID` or `_CID` is one of the IDs and whose `_STA` says they are
/// there, in one walk of the namespace that evaluates each device's IDs
/// once.
fn acpi_names_a_mouse(hid: &mut Option<Hid>) -> bool {
    if !crate::acpi::wait_started(ACPI_NS) {
        return false;
    }
    let mut found = false;
    radix_uacpi::find_devices_of(&MOUSE_IDS, &mut |node| {
        if !found {
            *hid = node.hid();
        }
        found = true;
    });
    found
}

// Every ID is looked for.
const _: () = assert!(MOUSE_IDS.len() <= radix_uacpi::FIND_IDS_MAX);

/// The thread: decides whether the port is on, turns it on, probes the
/// device, then reads it.
fn run(_: usize) {
    let Some(&settings) = SETTINGS.get() else { return };
    // ACPI is asked with `i8042.aux=on` too, for the `_HID` that marks a
    // few touchpads.
    let mut hid = None;
    let acpi = acpi_names_a_mouse(&mut hid);
    if !aux_wanted(settings.aux, acpi) {
        info!("Mouse: ACPI names no PS/2 mouse, so the second PS/2 port stays off");
        return;
    }
    crate::usb::wait_for_handoff(HANDOFF_NS);
    let Some(port) = Arch::start_mouse_port(byte) else {
        info!(
            "Mouse: the second PS/2 port is not on: there is no i8042 controller, or it will not"
        );
        return;
    };
    info!("Mouse: {port} is on");
    let Some(out) = boxed_out() else {
        warn!("Mouse: there is no memory to read the PS/2 port");
        return;
    };
    let mut reading = Reading {
        touchpads: settings.touchpads,
        hid,
        reads: Reads::Nothing,
        mouse: Mouse::new(),
        added: None,
        buttons: 0,
        out,
        reprobes: 0,
        window_ns: 0,
        simulated: None,
    };
    READING.store(true, Ordering::Release);
    reading.probe();
    loop {
        if let Some((number, ask)) = take_ask() {
            let answered = reading.answer(ask);
            ASKING.lock().answered = (number, answered);
        }
        while let Some((time_ns, byte)) = next_byte() {
            reading.take(byte, time_ns);
        }
        reading.expire(sched::now_ns());
        match reading.deadline_ns() {
            Some(at) => sched::block_until(at, "ps2m"),
            None => sched::block("ps2m"),
        }
    }
}

/// Room for what a pad's packets say, on the heap: it is more than a
/// frame of the kernel's stack is for (ADR 0058). Not inlined, for the
/// same reason.
#[inline(never)]
fn boxed_out() -> Option<Box<Out, Kmalloc>> {
    Box::try_new_in(Out::default(), HEAP.with(Flags::MAY_SLEEP)).ok()
}

/// A touchpad's state on the heap. Not inlined, as above.
#[inline(never)]
fn boxed_pad(pad: Pad) -> Option<Box<Pad, Kmalloc>> {
    Box::try_new_in(pad, HEAP.with(Flags::MAY_SLEEP)).ok()
}

/// What reads the device's bytes.
enum Reads {
    /// Nothing: there is no device to read, or the machine shuts down.
    /// Its bytes are dropped.
    Nothing,
    /// [`Reading::mouse`], probing or reading a mouse.
    Mouse,
    /// A touchpad in its own protocol.
    Pad(Box<Pad, Kmalloc>),
}

/// What a probe found.
enum Probed {
    /// A touchpad, reporting in its own protocol.
    Pad(Box<Pad, Kmalloc>),
    /// A device to probe as a mouse.
    Mouse,
    /// No device that answers.
    Nothing,
}

/// What kind of device the hub has, so that a device that comes back
/// the same after a reset keeps its numbers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum What {
    Mouse(Protocol),
    Pad { name: &'static str, stick: bool },
}

/// The devices in the hub: the mouse or touchpad, and a touchpad's
/// TrackPoint.
#[derive(Clone, Copy)]
struct Added {
    what: What,
    number: u32,
    stick: Option<u32>,
}

/// What the thread keeps of the device it reads.
struct Reading {
    /// Whether a device is asked whether it is a touchpad.
    touchpads: bool,
    /// The `_HID` of the PS/2 mouse ACPI names, if it does.
    hid: Option<Hid>,
    reads: Reads,
    /// The mouse's probe and packets, when [`Reads::Mouse`].
    mouse: Mouse,
    added: Option<Added>,
    /// A mouse's buttons down, as `radix_input::ps2::Packet::buttons`.
    buttons: u8,
    /// What a touchpad's last packet said.
    out: Box<Out, Kmalloc>,
    /// How often the device has been probed again since `window_ns`.
    reprobes: u32,
    /// When the first of those probes was, on the kernel's clock.
    window_ns: u64,
    /// The simulated pad that stands in for the device.
    simulated: Option<SimulatedPad>,
}

impl Reading {
    /// Probes the device afresh: as a touchpad first, unless
    /// `i8042.touchpad=mouse` says not to, then as a mouse.
    fn probe(&mut self) {
        drop_queued();
        self.reads = Reads::Nothing;
        let probed = if self.touchpads { self.find_pad() } else { Probed::Mouse };
        match probed {
            Probed::Pad(pad) => self.read_pad(pad),
            Probed::Mouse => {
                self.reads = Reads::Mouse;
                let now = sched::now_ns();
                let event = self.mouse.start(now);
                self.handle(event, now);
            }
            Probed::Nothing => self.remove(),
        }
    }

    /// Asks whether the device is a touchpad, and turns one on. Not
    /// inlined, as what [`ps2pad::find`] gives is a frame of its own
    /// (ADR 0058).
    #[inline(never)]
    fn find_pad(&mut self) -> Probed {
        let machine = Machine {
            aux_hid: self.hid.as_ref().map_or("", Hid::as_str),
            maker: crate::dmi::sys_vendor().unwrap_or_default(),
            product: crate::dmi::product_name().unwrap_or_default(),
        };
        let mut port = KernelPort { simulated: &mut self.simulated };
        match ps2pad::find(&mut port, &machine) {
            Found::Pad(pad) => {
                if let Some(pad) = boxed_pad(pad) {
                    return Probed::Pad(pad);
                }
                warn!("Mouse: there is no memory to read the touchpad; it is read as a mouse");
            }
            Found::Mouse(left) => left_as_mouse(left),
            Found::Failed(failed) => {
                warn!(
                    "Mouse: the device on the second PS/2 port {}; no mouse is read",
                    Why(failed)
                );
                return Probed::Nothing;
            }
        }
        Probed::Mouse
    }

    /// Reads `pad`: the hub has it and its TrackPoint, under the numbers
    /// they had if they come back the same.
    fn read_pad(&mut self, pad: Box<Pad, Kmalloc>) {
        let what = What::Pad { name: pad.name(), stick: pad.has_stick() };
        if self.added.is_some_and(|added| added.what == what) {
            info!("Mouse: the {} came back as it was", pad.name());
        } else {
            self.remove();
            self.added = add_pad(&pad, what);
        }
        self.reads = Reads::Pad(pad);
    }

    /// Hands the byte the device sent at `time_ns` to what reads it.
    fn take(&mut self, byte: u8, time_ns: u64) {
        match &mut self.reads {
            Reads::Nothing => {}
            Reads::Mouse => {
                let event = self.mouse.feed(byte, time_ns);
                self.handle(event, time_ns);
            }
            Reads::Pad(pad) => {
                let fed = pad.feed(byte, time_ns, &mut self.out);
                self.fed(fed, time_ns);
            }
        }
    }

    /// It is `now_ns`: what reads the device does what was waiting for it.
    fn expire(&mut self, now_ns: u64) {
        match &mut self.reads {
            Reads::Nothing => {}
            Reads::Mouse => {
                let event = self.mouse.expire(now_ns);
                self.handle(event, now_ns);
            }
            Reads::Pad(pad) => {
                let fed = pad.expire(now_ns);
                self.fed(fed, now_ns);
            }
        }
    }

    /// When [`Reading::expire`] next has something to do, if it will.
    fn deadline_ns(&self) -> Option<u64> {
        match &self.reads {
            Reads::Nothing => None,
            Reads::Mouse => self.mouse.deadline_ns(),
            Reads::Pad(pad) => pad.deadline_ns(),
        }
    }

    /// Does what a touchpad's byte, which came at `time_ns`, asks.
    fn fed(&mut self, fed: Fed, time_ns: u64) {
        match fed {
            Fed::Quiet => {}
            Fed::Said => say_pad(self.added, &self.out, time_ns),
            Fed::Lost(how) => self.probe_again(how, time_ns),
        }
    }

    /// Does what the mouse's `event`, which came at `time_ns`, asks.
    fn handle(&mut self, event: Event, time_ns: u64) {
        match event {
            Event::Quiet => {}
            Event::Send(byte) => {
                if !send(&mut self.simulated, byte) {
                    warn!(
                        "Mouse: the i8042 controller did not take the byte {byte:#04x} for the mouse"
                    );
                    self.read_nothing();
                }
            }
            Event::Ready(protocol) => self.ready(protocol),
            Event::Packet(packet) => self.say(packet, time_ns),
            Event::NoMouse(failed) => {
                warn!(
                    "Mouse: the device on the second PS/2 port {}; no mouse is read",
                    Why(failed)
                );
                self.read_nothing();
            }
            Event::Lost(how) => self.probe_again(how, time_ns),
        }
    }

    /// The probe found a mouse of `protocol`: the hub has it, under the
    /// number it had if it comes back the same.
    fn ready(&mut self, protocol: Protocol) {
        let what = What::Mouse(protocol);
        if self.added.is_some_and(|added| added.what == what) {
            info!("Mouse: the PS/2 mouse came back as it was");
            return;
        }
        self.remove();
        let Some(number) = super::add(&protocol.about(PLACE)) else { return };
        self.added = Some(Added { what, number, stick: None });
        let what = match protocol {
            Protocol::Plain => "with three buttons",
            Protocol::Wheel => "with three buttons and a wheel",
            Protocol::Explorer => "with five buttons and a wheel",
        };
        info!("Mouse: PS/2 mouse {what} reads into /devices/mouse and /devices/input/{number}");
    }

    /// The device reset itself or sent what cannot be followed: lets go
    /// of the buttons and fingers it held and probes it again. One that
    /// has done so too often within [`REPROBES_WINDOW_NS`] is read as a
    /// mouse from then on if it is a touchpad, as its own protocol may be
    /// what fails, and left alone if it is a mouse.
    fn probe_again(&mut self, how: Feed, time_ns: u64) {
        if self.reprobes == 0 || time_ns.saturating_sub(self.window_ns) > REPROBES_WINDOW_NS {
            self.window_ns = time_ns;
            self.reprobes = 0;
        }
        self.reprobes += 1;
        let device = match self.added.map(|added| added.what) {
            Some(What::Pad { name, .. }) => name,
            _ => "PS/2 mouse",
        };
        if self.reprobes > REPROBES_MAX {
            if matches!(self.reads, Reads::Pad(_)) {
                warn!(
                    "Mouse: the {device} was lost {REPROBES_MAX} times within a minute; it is read as a mouse from now on"
                );
                self.touchpads = false;
                self.reprobes = 0;
                self.release(time_ns);
                self.probe();
            } else {
                warn!(
                    "Mouse: the {device} was lost {REPROBES_MAX} times within a minute; it is left alone"
                );
                self.read_nothing();
            }
            return;
        }
        match how {
            Feed::Reset => info!("Mouse: the {device} reset itself; probing it again"),
            _ => info!("Mouse: the {device} sends what cannot be followed; probing it again"),
        }
        self.release(time_ns);
        self.probe();
    }

    /// Does what the test hook or shutdown asked.
    fn answer(&mut self, ask: Ask) -> Answered {
        match ask {
            Ask::Simulate(kind) => {
                info!("Mouse: a simulated device stands in for the one on the second PS/2 port");
                // Another device stands in: what the hub had of the one
                // before goes, however alike the new one is.
                self.release(sched::now_ns());
                self.remove();
                SIMULATING.store(true, Ordering::Release);
                self.simulated = Some(SimulatedPad::new(kind));
                self.reprobe_at_once();
            }
            Ask::Play(name) => {
                let Some(pad) = &self.simulated else { return Answered::NotSimulating };
                let Some(stream) = pad.stream(name.as_str()) else {
                    return Answered::NoSuchStream;
                };
                let now = sched::now_ns();
                for &byte in stream {
                    self.take(byte, now);
                }
            }
            Ask::GiveBack => {
                if self.simulated.is_some() {
                    info!("Mouse: the second PS/2 port is the device's again");
                    self.release(sched::now_ns());
                    self.remove();
                    self.simulated = None;
                    SIMULATING.store(false, Ordering::Release);
                    self.reprobe_at_once();
                }
            }
            Ask::ShutDown => {
                if let Reads::Pad(pad) = &self.reads {
                    let mut port = KernelPort { simulated: &mut self.simulated };
                    match pad.to_mouse_mode(&mut port) {
                        Ok(()) => info!("Mouse: the touchpad is back in mouse mode"),
                        Err(failure) => warn!(
                            "Mouse: the touchpad {} the return to mouse mode",
                            failure_words(failure)
                        ),
                    }
                }
                // A touchpad in mouse mode sends what its own protocol
                // would take for lost packets and probe again.
                self.reads = Reads::Nothing;
            }
            Ask::Rest(rests) => {
                if rests {
                    self.release(sched::now_ns());
                }
                let Reads::Pad(pad) = &self.reads else { return Answered::Done };
                let mut port = KernelPort { simulated: &mut self.simulated };
                if let Err(failure) = pad.set_reporting(&mut port, !rests) {
                    warn!(
                        "Mouse: the touchpad {} the request to {}",
                        failure_words(failure),
                        if rests { "rest" } else { "report again" }
                    );
                    if !rests {
                        // It may have lost its power, and its protocol.
                        self.reprobe_at_once();
                    }
                }
            }
        }
        Answered::Done
    }

    /// Probes the device again, as asked, and reads the answers to the
    /// probe's questions, which a simulated pad has already queued: the
    /// asker learns of the probe's end.
    fn reprobe_at_once(&mut self) {
        self.reprobes = 0;
        self.probe();
        while let Some((time_ns, byte)) = next_byte() {
            self.take(byte, time_ns);
        }
    }

    /// Hands the hub what the mouse's `packet`, which came at `time_ns`,
    /// says.
    fn say(&mut self, packet: Packet, time_ns: u64) {
        let mut said = [Said::key(0, false); SAID_MAX];
        let count = packet.said(self.buttons, &mut said);
        self.buttons = packet.buttons;
        let Some(added) = self.added else { return };
        if count > 0 {
            super::frame(added.number, time_ns, &said[..count]);
        }
    }

    /// Says the buttons and fingers held are up.
    fn release(&mut self, time_ns: u64) {
        match &mut self.reads {
            Reads::Nothing => {}
            Reads::Mouse => self.say(Packet { buttons: 0, dx: 0, dy: 0, wheel: 0 }, time_ns),
            Reads::Pad(pad) => {
                pad.release(&mut self.out);
                say_pad(self.added, &self.out, time_ns);
            }
        }
    }

    /// Reads nothing more, and takes the devices from the hub.
    fn read_nothing(&mut self) {
        self.reads = Reads::Nothing;
        self.remove();
    }

    /// Takes the devices from the hub, if they are there.
    fn remove(&mut self) {
        if let Some(added) = self.added.take() {
            super::remove(added.number);
            if let Some(stick) = added.stick {
                super::remove(stick);
            }
        }
    }
}

/// Hands the hub what a touchpad's packet, which came at `time_ns`,
/// said in `out`.
fn say_pad(added: Option<Added>, out: &Out, time_ns: u64) {
    let Some(added) = added else { return };
    let pad = out.pad.as_slice();
    if !pad.is_empty() {
        super::frame(added.number, time_ns, pad);
    }
    let stick = out.stick.as_slice();
    if let Some(number) = added.stick
        && !stick.is_empty()
    {
        super::frame(number, time_ns, stick);
    }
}

/// Adds `pad`, which is `what`, and its TrackPoint to the hub. Not
/// inlined, as what it says of itself is a frame of its own (ADR 0058).
#[inline(never)]
fn add_pad(pad: &Pad, what: What) -> Option<Added> {
    let number = super::add(&pad.about(PLACE))?;
    let guessed = if pad.size_guessed() { ", its size taken as 70 by 50 mm" } else { "" };
    info!("Mouse: {} reads into /devices/input/{number}{guessed}", pad.name());
    let stick = if pad.has_stick() { add_stick() } else { None };
    Some(Added { what, number, stick })
}

/// Adds a touchpad's TrackPoint to the hub. Not inlined, as above.
#[inline(never)]
fn add_stick() -> Option<u32> {
    let number = super::add(&ps2pad::stick::about(STICK_PLACE))?;
    info!("Mouse: its TrackPoint reads into /devices/mouse and /devices/input/{number}");
    Some(number)
}

/// Says why a device that answered as a touchpad is read as a mouse.
fn left_as_mouse(left: Left) {
    match left {
        Left::NotAPad => {}
        Left::Old(maker) => info!(
            "Mouse: the {} touchpad is older than the protocol the kernel speaks; it is read as a mouse",
            maker_name(maker)
        ),
        Left::ForcePad => {
            info!("Mouse: the Synaptics ForcePad is read as a mouse");
        }
        Left::BrokenAbsolute => info!(
            "Mouse: the Elantech touchpad's absolute mode is known not to work; it is read as a mouse"
        ),
        Left::Refused(maker, failure) => warn!(
            "Mouse: the {} touchpad {} a command of its protocol; it is read as a mouse",
            maker_name(maker),
            failure_words(failure)
        ),
    }
}

/// Whose touchpad it is.
fn maker_name(maker: Maker) -> &'static str {
    match maker {
        Maker::Synaptics => "Synaptics",
        Maker::Elantech => "Elantech",
    }
}

/// What a device did with a command that failed, in words that a
/// command's name follows.
fn failure_words(failure: Failure) -> &'static str {
    match failure {
        Failure::Silent => "did not acknowledge",
        Failure::NoReply => "did not reply to",
        Failure::Resends => "kept asking for a byte again in",
        Failure::Error => "refused",
    }
}

/// What a probe that found no mouse failed at, in words.
struct Why(Failed);

impl fmt::Display for Why {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Failed::Command(stage, failure) => {
                let stage = match stage {
                    Stage::Reset => "reset",
                    Stage::Wheel => "wheel knock",
                    Stage::Explorer => "five-button knock",
                    Stage::Resolution => "resolution setting",
                    Stage::Rate => "rate setting",
                    Stage::Enable => "start of reporting",
                };
                write!(out, "{} the {stage}", failure_words(failure))
            }
            Failed::NotAMouse([passed, id]) => {
                write!(out, "answered the reset with {passed:#04x} {id:#04x}, as no mouse does")
            }
        }
    }
}
