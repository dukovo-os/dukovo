// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Elantech touchpads in their own protocol (ADR 1138), from the protocol
//! description in Linux's documentation
//! (`Documentation/input/devices/elantech.rst`).
//!
//! [`knock`] asks whether the device is an Elantech pad and reads its
//! firmware version, which says the pad's version: 22a speaks versions 3
//! (about 2010 to 2012) and 4 (since). [`Elantech::start`] asks the rest
//! ([`Answers`]), writes the register that turns absolute mode on and
//! turns reporting on.
//!
//! Version 4 sends three kinds of six-byte packet: a status packet says
//! which of five fingers are down, a head packet places one, and a
//! motion packet moves up to two. Version 3 sends one packet for one or
//! three fingers and a head and a tail for two, the corners of a box
//! around them (INPUT_PROP_SEMI_MT). A TrackPoint's packets come in the
//! same stream, told apart by byte 3.

use radix_abi::input::{INPUT_PROP_BUTTONPAD, INPUT_PROP_SEMI_MT};

use super::command::{self, DISABLE, SET_DEFAULTS, SET_SCALING_1_1};
use super::fingers::{Frame, LEFT, RIGHT, Reporter, SLOTS, Shape, Touch};
use super::stick::Stick;
use super::{Fed, Framed, Framer, Left, Machine, Maker, Out, PACKET_LEN, Port};
use crate::device::About;
use crate::ps2::{Command, ENABLE, Failure, SET_RATE};

/// The knock's answers: 0x3C 0x03, then 0xC8 or 0x00.
const KNOCK_ANSWERS: [u32; 2] = [0x3c_03c8, 0x3c_0300];
/// The firmware version, asked as a Synaptics special command is.
const FIRMWARE_VERSION: u8 = 0x01;
/// The questions of a version 3 or 4 pad, each led by 0xF8.
const FIRMWARE_ID: u8 = 0x00;
const CAPABILITIES: u8 = 0x02;
const SAMPLE: u8 = 0x03;
const RESOLUTION: u8 = 0x04;

/// The firmware version's bits: packets have check bits ("CRC
/// enabled"), and the button is under the surface.
const CRC_ENABLED: u32 = 0x4000;
const CLICKPAD: u32 = 0x1000;
/// Capabilities byte 0's bit 7: the pad has a TrackPoint.
const TRACKPOINT: u32 = 1 << 23;
/// A version 3 pad whose sample query answers this in byte 1 has a
/// broken absolute mode (Linux's driver found it).
const BROKEN_SAMPLE: u32 = 0x74;
/// The sample rates a mouse that answers the knock gives as a third byte
/// where a pad gives its firmware's.
const RATES: [u8; 7] = [200, 100, 80, 60, 40, 20, 10];

/// Absolute mode: version 3's register 0x10 (absolute, two-finger auto
/// correction, the hardware's own resolution); version 4's register
/// 0x07.
const REGISTER_V3: u8 = 0x10;
const ABSOLUTE_V3: u8 = 0x0b;
/// Register 0x10 without the hardware's own resolution, for the machines
/// Linux lists whose resolution misbehaves.
const ABSOLUTE_V3_NOMINAL: u8 = 0x01;
const REGISTER_V4: u8 = 0x07;
const ABSOLUTE_V4: u8 = 0x01;
/// Reports a second, as a mouse's.
const RATE: u8 = 100;

/// A version 3 pad's debounce packet, sent while the count of fingers
/// settles: ignored.
const DEBOUNCE: [u8; PACKET_LEN] = [0xc4, 0xff, 0xff, 0x02, 0xff, 0xff];
/// A version 4 motion packet's moves are this many times as far when
/// byte 0's bit 4 is set.
const WEIGHT: i32 = 5;
/// The most traces a finger covers: four bits.
const TRACES_MAX: i32 = 15;
/// The most a TrackPoint moves in a packet; past it is a known firmware
/// fault (Linux's driver drops those packets).
const STICK_MOVE_MAX: i32 = 127;
/// The size taken for a pad that says no resolution: a common pad's.
const GUESSED_MM: (i32, i32) = (70, 50);
const PRESSURE_MAX: i32 = 255;

/// Machines whose pad needs the framing with check bits though its
/// firmware version says otherwise: Fujitsu LIFEBOOKs, by SMBIOS name.
const CRC_MACHINES: [(&[u8], &[u8]); 9] = [
    (b"FUJITSU", b"LIFEBOOK E544"),
    (b"FUJITSU", b"LIFEBOOK E546"),
    (b"FUJITSU", b"LIFEBOOK E547"),
    (b"FUJITSU", b"LIFEBOOK E554"),
    (b"FUJITSU", b"LIFEBOOK E556"),
    (b"FUJITSU", b"LIFEBOOK E557"),
    (b"FUJITSU", b"LIFEBOOK U745"),
    (b"FUJITSU", b"CELSIUS H730"),
    (b"FUJITSU", b"CELSIUS H760"),
];
/// Machines whose version 3 pad misreports with the hardware's own
/// resolution.
const NOMINAL_MACHINES: [(&[u8], &[u8]); 1] = [(b"GIGABYTE", b"U2442")];

/// Knocks: Set Defaults, Disable, Set Scaling 1:1 three times and a
/// Status Request. Returns the pad's firmware version if an Elantech pad
/// answered, `None` if no pad did, or a mouse that answers the knock as
/// some Logitech mice do.
///
/// # Errors
///
/// What a command of the knock failed with.
pub fn knock(port: &mut dyn Port) -> Result<Option<u32>, Failure> {
    let knock = [SET_DEFAULTS, DISABLE, SET_SCALING_1_1, SET_SCALING_1_1, SET_SCALING_1_1];
    command::send(port, &knock)?;
    if !KNOCK_ANSWERS.contains(&command::status(port)?) {
        return Ok(None);
    }
    let firmware = command::synaptics_query(port, FIRMWARE_VERSION)?;
    Ok(is_pad_firmware(firmware).then_some(firmware))
}

/// Whether `firmware` is a pad's firmware version rather than a mouse's
/// answer: a first byte of 0, or a third byte that is a sample rate while
/// the second is not 0, is a mouse's. Later version 4 pads count revisions
/// past 20, so their third byte may be 10 or 20.
fn is_pad_firmware(firmware: u32) -> bool {
    let [_, first, second, third] = firmware.to_be_bytes();
    if first == 0 {
        return false;
    }
    if second == 0 {
        return true;
    }
    if first & 0x0f >= 0x06 && second & 0xaf == 0x0f && third < 40 {
        return true;
    }
    !RATES.contains(&third)
}

/// The pad's version, from its firmware version as Linux decides it:
/// before 0x020030, and 0x020600, version 1; otherwise by the IC body in
/// bits 19-16.
fn version(firmware: u32) -> Option<u8> {
    if firmware < 0x02_0030 || firmware == 0x02_0600 {
        return Some(1);
    }
    match (firmware >> 16) & 0x0f {
        2 | 4 => Some(2),
        5 => Some(3),
        6..=15 => Some(4),
        _ => None,
    }
}

/// Resets a pad, which leaves it in mouse mode.
///
/// # Errors
///
/// What the reset failed with.
pub fn to_mouse_mode(port: &mut dyn Port) -> Result<(), Failure> {
    command::run(port, Command::reset()).map(drop)
}

/// Whether the machine is one of `machines`, which Linux matches by
/// SMBIOS maker and product name, each a part of the name.
fn is_one_of(machine: &Machine<'_>, machines: &[(&[u8], &[u8])]) -> bool {
    let has = |name: &[u8], part: &[u8]| name.windows(part.len()).any(|at| at == part);
    machines
        .iter()
        .any(|(maker, product)| has(machine.maker, maker) && has(machine.product, product))
}

/// What a pad answered its questions with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answers {
    /// The firmware version, which says the pad's version.
    pub firmware: u32,
    /// Byte 0's bit 7: a TrackPoint; bytes 1 and 2: the traces across
    /// and down.
    pub capabilities: u32,
    /// Byte 1 tells a version 3 pad whose absolute mode is broken.
    pub sample: u32,
    /// The firmware ID: the largest X and Y.
    pub firmware_id: u32,
    /// Version 4's resolution, 0 for version 3.
    pub resolution: u32,
}

impl Answers {
    /// Asks a pad of `version` whose firmware version is `firmware` the
    /// rest of its questions.
    ///
    /// # Errors
    ///
    /// What a command of a question failed with.
    pub fn ask(port: &mut dyn Port, firmware: u32, version: u8) -> Result<Answers, Failure> {
        let mut ask = |query| command::elantech_query(port, query);
        Ok(Answers {
            firmware,
            capabilities: ask(CAPABILITIES)?,
            sample: ask(SAMPLE)?,
            firmware_id: ask(FIRMWARE_ID)?,
            // A pad that fails it gave none, which reads as 31 units a
            // millimeter, as Linux takes it.
            resolution: if version == 4 { ask(RESOLUTION).unwrap_or(0) } else { 0 },
        })
    }

    /// The largest X (byte 0's low nibble and byte 1) and Y (its high
    /// nibble and byte 2).
    fn largest(&self) -> (i32, i32) {
        let [_, high, x, y] = self.firmware_id.to_be_bytes();
        let x = (i32::from(high & 0x0f) << 8) | i32::from(x);
        let y = (i32::from(high & 0xf0) << 4) | i32::from(y);
        (x, y)
    }

    /// Version 4's units in a millimeter across and down: byte 1's low
    /// and high nibbles n are (n × 10 + 790) dots an inch.
    fn units_per_mm(&self) -> (i32, i32) {
        let [_, _, both, _] = self.resolution.to_be_bytes();
        let per_mm = |n: u8| (i32::from(n) * 10 + 790) * 10 / 254;
        (per_mm(both & 0x0f), per_mm(both >> 4))
    }
}

/// What a packet is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Status,
    Head,
    Motion,
    Tail,
    Debounce,
    Stick,
}

/// What tells a pad's packets apart: its version, whether they have
/// check bits, and whether some are its TrackPoint's.
#[derive(Clone, Copy, Debug)]
struct Framing {
    /// 3 or 4.
    version: u8,
    crc: bool,
    stick: bool,
}

impl Framing {
    /// Whether `bytes` can start a packet: byte 0's fixed bits, and once
    /// all six have come, a packet of a kind. A pad whose packets have
    /// check bits keeps none fixed in byte 0.
    fn fits(self, bytes: &[u8]) -> bool {
        if let Ok(packet) = <[u8; PACKET_LEN]>::try_from(bytes) {
            return self.kind(packet).is_some();
        }
        if self.crc {
            return true;
        }
        match (self.version, bytes[0] & 0x0c) {
            (4, fixed) => fixed & 0x08 == 0,
            (_, 0x04 | 0x0c) => true,
            // A TrackPoint's byte 0 has its middle button in bit 2.
            (_, 0x00) => self.stick,
            _ => false,
        }
    }

    /// What `packet` is, if it is a packet at all.
    fn kind(self, packet: [u8; PACKET_LEN]) -> Option<Kind> {
        if self.stick && packet[3] & 0x0f == 0x06 {
            return is_stick_packet(packet).then_some(Kind::Stick);
        }
        if self.version == 3 {
            return self.kind_v3(packet);
        }
        let sane = if self.crc {
            packet[3] & 0x08 == 0
        } else {
            packet[0] & 0x08 == 0 && packet[3] & 0x1c == 0x10
        };
        match packet[3] & 0x03 {
            0 if sane => Some(Kind::Status),
            1 if sane => Some(Kind::Head),
            2 if sane => Some(Kind::Motion),
            _ => None,
        }
    }

    /// A version 3 packet's kind. The tail's fixed bits, and the check
    /// bits of either, are Linux's driver's: `elantech.rst` gives only the
    /// head's.
    fn kind_v3(self, packet: [u8; PACKET_LEN]) -> Option<Kind> {
        if packet == DEBOUNCE {
            return Some(Kind::Debounce);
        }
        let (first, fourth) = (packet[0], packet[3]);
        if self.crc {
            return match fourth & 0x09 {
                0x08 => Some(Kind::Head),
                0x09 => Some(Kind::Tail),
                _ => None,
            };
        }
        if first & 0x0c == 0x04 && fourth & 0xcf == 0x02 {
            Some(Kind::Head)
        } else if first & 0x0c == 0x0c && fourth & 0xce == 0x0c {
            Some(Kind::Tail)
        } else {
            None
        }
    }
}

/// An Elantech pad that reports in its own protocol.
#[derive(Clone, Debug)]
pub struct Elantech {
    framing: Framing,
    clickpad: bool,
    /// ABS_MT_TOUCH_MAJOR for each trace a version 4 finger covers.
    trace_width: i32,
    nominal_resolution: bool,
    shape: Shape,
    stick: Option<Stick>,
    /// Cuts its stream into packets.
    pub(super) framer: Framer,
    reporter: Reporter,
    frame: Frame,
    /// A version 3 head packet's place, waiting for its tail.
    head: Option<Touch>,
}

impl Elantech {
    /// Asks the pad whose firmware version is `firmware` the rest of its
    /// questions and turns its own protocol on.
    ///
    /// # Errors
    ///
    /// Why the pad is left as a mouse.
    #[inline(never)]
    pub fn start(
        port: &mut dyn Port,
        firmware: u32,
        machine: &Machine<'_>,
    ) -> Result<Elantech, Left> {
        let Some(version @ (3 | 4)) = version(firmware) else {
            return Err(Left::Old(Maker::Elantech));
        };
        let refused = |failure| Left::Refused(Maker::Elantech, failure);
        let answers = Answers::ask(port, firmware, version).map_err(refused)?;
        let pad = Elantech::new(&answers, machine)?;
        pad.turn_on(port).map_err(refused)?;
        Ok(pad)
    }

    /// The pad that answered `answers`, not yet turned on.
    ///
    /// # Errors
    ///
    /// [`Left::Old`] for versions 1 and 2, [`Left::BrokenAbsolute`] for a
    /// version 3 pad whose absolute mode is broken.
    pub fn new(answers: &Answers, machine: &Machine<'_>) -> Result<Elantech, Left> {
        let Some(version @ (3 | 4)) = version(answers.firmware) else {
            return Err(Left::Old(Maker::Elantech));
        };
        if version == 3 && (answers.sample >> 8) & 0xff == BROKEN_SAMPLE {
            return Err(Left::BrokenAbsolute);
        }
        let (x_max, y_max) = answers.largest();
        let [_, _, traces, _] = answers.capabilities.to_be_bytes();
        let traces = i32::from(traces);
        let trace_width =
            if version == 4 && traces >= 2 && traces <= x_max { x_max / (traces - 1) } else { 0 };
        let resolution = if version == 4 {
            answers.units_per_mm()
        } else {
            (x_max / GUESSED_MM.0, y_max / GUESSED_MM.1)
        };
        let clickpad = answers.firmware & CLICKPAD != 0;
        let mut props = if clickpad { 1 << INPUT_PROP_BUTTONPAD } else { 0 };
        if version == 3 {
            props |= 1 << INPUT_PROP_SEMI_MT;
        }
        let shape = Shape {
            x: (0, x_max),
            y: (0, y_max),
            resolution,
            pressure_max: PRESSURE_MAX,
            major_max: TRACES_MAX * trace_width,
            palms: false,
            slots: if version == 4 { 5 } else { 2 },
            fingers: if version == 4 { 5 } else { 3 },
            buttons: if clickpad { LEFT } else { LEFT | RIGHT },
            props,
        };
        let crc = answers.firmware & CRC_ENABLED != 0 || is_one_of(machine, &CRC_MACHINES);
        let has_stick = answers.capabilities & TRACKPOINT != 0;
        Ok(Elantech {
            framing: Framing { version, crc, stick: has_stick },
            clickpad,
            trace_width,
            nominal_resolution: is_one_of(machine, &NOMINAL_MACHINES),
            reporter: Reporter::new(&shape),
            shape,
            stick: has_stick.then(Stick::new),
            framer: Framer::default(),
            frame: Frame::default(),
            head: None,
        })
    }

    /// Turns absolute mode on, sets the rate and turns reporting on.
    /// Version 4 forgets its register when its rate is set, so it is
    /// written again after.
    fn turn_on(&self, port: &mut dyn Port) -> Result<(), Failure> {
        let version_4 = self.framing.version == 4;
        let absolute = |port: &mut dyn Port| match (version_4, self.nominal_resolution) {
            (true, _) => command::elantech_write(port, true, REGISTER_V4, ABSOLUTE_V4),
            (false, false) => command::elantech_write(port, false, REGISTER_V3, ABSOLUTE_V3),
            (false, true) => command::elantech_write(port, false, REGISTER_V3, ABSOLUTE_V3_NOMINAL),
        };
        absolute(port)?;
        command::send(port, &[SET_RATE, RATE])?;
        if version_4 {
            absolute(port)?;
        }
        command::send(port, &[ENABLE])
    }

    /// What the hub is told of it.
    pub fn about(&self, place: &str) -> About {
        super::fingers::about(self.name(), place, &self.shape)
    }

    /// Whether it has a TrackPoint.
    pub fn has_stick(&self) -> bool {
        self.stick.is_some()
    }

    /// Whether it gave no resolution, so that its size is taken as 70 by
    /// 50 mm: every version 3 pad.
    pub fn size_guessed(&self) -> bool {
        self.framing.version == 3
    }

    /// Its kind, in words.
    pub fn name(&self) -> &'static str {
        if self.framing.version == 4 {
            "Elantech touchpad (version 4)"
        } else {
            "Elantech touchpad (version 3)"
        }
    }

    /// The pad sent `byte` at `now_ns`.
    pub fn feed(&mut self, byte: u8, now_ns: u64, out: &mut Out) -> Fed {
        let framing = self.framing;
        let packet = match self.framer.feed(byte, now_ns, &|bytes| framing.fits(bytes)) {
            Framed::More => return Fed::Quiet,
            Framed::Lost(how) => return Fed::Lost(how),
            Framed::Packet(packet) => packet,
        };
        // `fits` let only packets of a kind through.
        let Some(kind) = framing.kind(packet) else { return Fed::Quiet };
        let changed = match kind {
            Kind::Debounce => false,
            Kind::Stick => {
                self.stick_packet(packet, out);
                return Fed::Said;
            }
            Kind::Status => self.status(packet),
            Kind::Head if framing.version == 4 => self.head_v4(packet),
            Kind::Motion => self.motion(packet),
            Kind::Head | Kind::Tail => self.v3(kind, packet),
        };
        if !changed {
            return Fed::Quiet;
        }
        self.frame.buttons = self.buttons(packet[0]);
        if framing.version == 4 {
            // At most SLOTS.
            self.frame.fingers = self.frame.touches.iter().flatten().count() as u8;
        }
        self.reporter.write(&self.frame, &mut out.pad);
        Fed::Said
    }

    /// Lets go of every finger and button.
    pub fn release(&mut self, out: &mut Out) {
        (self.frame, self.head) = (Frame::default(), None);
        self.reporter.write(&self.frame, &mut out.pad);
        if let Some(stick) = &mut self.stick {
            stick.release(&mut out.stick);
        }
    }

    /// The buttons byte 0 holds down: left and right; a clickpad's one
    /// button is either bit. Bit 2 is fixed at 1 in a pad's packets.
    fn buttons(&self, first: u8) -> u16 {
        match (self.clickpad, first & 0x03) {
            (_, 0) => 0,
            (true, _) => LEFT,
            (false, both) => u16::from(both),
        }
    }

    /// A place: X from byte 1's low nibble and byte 2, Y from byte 4's
    /// low nibble and byte 5, turned over since the pad counts upward;
    /// pressure from the high nibbles of bytes 1 and 4.
    fn place(&self, packet: [u8; PACKET_LEN]) -> Touch {
        let x = (i32::from(packet[1] & 0x0f) << 8) | i32::from(packet[2]);
        let y = (i32::from(packet[4] & 0x0f) << 8) | i32::from(packet[5]);
        let pressure = i32::from(packet[1] & 0xf0) | i32::from(packet[4] >> 4);
        Touch { x, y: self.shape.y.1 - y, pressure, major: 0, palm: false }
    }

    /// A version 4 status packet: a finger byte 1's low five bits do not
    /// name lifts. Returns whether anything changed.
    fn status(&mut self, packet: [u8; PACKET_LEN]) -> bool {
        for (slot, touch) in self.frame.touches.iter_mut().enumerate() {
            if packet[1] & (1 << slot) == 0 {
                *touch = None;
            }
        }
        true
    }

    /// A version 4 head packet: one finger's place, and the traces it
    /// covers in byte 0's high nibble. A finger number past the slots is
    /// dropped.
    fn head_v4(&mut self, packet: [u8; PACKET_LEN]) -> bool {
        let Some(slot) = finger(packet[3]) else { return false };
        let traces = i32::from(packet[0] >> 4);
        self.frame.touches[slot] =
            Some(Touch { major: traces * self.trace_width, ..self.place(packet) });
        true
    }

    /// A version 4 motion packet: bytes 1 and 2 move the finger byte 0
    /// names, bytes 4 and 5 the one byte 3 names, by signed bytes.
    fn motion(&mut self, packet: [u8; PACKET_LEN]) -> bool {
        let weight = if packet[0] & 0x10 != 0 { WEIGHT } else { 1 };
        let ((x_min, x_max), (y_min, y_max)) = (self.shape.x, self.shape.y);
        for (named, right, up) in
            [(packet[0], packet[1], packet[2]), (packet[3], packet[4], packet[5])]
        {
            let Some(slot) = finger(named) else { continue };
            let Some(touch) = &mut self.frame.touches[slot] else { continue };
            touch.x = (touch.x + i32::from(right as i8) * weight).clamp(x_min, x_max);
            touch.y = (touch.y - i32::from(up as i8) * weight).clamp(y_min, y_max);
        }
        true
    }

    /// A version 3 packet: byte 0's two high bits count the fingers. Two
    /// fingers come as a head and a tail, the corners of a box; three
    /// as one place, their middle.
    fn v3(&mut self, kind: Kind, packet: [u8; PACKET_LEN]) -> bool {
        let fingers = packet[0] >> 6;
        let place = self.place(packet);
        let touches = match (fingers, kind, self.head) {
            (2, Kind::Head, _) => {
                self.head = Some(place);
                return false;
            }
            (0, ..) => [None, None],
            (2, Kind::Tail, Some(head)) => {
                let low = Touch { x: head.x.min(place.x), y: head.y.min(place.y), ..head };
                let high = Touch { x: head.x.max(place.x), y: head.y.max(place.y), ..place };
                [Some(low), Some(high)]
            }
            _ => [Some(place), None],
        };
        self.head = None;
        self.frame.touches[..2].copy_from_slice(&touches);
        self.frame.fingers = fingers;
        true
    }

    /// A TrackPoint packet: a nine-bit signed move each way, its top bit
    /// in byte 0 (X bit 4, Y bit 5) and its low eight in bytes 4 and 5;
    /// its buttons in byte 0's low bits.
    fn stick_packet(&mut self, packet: [u8; PACKET_LEN], out: &mut Out) {
        let Some(stick) = &mut self.stick else { return };
        let signed = |low: u8, negative: bool| i32::from(low) - if negative { 256 } else { 0 };
        let dx = signed(packet[4], packet[0] & 0x10 != 0);
        let up = signed(packet[5], packet[0] & 0x20 != 0);
        if dx.abs() > STICK_MOVE_MAX || up.abs() > STICK_MOVE_MAX {
            return;
        }
        stick.moved(packet[0] & 0x07, dx, -up, &mut out.stick);
    }
}

/// The slot of the finger a version 4 packet names in its three high
/// bits, one more than the finger's number.
fn finger(named: u8) -> Option<usize> {
    let slot = usize::from(named >> 5).checked_sub(1)?;
    (slot < SLOTS).then_some(slot)
}

/// Whether a packet whose byte 3 says it is a TrackPoint's has the fixed
/// bits Linux checks (`elantech_report_trackpoint`'s four patterns):
/// byte 0 holds the X sign in bit 4 and the Y sign in bit 5, bytes 1 and
/// 2 hold only the X and Y signs turned over, and byte 3 both again, Y's
/// in bit 5 and X's in bit 4. `elantech.rst` gives byte 0's two the other
/// way round; Linux's patterns, which real TrackPoints pass, win.
fn is_stick_packet(packet: [u8; PACKET_LEN]) -> bool {
    let [first, x_sign, y_sign, fourth, _, _] = packet;
    let (x_negative, y_negative) = (first & 0x10 != 0, first & 0x20 != 0);
    first & 0xc8 == 0
        && x_sign & 0x7f == 0
        && y_sign & 0x7f == 0
        && fourth & 0xcf == 0x06
        && (x_sign & 0x80 != 0) != x_negative
        && (y_sign & 0x80 != 0) != y_negative
        && (fourth & 0x10 != 0) != x_negative
        && (fourth & 0x20 != 0) != y_negative
}

#[cfg(test)]
mod tests;
