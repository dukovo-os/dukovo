// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The PS/2 mouse on the i8042 controller's second port (ADR 1133).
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
//! The i8042's interrupt hands each byte the device sends to [`byte`],
//! which queues it with the time of the interrupt and wakes the thread.
//! The thread gives each byte to `radix_input::ps2::Mouse`, which decides
//! everything (what a byte answers, what a packet says, when a device
//! has reset itself) and tells the thread what to do: send a byte
//! ([`radix_hal::Devices::mouse_send`]), add the device to the input hub
//! once the probe ends, hand a packet over as a frame, or take the device
//! away when it no longer answers.
//!
//! A device that resets itself in the middle of its packets is probed
//! again from the reset. If it comes back as the same kind, it keeps its
//! device number, and the buttons it held are let go first.
//!
//! The serial log's `Mouse:` lines say what the port and the probe found.
//! The boot test that covers it is `input-ps2`.

use core::fmt;

use radix_hal::Devices;
use radix_input::ps2::{
    Event, Failed, Failure, Feed, MOUSE_IDS, Mouse, Packet, Protocol, SAID_MAX, Setting, Stage,
    aux_wanted,
};
use radix_klog::{info, warn};
use radix_sync::{Once, SpinLock};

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
/// What `i8042.aux` said.
static SETTING: Once<Setting> = Once::new();

/// Starts the thread that finds and reads the mouse, with the value of
/// the `i8042.aux` flag.
pub fn start(flag: Option<&str>) {
    let setting = Setting::from_flag(flag);
    if setting == Setting::Off {
        info!("Mouse: the second PS/2 port is left off (i8042.aux=off)");
        return;
    }
    let _ = SETTING.set(setting);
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
    QUEUE.lock_irq().push(sched::now_ns(), byte);
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
}

/// Whether ACPI names a present PS/2 mouse, once it has loaded its
/// namespace. `radix_uacpi::find_devices_of` finds the devices whose
/// `_HID` or `_CID` is one of the IDs and whose `_STA` says they are
/// there, in one walk of the namespace that evaluates each device's IDs
/// once.
fn acpi_names_a_mouse() -> bool {
    if !crate::acpi::wait_started(ACPI_NS) {
        return false;
    }
    let mut found = false;
    radix_uacpi::find_devices_of(&MOUSE_IDS, &mut |_| found = true);
    found
}

// Every ID is looked for.
const _: () = assert!(MOUSE_IDS.len() <= radix_uacpi::FIND_IDS_MAX);

/// What the thread keeps of the device it reads.
struct Reading {
    mouse: Mouse,
    /// The device in the input hub: its number and what it is.
    device: Option<(u32, Protocol)>,
    /// The buttons down, as `radix_input::ps2::Packet::buttons`.
    buttons: u8,
    /// How often the device has been probed again since `window_ns`.
    reprobes: u32,
    /// When the first of those probes was, on the kernel's clock.
    window_ns: u64,
}

/// The thread: decides whether the port is on, turns it on, probes the
/// device, then reads it.
fn run(_: usize) {
    let Some(&setting) = SETTING.get() else { return };
    let acpi = setting == Setting::Auto && acpi_names_a_mouse();
    if !aux_wanted(setting, acpi) {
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
    let mut reading =
        Reading { mouse: Mouse::new(), device: None, buttons: 0, reprobes: 0, window_ns: 0 };
    // What came before the probe asks anything is not an answer.
    while QUEUE.lock_irq().pop().is_some() {}
    let event = reading.mouse.start(sched::now_ns());
    if !reading.handle(event, sched::now_ns()) {
        return;
    }
    loop {
        loop {
            let Some((time_ns, byte)) = QUEUE.lock_irq().pop() else { break };
            let event = reading.mouse.feed(byte, time_ns);
            if !reading.handle(event, time_ns) {
                return;
            }
        }
        let now = sched::now_ns();
        let event = reading.mouse.expire(now);
        if !reading.handle(event, now) {
            return;
        }
        match reading.mouse.deadline_ns() {
            Some(at) => sched::block_until(at, "ps2m"),
            None => sched::block("ps2m"),
        }
    }
}

impl Reading {
    /// Does what `event` asks, which came at `time_ns`. Returns false
    /// when the thread has nothing more to read.
    fn handle(&mut self, event: Event, time_ns: u64) -> bool {
        match event {
            Event::Quiet => true,
            Event::Send(byte) => self.send(byte),
            Event::Ready(protocol) => {
                self.ready(protocol);
                true
            }
            Event::Packet(packet) => {
                self.say(packet, time_ns);
                true
            }
            Event::NoMouse(failed) => {
                warn!(
                    "Mouse: the device on the second PS/2 port {}; no mouse is read",
                    Why(failed)
                );
                self.remove();
                false
            }
            Event::Lost(how) => self.probe_again(how, time_ns),
        }
    }

    /// Sends `byte` to the device. Returns false if the controller does
    /// not take it.
    fn send(&mut self, byte: u8) -> bool {
        if Arch::mouse_send(byte) {
            return true;
        }
        warn!("Mouse: the i8042 controller did not take the byte {byte:#04x} for the mouse");
        self.remove();
        false
    }

    /// The probe found a mouse of `protocol`: the hub has it, under the
    /// number it had if it comes back the same.
    fn ready(&mut self, protocol: Protocol) {
        if self.device.is_some_and(|(_, was)| was == protocol) {
            info!("Mouse: the PS/2 mouse came back as it was");
            return;
        }
        self.remove();
        let Some(number) = super::add(&protocol.about(PLACE)) else { return };
        self.device = Some((number, protocol));
        let what = match protocol {
            Protocol::Plain => "with three buttons",
            Protocol::Wheel => "with three buttons and a wheel",
            Protocol::Explorer => "with five buttons and a wheel",
        };
        info!("Mouse: PS/2 mouse {what} reads into /devices/mouse and /devices/input/{number}");
    }

    /// The device reset itself or sent what cannot be followed: lets go
    /// of the buttons it held and probes it again, unless it has done so
    /// too often within [`REPROBES_WINDOW_NS`].
    fn probe_again(&mut self, how: Feed, time_ns: u64) -> bool {
        if self.reprobes == 0 || time_ns.saturating_sub(self.window_ns) > REPROBES_WINDOW_NS {
            self.window_ns = time_ns;
            self.reprobes = 0;
        }
        self.reprobes += 1;
        if self.reprobes > REPROBES_MAX {
            warn!("Mouse: the PS/2 mouse keeps resetting itself; it is left alone");
            self.remove();
            return false;
        }
        match how {
            Feed::Reset => info!("Mouse: the PS/2 mouse reset itself; probing it again"),
            _ => info!("Mouse: the PS/2 mouse sends what cannot be followed; probing it again"),
        }
        self.release_buttons(time_ns);
        while QUEUE.lock_irq().pop().is_some() {}
        let now = sched::now_ns();
        let event = self.mouse.start(now);
        self.handle(event, now)
    }

    /// Hands the hub what `packet`, which came at `time_ns`, says.
    fn say(&mut self, packet: Packet, time_ns: u64) {
        let mut said = [Said::key(0, false); SAID_MAX];
        let count = packet.said(self.buttons, &mut said);
        self.buttons = packet.buttons;
        let Some(&(number, _)) = self.device.as_ref() else { return };
        if count > 0 {
            super::frame(number, time_ns, &said[..count]);
        }
    }

    /// Says the buttons held are up.
    fn release_buttons(&mut self, time_ns: u64) {
        self.say(Packet { buttons: 0, dx: 0, dy: 0, wheel: 0 }, time_ns);
    }

    /// Takes the device from the hub, if it is there.
    fn remove(&mut self) {
        if let Some((number, _)) = self.device.take() {
            super::remove(number);
        }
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
                let failure = match failure {
                    Failure::Silent => "did not acknowledge",
                    Failure::NoReply => "did not reply to",
                    Failure::Resends => "kept asking for a byte again in",
                    Failure::Error => "refused",
                };
                write!(out, "{failure} the {stage}")
            }
            Failed::NotAMouse([passed, id]) => {
                write!(out, "answered the reset with {passed:#04x} {id:#04x}, as no mouse does")
            }
        }
    }
}
