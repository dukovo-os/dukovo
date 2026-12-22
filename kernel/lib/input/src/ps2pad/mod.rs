// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Synaptics and Elantech touchpads on the i8042's second port, in their
//! own protocols (ADR 1138): the parts of the driver that touch no
//! hardware.
//!
//! As a mouse such a pad moves the pointer and clicks, and nothing more;
//! in its own protocol it says where each finger is. The kernel's driver
//! (`radix::input::ps2mouse`) owns the port and gives this module a
//! [`Port`], on which [`find`] resets the device and asks it in turn
//! whether it is a Synaptics ([`synaptics`]) or an Elantech
//! ([`elantech`]) touchpad, and turns the pad's protocol on. The questions
//! wait for each answer, so they are written as plain calls ([`command`]);
//! once the pad reports, each byte it sends goes to [`Pad::feed`], which
//! decides alone, on the times the driver gives.
//!
//! A pad reports as a touchpad of section 4.18.1 does, with Linux's type
//! B multi-touch codes ([`fingers`]), so the hub kinds it a TOUCHPAD and
//! windowd's engine reads it as it reads a Precision Touchpad. A
//! TrackPoint behind the pad becomes a device of its own ([`stick`]).
//!
//! Everything a pad may do wrong ends as a mouse: a pad that refuses its
//! protocol is reset again and probed as one (`crate::ps2::Mouse`), and a
//! stream whose packets keep failing their fixed bits, or a pad that
//! resets itself, is probed again from the start ([`Fed::Lost`]). The
//! driver's `Mouse:` log lines say which; the `input-ps2-pads` boot test
//! covers the path through simulated pads ([`sim`]).
//!
//! The numbers are from the public *Synaptics PS/2 TouchPad Interfacing
//! Guide* (PN 511-000275-01) and Linux's `elantech.rst`; where those are
//! silent, the constant names its source beside it.

pub mod command;
pub mod elantech;
pub mod fingers;
pub mod sim;
pub mod stick;
pub mod synaptics;

use crate::device::About;
use crate::ps2::{
    Command, Drops, ENABLE, Failed, Failure, Feed, MOUSE_ID, PACKET_GAP_NS, SELF_TEST_PASSED, Stage,
};
use command::DISABLE;
use elantech::Elantech;
use fingers::Saids;
use synaptics::Synaptics;

/// The second PS/2 port, as the questions to a pad use it.
pub trait Port {
    /// Sends `byte` to the device. Returns false if the controller does
    /// not take it.
    fn send(&mut self, byte: u8) -> bool;

    /// The next byte the device sent and when it came, waiting for it
    /// until `deadline_ns`; `None` once that has passed.
    fn receive(&mut self, deadline_ns: u64) -> Option<(u64, u8)>;

    /// The time now, on the clock of [`Port::receive`]'s times.
    fn now_ns(&self) -> u64;
}

/// What the firmware says of the machine, which a few pads need: the
/// `_HID` of the device ACPI names on the port (Lenovo's top strip,
/// Synaptics' ForcePads), and the machine's maker and product as SMBIOS
/// names them (Fujitsu's Elantech framing, Gigabyte's resolution).
#[derive(Clone, Copy, Debug, Default)]
pub struct Machine<'a> {
    /// The aux device's `_HID`, as `LEN0036`; empty where ACPI names none.
    pub aux_hid: &'a str,
    /// SMBIOS `sys_vendor`.
    pub maker: &'a [u8],
    /// SMBIOS `product_name`.
    pub product: &'a [u8],
}

/// Whose touchpad it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    /// Synaptics, whose pads ask with special commands.
    Synaptics,
    /// Elantech, whose pads ask with 0xF8.
    Elantech,
}

/// Why a device is read as a mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// It answered neither touchpad's question as a pad does.
    NotAPad,
    /// A pad older than what is spoken: Synaptics before version 4 or
    /// without the new absolute packet and extended capabilities;
    /// Elantech versions 1 and 2.
    Old(Maker),
    /// A Synaptics ForcePad, whose button is pressure on the surface.
    ForcePad,
    /// An Elantech version 3 pad whose absolute mode is known to be
    /// broken.
    BrokenAbsolute,
    /// A command of the pad's protocol failed.
    Refused(Maker, Failure),
}

/// What [`find`] found.
#[derive(Clone, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "made once a probe and moved straight into the driver's state, never kept"
)]
pub enum Found {
    /// A touchpad in its own protocol, reporting.
    Pad(Pad),
    /// The device is to be probed as a mouse, for this reason: the probe
    /// resets it again first.
    Mouse(Left),
    /// The reset failed: there is no device to read.
    Failed(Failed),
}

/// Resets the device on `port` and asks whether it is a Synaptics or an
/// Elantech touchpad, in that order; a pad that is one gets its own
/// protocol turned on and reports.
///
/// Not inlined, nor are the protocols' `start`, as each pad is a frame of
/// its own: the kernel holds each function's frame to 2 KiB (ADR 0058).
#[inline(never)]
pub fn find(port: &mut dyn Port, machine: &Machine<'_>) -> Found {
    match command::run(port, Command::reset()) {
        Ok(reply) if reply.bytes() == [SELF_TEST_PASSED, MOUSE_ID] => {}
        Ok(reply) => {
            let mut answer = [0; 2];
            for (to, &byte) in answer.iter_mut().zip(reply.bytes()) {
                *to = byte;
            }
            return Found::Failed(Failed::NotAMouse(answer));
        }
        Err(failure) => return Found::Failed(Failed::Command(Stage::Reset, failure)),
    }
    // A device that fails a question is not that pad; a mouse may refuse
    // what it does not know.
    if let Ok(Some(identity)) = synaptics::identify(port) {
        return started(Synaptics::start(port, identity, machine).map(Pad::Synaptics));
    }
    if let Ok(Some(firmware)) = elantech::knock(port) {
        return started(Elantech::start(port, firmware, machine).map(Pad::Elantech));
    }
    Found::Mouse(Left::NotAPad)
}

fn started(pad: Result<Pad, Left>) -> Found {
    match pad {
        Ok(pad) => Found::Pad(pad),
        Err(left) => Found::Mouse(left),
    }
}

/// What a pad's bytes said, for the driver to hand the hub: a frame of
/// the pad's and one of its TrackPoint's, either of which may be empty.
#[derive(Clone, Debug, Default)]
pub struct Out {
    /// The touchpad's frame.
    pub pad: Saids,
    /// Its TrackPoint's.
    pub stick: Saids,
}

impl Out {
    /// Both frames empty.
    pub fn clear(&mut self) {
        self.pad.clear();
        self.stick.clear();
    }
}

/// What a byte did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fed {
    /// Nothing to hand on yet.
    Quiet,
    /// A packet ended: [`Out`] holds what it said.
    Said,
    /// The pad reset itself or sends what cannot be followed: it no
    /// longer reports, and [`find`] is to probe it again.
    Lost(Feed),
}

/// A touchpad that reports in its own protocol.
#[derive(Clone, Debug)]
pub enum Pad {
    /// A Synaptics pad of version 4 or later.
    Synaptics(Synaptics),
    /// An Elantech pad of version 3 or 4.
    Elantech(Elantech),
}

impl Pad {
    /// What the hub is told of the touchpad, at `place`.
    pub fn about(&self, place: &str) -> About {
        match self {
            Pad::Synaptics(pad) => pad.about(place),
            Pad::Elantech(pad) => pad.about(place),
        }
    }

    /// Whether it has a TrackPoint, whose packets come with its own.
    pub fn has_stick(&self) -> bool {
        match self {
            Pad::Synaptics(pad) => pad.has_stick(),
            Pad::Elantech(pad) => pad.has_stick(),
        }
    }

    /// What the hub is told of its TrackPoint, if it has one.
    pub fn stick(&self, place: &str) -> Option<About> {
        self.has_stick().then(|| stick::about(place))
    }

    /// Whether it gave no resolution, so that its size in millimeters is
    /// a guess.
    pub fn size_guessed(&self) -> bool {
        match self {
            Pad::Synaptics(pad) => pad.size_guessed(),
            Pad::Elantech(pad) => pad.size_guessed(),
        }
    }

    /// Whose pad it is and what kind, in words: `Synaptics touchpad
    /// (image sensor)`, `Elantech touchpad (version 4)`.
    pub fn name(&self) -> &'static str {
        match self {
            Pad::Synaptics(pad) => pad.name(),
            Pad::Elantech(pad) => pad.name(),
        }
    }

    /// The pad sent `byte` at `now_ns`. What a packet that it ends says
    /// is written to `out`, which is cleared first.
    pub fn feed(&mut self, byte: u8, now_ns: u64, out: &mut Out) -> Fed {
        out.clear();
        match self {
            Pad::Synaptics(pad) => pad.feed(byte, now_ns, out),
            Pad::Elantech(pad) => pad.feed(byte, now_ns, out),
        }
    }

    /// When [`Pad::expire`] next has something to do, if it will.
    pub fn deadline_ns(&self) -> Option<u64> {
        match self {
            Pad::Synaptics(pad) => pad.framer.deadline_ns(),
            Pad::Elantech(pad) => pad.framer.deadline_ns(),
        }
    }

    /// It is `now_ns`: [`Fed::Lost`] if the pad reset itself in the middle
    /// of a packet and has sent nothing since.
    pub fn expire(&mut self, now_ns: u64) -> Fed {
        let framer = match self {
            Pad::Synaptics(pad) => &mut pad.framer,
            Pad::Elantech(pad) => &mut pad.framer,
        };
        framer.expire(now_ns).map_or(Fed::Quiet, Fed::Lost)
    }

    /// Lets go of every finger and button, as before the pad is probed
    /// again: writes it to `out`, which is cleared first.
    pub fn release(&mut self, out: &mut Out) {
        out.clear();
        match self {
            Pad::Synaptics(pad) => pad.release(out),
            Pad::Elantech(pad) => pad.release(out),
        }
    }

    /// Has the pad stop reporting, or report again when `on`: it keeps its
    /// protocol meanwhile.
    ///
    /// # Errors
    ///
    /// What the command failed with.
    pub fn set_reporting(&self, port: &mut dyn Port, on: bool) -> Result<(), Failure> {
        command::send(port, &[if on { ENABLE } else { DISABLE }])
    }

    /// Sets the pad back to mouse mode, as firmware and other systems
    /// expect to find it after a restart.
    pub fn to_mouse_mode(&self, port: &mut dyn Port) -> Result<(), Failure> {
        match self {
            Pad::Synaptics(_) => synaptics::to_mouse_mode(port),
            Pad::Elantech(_) => elantech::to_mouse_mode(port),
        }
    }
}

/// The bytes of a pad's packets: six, as both protocols' are.
pub const PACKET_LEN: usize = 6;

/// What [`Framer::feed`] made of a byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framed {
    /// The packet is not whole yet, or the byte was dropped.
    More,
    /// A whole packet that passed its checks.
    Packet([u8; PACKET_LEN]),
    /// The pad reset itself, or [`crate::ps2::DROPS_MAX`] packets were
    /// dropped within a second.
    Lost(Feed),
}

/// Cuts a pad's stream into packets. Each protocol says by its packets'
/// fixed bits whether the bytes so far can be the start of one; where
/// they cannot, the first is dropped and the rest are looked at again
/// from the start, a byte at a time, until they can. A packet whose next
/// byte is more than [`PACKET_GAP_NS`] late is dropped, and 0xAA 0x00
/// where a packet starts is a pad that reset itself, as Linux's psmouse
/// reads it: 0xAA as the last byte of a packet is not.
#[derive(Clone, Debug, Default)]
pub struct Framer {
    bytes: [u8; PACKET_LEN],
    have: usize,
    /// When the last byte came.
    last_ns: u64,
    /// Whether the last byte was 0xAA where a packet starts, which the
    /// protocol's checks may have dropped: a 0x00 next is a reset.
    reset_started: bool,
    drops: Drops,
}

impl Framer {
    /// The pad sent `byte` at `now_ns`; `fits` says whether bytes can
    /// start a packet, given as many as there are so far.
    pub fn feed(&mut self, byte: u8, now_ns: u64, fits: &dyn Fn(&[u8]) -> bool) -> Framed {
        let late = self.have > 0 && now_ns.saturating_sub(self.last_ns) > PACKET_GAP_NS;
        self.last_ns = now_ns;
        if late {
            self.have = 0;
            if self.drops.note(now_ns) {
                self.reset_started = false;
                return Framed::Lost(Feed::Garbled);
            }
        }
        let reset_started =
            core::mem::replace(&mut self.reset_started, self.have == 0 && byte == SELF_TEST_PASSED);
        if self.have == 0 && byte == MOUSE_ID && reset_started {
            return self.reset();
        }
        self.bytes[self.have] = byte;
        self.have += 1;
        if self.bytes[..self.have] == [SELF_TEST_PASSED, MOUSE_ID] {
            return self.reset();
        }
        while self.have > 0 && !fits(&self.bytes[..self.have]) {
            self.bytes.copy_within(1..self.have, 0);
            self.have -= 1;
            if self.drops.note(now_ns) {
                self.have = 0;
                return Framed::Lost(Feed::Garbled);
            }
        }
        if self.have < PACKET_LEN {
            return Framed::More;
        }
        self.have = 0;
        Framed::Packet(self.bytes)
    }

    fn reset(&mut self) -> Framed {
        self.have = 0;
        self.drops.clear();
        Framed::Lost(Feed::Reset)
    }

    /// When the bytes held say the pad reset itself in the middle of a
    /// packet, if nothing more comes: they end with 0xAA 0x00, which a
    /// pad that reports can send too, but a pad that reset sends nothing
    /// after them, where one that reports sends its next byte within
    /// milliseconds.
    pub fn deadline_ns(&self) -> Option<u64> {
        let held = &self.bytes[..self.have];
        held.ends_with(&[SELF_TEST_PASSED, MOUSE_ID])
            .then(|| self.last_ns.saturating_add(PACKET_GAP_NS))
    }

    /// It is `now_ns`: the pad reset itself if [`Framer::deadline_ns`]
    /// has passed.
    pub fn expire(&mut self, now_ns: u64) -> Option<Feed> {
        let at = self.deadline_ns()?;
        (now_ns > at).then(|| {
            self.reset();
            Feed::Reset
        })
    }
}

#[cfg(test)]
mod tests;
