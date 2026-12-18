// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Simulated pads, which answer byte by byte as the Synaptics guide and
//! `elantech.rst` say a device does.
//!
//! The host tests of [`super::find`] and the kernel's `input-ps2-pads`
//! boot test both run against a [`SimulatedPad`], so what the boot test
//! proves is what the tests proved. A pad is a [`Kind`]: each answers the
//! questions of its maker's documents with fixed numbers, and plays the
//! named streams of packets ([`SimulatedPad::stream`]) that a real pad
//! would send unasked. The packets are written from the documents'
//! layouts, not through the decoders, so a mistake in a decoder shows as a
//! stream that says the wrong thing.
//!
//! A pad that is found as a mouse, or not at all, is a wrong answer from
//! here: the bytes the host sent are the place to look, and the sim keeps
//! none of them; the port a test or the boot test gives it does.

use crate::ps2::{ACK, ERROR, GET_ID, MOUSE_ID, RESEND, RESET, SELF_TEST_PASSED};

use super::PACKET_LEN;
use super::command::{DISABLE, ELANTECH_CUSTOM, SET_SCALING_1_1, STATUS_REQUEST};

/// Set Resolution and Set Sample Rate, which each take an argument byte.
const SET_RESOLUTION: u8 = 0xe8;
const SET_RATE: u8 = 0xf3;
const ENABLE: u8 = 0xf4;

/// The sample rates that complete a Synaptics special command (the
/// guide): set the mode byte, or carry a byte to the pass-through port.
const SET_MODE: u8 = 0x14;
const TO_PASS_THROUGH: u8 = 0x28;
/// Mode byte bits the TrackPoint's bytes need to come back: absolute
/// packets with W in each.
const ABSOLUTE_W: u8 = 0x81;
/// A special command carries a byte as four pairs of bits.
const SPECIAL_PAIRS: u8 = 4;
/// The special command that asks an Elantech pad its firmware version.
const FIRMWARE_VERSION: u8 = 0x01;

/// What a mouse answers a Status Request with: no mode bits, resolution
/// code 2 and 100 reports a second.
const MOUSE_STATUS: [u8; 3] = [0x00, 0x02, 0x64];
/// What an Elantech pad, and some Logitech mice, answer the knock with
/// (`elantech.rst`).
const KNOCK_ANSWER: [u8; 3] = [0x3c, 0x03, 0xc8];
/// A Logitech mouse's answer to the firmware question: the third byte is
/// a sample rate, which no pad's is.
const MOUSE_FIRMWARE: [u8; 3] = [0x01, 0x02, 0x64];

/// The pass-through port's wrapper: byte 0 and byte 3 of a W 3 packet,
/// between which and after which the TrackPoint's three bytes go (the
/// guide: bytes 1, 4 and 5).
const THROUGH_FIRST: u8 = 0x84;
const THROUGH_FOURTH: u8 = 0xc4;

/// The most bytes one byte sent is answered with: an acknowledgment and a
/// pass-through packet.
const ANSWER_MAX: usize = 1 + PACKET_LEN;

/// What a simulated device sends for one byte sent to it.
#[derive(Clone, Copy, Debug)]
pub struct Answer {
    bytes: [u8; ANSWER_MAX],
    len: usize,
}

impl Answer {
    fn of(bytes: &[u8]) -> Answer {
        let mut answer = Answer { bytes: [0; ANSWER_MAX], len: bytes.len() };
        answer.bytes[..bytes.len()].copy_from_slice(bytes);
        answer
    }

    /// The bytes, in the order the device sends them.
    pub fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// What a simulated device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A Synaptics image sensor on a ThinkPad's clickpad: firmware 7.5,
    /// a TrackPoint on the pass-through port with its buttons wired to
    /// the pad.
    SynapticsImage,
    /// A Synaptics profile sensor with advanced gesture mode.
    SynapticsProfile,
    /// A Synaptics pad that answers ERROR to the Set Sample Rate that
    /// completes the mode byte.
    SynapticsRefusing,
    /// An Elantech version 4 pad with a TrackPoint.
    ElantechVersion4,
    /// An Elantech version 4 pad whose firmware says its packets have
    /// check bits (0x4000), with a TrackPoint.
    ElantechVersion4Crc,
    /// An Elantech version 3 pad.
    ElantechVersion3,
    /// A Logitech-style mouse that answers the Elantech knock but whose
    /// firmware version's third byte is a sample rate.
    KnockingMouse,
    /// A mouse that answers neither pad's question.
    Mouse,
}

/// The kinds, by the names a boot test writes to select one.
const KINDS: [(&str, Kind); 8] = [
    ("synaptics-image", Kind::SynapticsImage),
    ("synaptics-profile", Kind::SynapticsProfile),
    ("synaptics-refusing", Kind::SynapticsRefusing),
    ("elantech-4", Kind::ElantechVersion4),
    ("elantech-4-crc", Kind::ElantechVersion4Crc),
    ("elantech-3", Kind::ElantechVersion3),
    ("knocking-mouse", Kind::KnockingMouse),
    ("mouse", Kind::Mouse),
];

impl Kind {
    /// The kind called `name`, as lowercase words joined by hyphens.
    pub fn named(name: &str) -> Option<Kind> {
        KINDS.iter().find(|(known, _)| *known == name).map(|&(_, kind)| kind)
    }

    /// What a Synaptics pad of this kind answers each query with.
    fn synaptics(self) -> Option<&'static [(u8, u32)]> {
        match self {
            Kind::SynapticsImage => Some(&IMAGE_SENSOR),
            Kind::SynapticsProfile | Kind::SynapticsRefusing => Some(&PROFILE_SENSOR),
            _ => None,
        }
    }

    fn elantech(self) -> Option<&'static ElantechAnswers> {
        match self {
            Kind::ElantechVersion4 => Some(&VERSION_4),
            Kind::ElantechVersion4Crc => Some(&VERSION_4_CRC),
            Kind::ElantechVersion3 => Some(&VERSION_3),
            _ => None,
        }
    }
}

/// A Synaptics pad's answers, as (query, three bytes as one number). The
/// queries are the guide's: 0x00 identify, 0x01 modes, 0x02 capabilities,
/// 0x03 model ID, 0x08 resolution, 0x09 extended capabilities, 0x0C
/// continued capabilities, 0x10 the TrackPoint's buttons. A query that is
/// not here answers 0.
const IMAGE_SENSOR: [(u8, u32); 8] = [
    // Firmware 7.5, which is the first to answer the modes query.
    (0x00, 0x05_4707),
    // Byte 0's bit 1: query 0x10 is answered.
    (0x01, 0x02_0000),
    // Extended capabilities, four more queries, a pass-through port,
    // multiple fingers and palms.
    (0x02, 0xc0_4783),
    // The new absolute packet.
    (0x03, 0x00_0080),
    // 85 units a millimeter both ways, valid.
    (0x08, 0x55_8055),
    // Three extra buttons: the TrackPoint's.
    (0x09, 0x00_3000),
    // A ClickPad with an image sensor.
    (0x0c, 0x10_0800),
    // The extra buttons are the TrackPoint's.
    (0x10, 0x01_0000),
];
/// Firmware 7.2, which does not answer the modes query; advanced gesture
/// mode, and no image sensor or pass-through port.
const PROFILE_SENSOR: [(u8, u32); 5] =
    [(0x00, 0x02_4707), (0x02, 0xc0_4703), (0x03, 0x00_0080), (0x08, 0x55_8055), (0x0c, 0x08_0000)];

/// An Elantech pad's firmware version and answers to the 0xF8 queries
/// that differ between pads: 0x02 capabilities and 0x04 resolution. The
/// firmware ID (0x00) is the same for all: 3200 by 2000 units.
struct ElantechAnswers {
    firmware: u32,
    capabilities: u32,
    resolution: u32,
}

const FIRMWARE_ID: u32 = 0x7c_80d0;
/// IC body 6, no clickpad bit; capabilities say a TrackPoint and 20 by 10
/// traces; byte 1's nibbles 4 are 32 units a millimeter.
const VERSION_4: ElantechAnswers =
    ElantechAnswers { firmware: 0x46_0f01, capabilities: 0x80_140a, resolution: 0x00_4400 };
const VERSION_4_CRC: ElantechAnswers = ElantechAnswers { firmware: 0x46_4f01, ..VERSION_4 };
/// IC body 5, no TrackPoint.
const VERSION_3: ElantechAnswers =
    ElantechAnswers { firmware: 0x35_0f01, capabilities: 0x00_140a, resolution: 0 };

impl ElantechAnswers {
    fn query(&self, query: u8) -> u32 {
        match query {
            0x00 => FIRMWARE_ID,
            0x02 => self.capabilities,
            0x04 => self.resolution,
            _ => 0,
        }
    }
}

/// Three bytes as the number the documents count them as, undone.
fn three(value: u32) -> [u8; 3] {
    let [_, first, second, third] = value.to_be_bytes();
    [first, second, third]
}

/// What the next byte is an argument of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Argument {
    #[default]
    None,
    Resolution,
    Rate,
    Custom,
}

/// A simulated device. It acknowledges every byte, as a device does, and
/// answers the questions and writes of its [`Kind`].
#[derive(Clone, Debug)]
pub struct SimulatedPad {
    kind: Kind,
    argument: Argument,
    /// The special command so far: its byte and how many pairs of bits
    /// have come.
    special: u8,
    pairs: u8,
    /// The bytes of an Elantech query or write after 0xF8, each of which
    /// is led by one.
    custom: [u8; 4],
    custom_len: usize,
    mode: u8,
    reporting: bool,
    /// A byte to answer RESEND the first time it comes.
    resend: Option<u8>,
}

impl SimulatedPad {
    /// A device of `kind`, just powered on.
    pub const fn new(kind: Kind) -> SimulatedPad {
        SimulatedPad {
            kind,
            argument: Argument::None,
            special: 0,
            pairs: 0,
            custom: [0; 4],
            custom_len: 0,
            mode: 0,
            reporting: false,
            resend: None,
        }
    }

    /// Has the device answer RESEND the first time it is sent `byte`.
    pub fn resend_once(&mut self, byte: u8) {
        self.resend = Some(byte);
    }

    /// What the device sends for `byte`.
    pub fn answer(&mut self, byte: u8) -> Answer {
        if self.resend == Some(byte) {
            self.resend = None;
            return Answer::of(&[RESEND]);
        }
        match core::mem::take(&mut self.argument) {
            Argument::None => self.command(byte),
            Argument::Resolution => {
                self.special = (self.special << 2) | (byte & 0x03);
                self.pairs += 1;
                Answer::of(&[ACK])
            }
            Argument::Rate => self.rate(byte),
            Argument::Custom => {
                if let Some(slot) = self.custom.get_mut(self.custom_len) {
                    *slot = byte;
                    self.custom_len += 1;
                }
                Answer::of(&[ACK])
            }
        }
    }

    fn command(&mut self, byte: u8) -> Answer {
        match byte {
            RESET => {
                *self = SimulatedPad { resend: self.resend, ..SimulatedPad::new(self.kind) };
                return Answer::of(&[ACK, SELF_TEST_PASSED, MOUSE_ID]);
            }
            // Pads answer as a plain mouse does.
            GET_ID => return Answer::of(&[ACK, MOUSE_ID]),
            SET_RESOLUTION => self.argument = Argument::Resolution,
            SET_RATE => self.argument = Argument::Rate,
            ELANTECH_CUSTOM => self.argument = Argument::Custom,
            SET_SCALING_1_1 => self.forget_question(),
            STATUS_REQUEST => {
                let [first, second, third] = self.status();
                self.forget_question();
                return Answer::of(&[ACK, first, second, third]);
            }
            ENABLE => self.reporting = true,
            DISABLE => self.reporting = false,
            _ => {}
        }
        Answer::of(&[ACK])
    }

    /// Set Scaling 1:1 starts a special command over, and a Status
    /// Request ends the question.
    fn forget_question(&mut self) {
        (self.special, self.pairs, self.custom_len) = (0, 0, 0);
    }

    fn rate(&mut self, rate: u8) -> Answer {
        let special = (self.pairs == SPECIAL_PAIRS).then_some(self.special);
        self.pairs = 0;
        match (special, rate) {
            (Some(_), SET_MODE) if self.kind == Kind::SynapticsRefusing => {
                return Answer::of(&[ERROR]);
            }
            (Some(mode), SET_MODE) => self.mode = mode,
            (Some(_), TO_PASS_THROUGH) if self.kind == Kind::SynapticsImage => {
                return self.pass_through();
            }
            _ => {}
        }
        Answer::of(&[ACK])
    }

    /// The TrackPoint acknowledges whatever it is sent, in a W 3 packet;
    /// the pad sends those only in absolute W mode, and once enabled.
    fn pass_through(&self) -> Answer {
        if self.mode & ABSOLUTE_W != ABSOLUTE_W || !self.reporting {
            return Answer::of(&[ACK]);
        }
        let [first, second, third, fourth, fifth, sixth] = through([ACK, 0, 0]);
        Answer::of(&[ACK, first, second, third, fourth, fifth, sixth])
    }

    /// The three bytes a Status Request is answered with: the question
    /// asked before it, if any.
    fn status(&self) -> [u8; 3] {
        let question = (self.pairs == SPECIAL_PAIRS).then_some(self.special);
        if let Some(elantech) = self.kind.elantech() {
            if self.custom_len == 1 {
                return three(elantech.query(self.custom[0]));
            }
            if question == Some(FIRMWARE_VERSION) {
                return three(elantech.firmware);
            }
        }
        if let (Some(answers), Some(query)) = (self.kind.synaptics(), question) {
            let answer = answers.iter().find(|&&(asked, _)| asked == query);
            return three(answer.map_or(0, |&(_, value)| value));
        }
        let knocks = self.kind.elantech().is_some() || self.kind == Kind::KnockingMouse;
        match (self.pairs, question) {
            (_, Some(FIRMWARE_VERSION)) if self.kind == Kind::KnockingMouse => MOUSE_FIRMWARE,
            (0, _) if knocks => KNOCK_ANSWER,
            _ => MOUSE_STATUS,
        }
    }

    /// The bytes of the stream called `name` that a pad of this kind
    /// sends unasked, once it reports; `None` for a name it has none of.
    pub fn stream(&self, name: &str) -> Option<&'static [u8]> {
        let streams: &[(&str, &'static [u8])] = match self.kind {
            Kind::SynapticsImage | Kind::SynapticsProfile => &SYNAPTICS_STREAMS,
            Kind::ElantechVersion4 | Kind::ElantechVersion4Crc => &VERSION_4_STREAMS,
            Kind::ElantechVersion3 => &VERSION_3_STREAMS,
            _ => &[],
        };
        streams.iter().find(|(known, _)| *known == name).map(|&(_, bytes)| bytes)
    }
}

/// The streams' names and bytes, for each protocol.
const SYNAPTICS_STREAMS: [(&str, &[u8]); 5] = [
    ("two-fingers", &SYNAPTICS_TWO_FINGERS),
    ("three-fingers", &SYNAPTICS_THREE_FINGERS),
    ("click", &SYNAPTICS_CLICK),
    ("stick", &SYNAPTICS_STICK),
    ("reset", &SYNAPTICS_RESET),
];
const VERSION_4_STREAMS: [(&str, &[u8]); 3] = [
    ("two-fingers", &VERSION_4_TWO_FINGERS),
    ("stick", &VERSION_4_STICK),
    ("reset", &VERSION_4_RESET),
];
const VERSION_3_STREAMS: [(&str, &[u8]); 2] =
    [("two-fingers", &VERSION_3_TWO_FINGERS), ("reset", &VERSION_3_RESET)];

/// The packets of `packets` as one stream. `N` is six bytes for each.
const fn join<const N: usize>(packets: &[[u8; PACKET_LEN]]) -> [u8; N] {
    let mut stream = [0; N];
    let mut at = 0;
    while at < N {
        stream[at] = packets[at / PACKET_LEN][at % PACKET_LEN];
        at += 1;
    }
    stream
}

/// A whole packet and then what a pad sends when it resets itself.
const fn reset_after(packet: [u8; PACKET_LEN]) -> [u8; PACKET_LEN + 2] {
    let [a, b, c, d, e, f] = packet;
    [a, b, c, d, e, f, SELF_TEST_PASSED, MOUSE_ID]
}

/// An ordinary Synaptics packet: W is four bits over bytes 0 and 3, X and
/// Y 13 bits over bytes 1, 3, 4 and 5; `click` makes bit 0 of
/// byte 0 differ from byte 3's, which is a ClickPad's button.
const fn absolute(w: u8, click: bool, x: u16, y: u16, z: u8) -> [u8; PACKET_LEN] {
    let first = 0x80 | ((w & 0x0c) << 2) | ((w & 0x02) << 1) | click as u8;
    let fourth = 0xc0 | ((w & 0x01) << 2) | ((x >> 8) & 0x10) as u8 | ((y >> 7) & 0x20) as u8;
    [
        first,
        ((x >> 8) & 0x0f) as u8 | ((y >> 4) & 0xf0) as u8,
        z,
        fourth,
        (x & 0xff) as u8,
        (y & 0xff) as u8,
    ]
}

/// An advanced gesture packet (W 2) of `kind`: 1 is a second finger, with
/// `x` and `y` and `z` at half the resolution of an ordinary packet, 2 is
/// the count of fingers, which `x` carries.
const fn advanced(kind: u8, x: u16, y: u16, z: u8) -> [u8; PACKET_LEN] {
    [
        0x84,
        (x & 0xff) as u8,
        (y & 0xff) as u8,
        0xc0 | (z & 0x30),
        ((x >> 8) & 0x0f) as u8 | ((y >> 4) & 0xf0) as u8,
        (kind << 4) | (z & 0x0f),
    ]
}

/// A TrackPoint's three-byte packet inside a W 3 packet.
const fn through(stick: [u8; 3]) -> [u8; PACKET_LEN] {
    [THROUGH_FIRST, stick[0], 0, THROUGH_FOURTH, stick[1], stick[2]]
}

/// W of one finger's width, which no packet kind takes.
const FINGER: u8 = 5;
const TWO_FINGERS: u8 = 0;
const THREE_FINGERS: u8 = 1;
const SECOND_FINGER: u8 = 1;
const FINGER_COUNT: u8 = 2;

static SYNAPTICS_TWO_FINGERS: [u8; 5 * PACKET_LEN] = join(&[
    advanced(SECOND_FINGER, 1800, 1500, 0x14),
    absolute(TWO_FINGERS, false, 2000, 2500, 60),
    advanced(SECOND_FINGER, 1850, 1500, 0x14),
    absolute(TWO_FINGERS, false, 2050, 2500, 60),
    absolute(FINGER, false, 2050, 2500, 0),
]);
static SYNAPTICS_THREE_FINGERS: [u8; 3 * PACKET_LEN] = join(&[
    advanced(FINGER_COUNT, 3, 0, 0),
    absolute(THREE_FINGERS, false, 3000, 2500, 70),
    absolute(FINGER, false, 3000, 2500, 0),
]);
static SYNAPTICS_CLICK: [u8; 4 * PACKET_LEN] = join(&[
    absolute(FINGER, false, 3000, 2500, 80),
    absolute(FINGER, true, 3000, 2500, 90),
    absolute(FINGER, false, 3000, 2500, 80),
    absolute(FINGER, false, 3000, 2500, 0),
]);
/// The TrackPoint moves right and up, then its left button goes down and
/// up; the first byte of its packets has bit 3 set, as a mouse's does.
static SYNAPTICS_STICK: [u8; 3 * PACKET_LEN] =
    join(&[through([0x08, 5, 3]), through([0x09, 0, 0]), through([0x08, 0, 0])]);
static SYNAPTICS_RESET: [u8; PACKET_LEN + 2] = reset_after(absolute(FINGER, false, 3000, 2500, 80));

/// An Elantech version 4 packet of `kind` (`elantech.rst`): byte 3's two
/// low bits, with bit 4 fixed and a finger's number in its high bits.
const fn version_4(kind: u8, finger: u8, bytes: [u8; 5]) -> [u8; PACKET_LEN] {
    [bytes[0], bytes[1], bytes[2], (finger << 5) | 0x10 | kind, bytes[3], bytes[4]]
}

/// A status packet that says which fingers are down.
const fn fingers_down(fingers: u8) -> [u8; PACKET_LEN] {
    version_4(0, 0, [0x04, fingers, 0, 0, 0])
}

/// A head packet: finger number `finger` (from 1), the traces it covers,
/// its pressure and place.
const fn head(finger: u8, traces: u8, pressure: u8, x: u16, y: u16) -> [u8; PACKET_LEN] {
    let bytes = [
        (traces << 4) | 0x04,
        (pressure & 0xf0) | ((x >> 8) & 0x0f) as u8,
        (x & 0xff) as u8,
        ((pressure & 0x0f) << 4) | ((y >> 8) & 0x0f) as u8,
        (y & 0xff) as u8,
    ];
    let [first, second, third, fourth, fifth] = bytes;
    [first, second, third, (finger << 5) | 0x11, fourth, fifth]
}

/// A motion packet that moves the first finger (from 1) by `right` and
/// `up`.
const fn motion(finger: u8, right: u8, up: u8) -> [u8; PACKET_LEN] {
    version_4(2, 0, [(finger << 5) | 0x04, right, up, 0, 0])
}

/// A TrackPoint's packet: byte 4 and 5 are its move, a negative one
/// has its sign in byte 0 (X in bit 4, Y in bit 5) and the opposite in
/// bytes 1 and 2 and byte 3, as Linux's `elantech_report_trackpoint`
/// checks.
const fn stick(buttons: u8, right: i8, up: i8) -> [u8; PACKET_LEN] {
    let (left, down) = (right < 0, up < 0);
    [
        buttons | if left { 0x10 } else { 0 } | if down { 0x20 } else { 0 },
        if left { 0 } else { 0x80 },
        if down { 0 } else { 0x80 },
        0x06 | if left { 0 } else { 0x10 } | if down { 0 } else { 0x20 },
        right.cast_unsigned(),
        up.cast_unsigned(),
    ]
}

static VERSION_4_TWO_FINGERS: [u8; 5 * PACKET_LEN] = join(&[
    fingers_down(0b11),
    head(1, 3, 60, 1000, 800),
    head(2, 3, 60, 2000, 1200),
    motion(1, 3, 2),
    fingers_down(0),
]);
static VERSION_4_STICK: [u8; 4 * PACKET_LEN] =
    join(&[stick(0, 10, 4), stick(0, 7, -2), stick(0, -3, 5), stick(1, 0, 0)]);
static VERSION_4_RESET: [u8; PACKET_LEN + 2] = reset_after(head(1, 3, 60, 1000, 800));

/// What a version 3 packet says of pressure, in the high nibble of byte 1
/// and of byte 4.
const VERSION_3_PRESSURE: u8 = 0x43;

/// An Elantech version 3 packet: byte 0's two high bits count the
/// fingers; a head's byte 3 is 0x02, a tail's 0x0c, and bits 3 and 2 of
/// byte 0 are 01 and 11.
const fn version_3(tail: bool, fingers: u8, x: u16, y: u16) -> [u8; PACKET_LEN] {
    let (first, fourth) = if tail { (0x0c, 0x0c) } else { (0x04, 0x02) };
    [
        (fingers << 6) | first,
        (VERSION_3_PRESSURE & 0xf0) | ((x >> 8) & 0x0f) as u8,
        (x & 0xff) as u8,
        fourth,
        ((VERSION_3_PRESSURE & 0x0f) << 4) | ((y >> 8) & 0x0f) as u8,
        (y & 0xff) as u8,
    ]
}

static VERSION_3_TWO_FINGERS: [u8; 3 * PACKET_LEN] = join(&[
    version_3(false, 2, 1000, 800),
    version_3(true, 2, 2000, 1200),
    version_3(false, 0, 0, 0),
]);
static VERSION_3_RESET: [u8; PACKET_LEN + 2] = reset_after(version_3(false, 2, 1000, 800));
