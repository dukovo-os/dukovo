// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Synaptics touchpads in their own protocol (ADR 1138), from the public
//! *Synaptics PS/2 TouchPad Interfacing Guide* (PN 511-000275-01).
//!
//! [`identify`] asks the question every Synaptics pad answers, and
//! [`Synaptics::start`] asks the rest ([`Answers`]), decides whether the
//! pad is one this kernel speaks to (version 4 or later, with the new
//! absolute packet and extended capabilities), sets its mode byte and
//! turns reporting on. A TrackPoint on its pass-through port is turned
//! on through the pad ([`PassThrough`]).
//!
//! Its packets are six bytes. W, four bits spread over bytes 0 and 3,
//! says what a packet is: one finger's width from 4 to 15, two fingers at
//! 0, three or more at 1, an advanced gesture packet at 2 (a second
//! finger, or the count of fingers), and a TrackPoint's packet at 3. How
//! many fingers have a place depends on the sensor ([`Sensor`]).

use radix_abi::input::{INPUT_PROP_BUTTONPAD, INPUT_PROP_SEMI_MT, INPUT_PROP_TOPBUTTONPAD};

use super::command::{self, DISABLE, SET_DEFAULTS};
use super::fingers::{
    EXTRA_SHIFT, Frame, LEFT, MIDDLE, RIGHT, Reporter, SLOTS, Shape, Touch, place_two,
};
use super::stick::Stick;
use super::{Fed, Framed, Framer, Left, Machine, Maker, Out, PACKET_LEN, Port};
use crate::device::About;
use crate::ps2::{ENABLE, Failure};

/// The questions, each a special command followed by a Status Request
/// (the guide's *information queries*).
const IDENTIFY: u8 = 0x00;
const MODES: u8 = 0x01;
const CAPABILITIES: u8 = 0x02;
const MODEL_ID: u8 = 0x03;
const RESOLUTION: u8 = 0x08;
const EXTENDED_CAPABILITIES: u8 = 0x09;
const CONTINUED_CAPABILITIES: u8 = 0x0c;
const LARGEST_COORDINATES: u8 = 0x0d;
const SMALLEST_COORDINATES: u8 = 0x0f;
/// Says whether a ThinkPad's TrackPoint buttons are wired to the pad
/// (Linux's driver, from Synaptics).
const BUTTONS_QUERY: u8 = 0x10;

/// The middle byte of every Synaptics pad's answer to [`IDENTIFY`] and
/// [`CAPABILITIES`].
const SYNAPTICS_MAGIC: u32 = 0x47;

/// After a special command, the Set Sample Rate that makes it set the mode
/// byte, turn advanced gestures on, or carry a byte to the pass-through
/// port.
const SET_MODE: u8 = 0x14;
const SET_ADVANCED_GESTURES: u8 = 0xc8;
const TO_PASS_THROUGH: u8 = 0x28;
/// The special command that [`SET_ADVANCED_GESTURES`] completes.
const ADVANCED_GESTURES: u8 = 0x03;

/// The mode byte's bits: absolute packets, 80 of them a second, the pad's
/// own taps off (windowd makes taps), and W in each packet.
const ABSOLUTE: u8 = 1 << 7;
const HIGH_RATE: u8 = 1 << 6;
const NO_GESTURES: u8 = 1 << 2;
const W_MODE: u8 = 1 << 0;

/// Capabilities: the extended ones are there, how many further queries
/// the pad answers (bits 22-20), a middle button, a pass-through port,
/// counting fingers by W, and palms by W.
const EXTENDED: u32 = 1 << 23;
const QUERIES_SHIFT: u32 = 20;
const MIDDLE_BUTTON: u32 = 1 << 18;
const PASS_THROUGH_PORT: u32 = 1 << 7;
const MULTI_FINGER: u32 = 1 << 1;
const PALM_DETECT: u32 = 1 << 0;
/// The model ID: the pad sends the new absolute packet.
const NEW_ABSOLUTE: u32 = 1 << 7;
/// Extended capabilities: how many extra buttons (bits 15-12).
const EXTRA_BUTTONS_SHIFT: u32 = 12;
/// More than this many extra buttons is not believed.
const EXTRA_BUTTONS_MAX: u32 = 8;
/// Continued capabilities.
const CLICKPAD: u32 = 1 << 20;
const ADVANCED_GESTURE_MODE: u32 = 1 << 19;
const HAS_LARGEST: u32 = 1 << 17;
const HAS_SMALLEST: u32 = 1 << 13;
const IMAGE_SENSOR: u32 = 1 << 11;
/// The modes query: query 0x10 is answered (byte 0's bit 1).
const HAS_BUTTONS_QUERY: u32 = 1 << 17;
/// Query 0x10: the extra buttons are the TrackPoint's.
const STICK_BUTTONS: u32 = 1 << 16;

/// The firmware from which the modes query is answered, as
/// major × 0x100 + minor.
const MODES_FIRMWARE: u32 = 0x0705;
/// The firmware from which capabilities' middle byte is a submodel, not
/// the magic byte (Linux's `synaptics_query_hardware`).
const SUBMODEL_FIRMWARE: u32 = 0x0705;
/// Firmware 8.1 answers [`SMALLEST_COORDINATES`] though its count of
/// queries is short, and it and 8.2 send the extra buttons only in the
/// packets that mark them (Linux's driver found both).
const FIRMWARE_8_1: u32 = 0x0801;
const FIRMWARE_8_2: u32 = 0x0802;

/// What W says.
const W_TWO_FINGERS: u8 = 0;
const W_THREE_FINGERS: u8 = 1;
const W_ADVANCED: u8 = 2;
const W_PASS_THROUGH: u8 = 3;
/// A finger this wide or wider is a palm, on a pad that detects them.
const W_PALM: u8 = 8;
/// An advanced gesture packet's kind (byte 5, bits 5-4) on an image
/// sensor: a second finger, or the count of fingers.
const ADVANCED_FINGER: u8 = 1;
const ADVANCED_COUNT: u8 = 2;

/// A finger touches when Z reaches this, and lifts when it falls below
/// [`LIFT_Z`], so that a light finger does not flicker.
const TOUCH_Z: i32 = 30;
const LIFT_Z: i32 = 25;

/// The guide's nominal coordinates, for a pad that does not say its own.
const NOMINAL_X: (i32, i32) = (1472, 5472);
const NOMINAL_Y: (i32, i32) = (1408, 4448);
/// The size taken for a pad that says no resolution: a common pad's.
const GUESSED_MM: (i32, i32) = (70, 50);
/// Z, the most a finger presses.
const PRESSURE_MAX: i32 = 255;

/// ForcePads, whose button is pressure on the surface: their ACPI IDs.
const FORCEPADS: [&str; 2] = ["SYN300D", "SYN3014"];
/// Lenovo's 2014 ThinkPads (the T440, X240 and W540 families), whose
/// clickpad's top strip is the TrackPoint's buttons: the IDs Synaptics
/// gave Linux.
const TOP_STRIP_PADS: [&str; 32] = [
    "LEN0017", "LEN0018", "LEN0019", "LEN0023", "LEN002A", "LEN002B", "LEN002C", "LEN002D",
    "LEN002E", "LEN0033", "LEN0034", "LEN0035", "LEN0036", "LEN0037", "LEN0038", "LEN0039",
    "LEN0041", "LEN0042", "LEN0045", "LEN0047", "LEN2000", "LEN2001", "LEN2002", "LEN2003",
    "LEN2004", "LEN2005", "LEN2006", "LEN2007", "LEN2008", "LEN2009", "LEN200A", "LEN200B",
];

/// Asks the device the identify question: its identity if it is a
/// Synaptics pad (minor version in bits 23-16, model code in 7-4, major
/// version in 3-0), `None` if it is not.
///
/// # Errors
///
/// What a command of the question failed with.
pub fn identify(port: &mut dyn Port) -> Result<Option<u32>, Failure> {
    let identity = command::synaptics_query(port, IDENTIFY)?;
    Ok(((identity >> 8) & 0xff == SYNAPTICS_MAGIC).then_some(identity))
}

/// Sets a pad back to mouse mode: reporting off, then mode byte 0.
///
/// # Errors
///
/// What the first command that failed failed with.
pub fn to_mouse_mode(port: &mut dyn Port) -> Result<(), Failure> {
    command::send(port, &[DISABLE])?;
    command::synaptics_set(port, 0, SET_MODE)
}

/// What a pad answered its questions with, each 0 where it was not asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answers {
    /// Query 0x00: the firmware version.
    pub identity: u32,
    /// Query 0x02: what the pad has, and how many queries it answers.
    pub capabilities: u32,
    /// Query 0x03: the new absolute packet.
    pub model: u32,
    /// Query 0x09: the extra buttons.
    pub extended: u32,
    /// Query 0x0C: the sensor, a ClickPad, the coordinate queries.
    pub continued: u32,
    /// Query 0x08: units in a millimeter.
    pub resolution: u32,
    /// Query 0x10: whether the extra buttons are the TrackPoint's.
    pub buttons: u32,
    /// Query 0x0D: the largest coordinates.
    pub largest: u32,
    /// Query 0x0F: the smallest coordinates.
    pub smallest: u32,
}

impl Answers {
    /// Asks a pad whose identity is `identity` the rest of its questions,
    /// each only where an earlier answer says the pad has it.
    ///
    /// # Errors
    ///
    /// What a command of a question failed with.
    pub fn ask(port: &mut dyn Port, identity: u32) -> Result<Answers, Failure> {
        let mut answers = Answers { identity, ..Answers::default() };
        let mut ask = |query| command::synaptics_query(port, query);
        answers.capabilities = answers.capabilities_of(ask(CAPABILITIES)?);
        answers.model = ask(MODEL_ID)?;
        let queries = answers.queries();
        if queries >= 1 {
            answers.extended = ask(EXTENDED_CAPABILITIES)?;
        }
        if queries >= 4 {
            answers.continued = ask(CONTINUED_CAPABILITIES)?;
        }
        if answers.firmware() >= MODES_FIRMWARE && ask(MODES)? & HAS_BUTTONS_QUERY != 0 {
            answers.buttons = ask(BUTTONS_QUERY)?;
        }
        // A pad that fails one of the last three gave no answer to it,
        // as Linux takes it: its size is then guessed.
        answers.resolution = ask(RESOLUTION).unwrap_or(0);
        if queries >= 5 && answers.continued & HAS_LARGEST != 0 {
            answers.largest = ask(LARGEST_COORDINATES).unwrap_or(0);
        }
        let smallest_answered = queries >= 7 || answers.firmware() == FIRMWARE_8_1;
        if smallest_answered && answers.continued & HAS_SMALLEST != 0 {
            answers.smallest = ask(SMALLEST_COORDINATES).unwrap_or(0);
        }
        Ok(answers)
    }

    /// The capabilities a pad of this identity answered `said` means.
    /// Firmware before 7.5 says the magic byte in the middle byte, where
    /// later firmware says a submodel: an older pad without it says
    /// nothing this speaks to, as Linux finds.
    fn capabilities_of(&self, said: u32) -> u32 {
        let magic = (said >> 8) & 0xff == SYNAPTICS_MAGIC;
        if self.firmware() < SUBMODEL_FIRMWARE && !magic { 0 } else { said }
    }

    fn major(&self) -> u32 {
        self.identity & 0x0f
    }

    /// The firmware version, as major × 0x100 + minor.
    fn firmware(&self) -> u32 {
        (self.major() << 8) | ((self.identity >> 16) & 0xff)
    }

    /// How many queries beyond the first ones the pad answers.
    fn queries(&self) -> u32 {
        if self.capabilities & EXTENDED == 0 {
            return 0;
        }
        (self.capabilities >> QUERIES_SHIFT) & 0x07
    }

    /// Units in a millimeter across and down, where the pad says them
    /// (bytes 0 and 2, valid when byte 1's bit 7 is set).
    fn units_per_mm(&self) -> Option<(i32, i32)> {
        let [_, across, valid, down] = self.resolution.to_be_bytes();
        (across != 0 && valid & 0x80 != 0 && down != 0)
            .then(|| (i32::from(across), i32::from(down)))
    }

    /// The coordinates a largest or smallest coordinates answer gives:
    /// X from byte 0 and byte 1's low nibble, Y from byte 2 and its high
    /// one, each in steps of 2.
    fn coordinates(answer: u32) -> (i32, i32) {
        let [_, x_high, low, y_high] = answer.to_be_bytes();
        let x = (i32::from(x_high) << 5) | (i32::from(low & 0x0f) << 1);
        let y = (i32::from(y_high) << 5) | (i32::from(low & 0xf0) >> 3);
        (x, y)
    }

    /// How many extra buttons the pad has, the TrackPoint's among them.
    fn extra_buttons(&self) -> u32 {
        let count = (self.extended >> EXTRA_BUTTONS_SHIFT) & 0x0f;
        if count > EXTRA_BUTTONS_MAX { 0 } else { count }
    }
}

/// How a pad sees fingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensor {
    /// Sees every finger, and places two of them (most pads since about
    /// 2011): two slots, the count up to five.
    Image,
    /// Sees two corners of a box around two fingers (about 2008 to 2011):
    /// two slots that are the corners, INPUT_PROP_SEMI_MT.
    Profile,
    /// Places one finger and counts the others by W, up to three (a pad
    /// with the multi-finger capability), or places one alone.
    Counting {
        /// Whether it counts the others.
        counts: bool,
    },
}

/// A Synaptics pad that reports in its own protocol.
#[derive(Clone, Debug)]
pub struct Synaptics {
    answers: Answers,
    sensor: Sensor,
    shape: Shape,
    clickpad: bool,
    /// How many extra buttons are the pad's (BTN_0 upward), and whether
    /// three more are its TrackPoint's.
    extra: u32,
    stick_buttons: bool,
    size_guessed: bool,
    /// The TrackPoint on the pass-through port, once it answered.
    stick: Option<Stick>,
    /// Cuts its stream into packets.
    pub(super) framer: Framer,
    /// Whether bit 3 of bytes 0 and 3 is checked: decided by the first
    /// packet, since some pads do not keep it clear.
    strict: Option<bool>,
    reporter: Reporter,
    touching: bool,
    /// The second finger and the count of fingers, from the last advanced
    /// gesture packets.
    second: Option<Touch>,
    count: u8,
    /// The extra buttons down, as the packets that mark them said.
    extra_down: u32,
}

impl Synaptics {
    /// Asks the pad whose identity is `identity` the rest of its questions
    /// and turns its own protocol on.
    ///
    /// # Errors
    ///
    /// Why the pad is left as a mouse.
    #[inline(never)]
    pub fn start(
        port: &mut dyn Port,
        identity: u32,
        machine: &Machine<'_>,
    ) -> Result<Synaptics, Left> {
        if FORCEPADS.contains(&machine.aux_hid) {
            return Err(Left::ForcePad);
        }
        let refused = |failure| Left::Refused(Maker::Synaptics, failure);
        let answers = Answers::ask(port, identity).map_err(refused)?;
        let mut pad = Synaptics::new(&answers, machine)?;
        pad.turn_on(port).map_err(refused)?;
        Ok(pad)
    }

    /// The pad that answered `answers`, not yet turned on.
    ///
    /// # Errors
    ///
    /// [`Left::Old`] for a pad older than this kernel speaks to.
    pub fn new(answers: &Answers, machine: &Machine<'_>) -> Result<Synaptics, Left> {
        let spoken = answers.major() >= 4
            && answers.model & NEW_ABSOLUTE != 0
            && answers.capabilities & EXTENDED != 0;
        if !spoken {
            return Err(Left::Old(Maker::Synaptics));
        }
        let sensor = if answers.continued & IMAGE_SENSOR != 0 {
            Sensor::Image
        } else if answers.continued & ADVANCED_GESTURE_MODE != 0 {
            Sensor::Profile
        } else {
            Sensor::Counting { counts: answers.capabilities & MULTI_FINGER != 0 }
        };
        let clickpad = answers.continued & CLICKPAD != 0;
        let stick_buttons = answers.buttons & STICK_BUTTONS != 0;
        let extra = if stick_buttons { 0 } else { answers.extra_buttons() };
        // Each edge the pad does not say is the nominal one, as Linux
        // takes it (`set_abs_position_params`).
        let given = |said: i32, nominal: i32| if said == 0 { nominal } else { said };
        let (smallest, largest) =
            (Answers::coordinates(answers.smallest), Answers::coordinates(answers.largest));
        let x = (given(smallest.0, NOMINAL_X.0), given(largest.0, NOMINAL_X.1));
        let y = (given(smallest.1, NOMINAL_Y.0), given(largest.1, NOMINAL_Y.1));
        let guessed = ((x.1 - x.0) / GUESSED_MM.0, (y.1 - y.0) / GUESSED_MM.1);
        let resolution = answers.units_per_mm();
        let mut buttons = if clickpad { LEFT } else { LEFT | RIGHT };
        if !clickpad && answers.capabilities & MIDDLE_BUTTON != 0 {
            buttons |= MIDDLE;
        }
        buttons |= ((1 << extra) - 1) << EXTRA_SHIFT;
        let mut props = 0;
        if clickpad {
            props |= 1 << INPUT_PROP_BUTTONPAD;
            if TOP_STRIP_PADS.contains(&machine.aux_hid) && !stick_buttons {
                props |= 1 << INPUT_PROP_TOPBUTTONPAD;
            }
        }
        if sensor == Sensor::Profile {
            props |= 1 << INPUT_PROP_SEMI_MT;
        }
        let (slots, fingers) = match sensor {
            Sensor::Image => (2, 5),
            Sensor::Profile => (2, 3),
            Sensor::Counting { counts: true } => (1, 3),
            Sensor::Counting { counts: false } => (1, 1),
        };
        let shape = Shape {
            x,
            y,
            resolution: resolution.unwrap_or(guessed),
            pressure_max: PRESSURE_MAX,
            major_max: 0,
            palms: answers.capabilities & PALM_DETECT != 0,
            slots,
            fingers,
            buttons,
            props,
        };
        Ok(Synaptics {
            answers: *answers,
            sensor,
            reporter: Reporter::new(&shape),
            shape,
            clickpad,
            extra,
            stick_buttons,
            size_guessed: resolution.is_none(),
            stick: None,
            framer: Framer::default(),
            strict: None,
            touching: false,
            second: None,
            count: 0,
            extra_down: 0,
        })
    }

    /// Sets the mode byte and advanced gestures, turns reporting on, and
    /// then the TrackPoint behind the pass-through port, if one answers.
    fn turn_on(&mut self, port: &mut dyn Port) -> Result<(), Failure> {
        command::synaptics_set(port, ABSOLUTE | HIGH_RATE | NO_GESTURES | W_MODE, SET_MODE)?;
        if matches!(self.sensor, Sensor::Image | Sensor::Profile) {
            command::synaptics_set(port, ADVANCED_GESTURES, SET_ADVANCED_GESTURES)?;
        }
        command::send(port, &[ENABLE])?;
        if self.answers.capabilities & PASS_THROUGH_PORT != 0 {
            let mut pass_through = PassThrough { port, framer: Framer::default() };
            // A pass-through port with nothing behind it is not the pad's
            // failure.
            if command::send(&mut pass_through, &[SET_DEFAULTS, ENABLE]).is_ok() {
                self.stick = Some(Stick::new());
            }
        }
        Ok(())
    }

    /// What the hub is told of it.
    pub fn about(&self, place: &str) -> About {
        super::fingers::about(self.name(), place, &self.shape)
    }

    /// Whether it has a TrackPoint: one answered behind its pass-through
    /// port, whose buttons may be wired to the pad.
    pub fn has_stick(&self) -> bool {
        self.stick.is_some()
    }

    /// Whether it gave no resolution, so that its size is taken as 70 by
    /// 50 mm.
    pub fn size_guessed(&self) -> bool {
        self.size_guessed
    }

    /// Its kind, in words.
    pub fn name(&self) -> &'static str {
        match self.sensor {
            Sensor::Image => "Synaptics touchpad (image sensor)",
            Sensor::Profile => "Synaptics touchpad (profile sensor)",
            Sensor::Counting { .. } => "Synaptics touchpad",
        }
    }

    /// The pad sent `byte` at `now_ns`.
    pub fn feed(&mut self, byte: u8, now_ns: u64, out: &mut Out) -> Fed {
        let strict = self.strict == Some(true);
        let packet = match self.framer.feed(byte, now_ns, &|bytes| fits(strict, bytes)) {
            Framed::More => return Fed::Quiet,
            Framed::Lost(how) => return Fed::Lost(how),
            Framed::Packet(packet) => packet,
        };
        if self.strict.is_none() {
            self.strict = Some(packet[0] & 0x08 == 0 && packet[3] & 0x08 == 0);
        }
        let w = w_of(packet);
        if w == W_PASS_THROUGH && self.answers.capabilities & PASS_THROUGH_PORT != 0 {
            let Some(stick) = &mut self.stick else { return Fed::Quiet };
            return match stick.guest([packet[1], packet[4], packet[5]], now_ns, &mut out.stick) {
                Ok(()) => Fed::Said,
                Err(lost) => Fed::Lost(lost),
            };
        }
        if w == W_ADVANCED && matches!(self.sensor, Sensor::Image | Sensor::Profile) {
            self.advanced(packet);
            return Fed::Quiet;
        }
        let frame = self.frame(packet);
        self.reporter.write(&frame, &mut out.pad);
        let wired = self.wired_stick_buttons();
        if self.stick_buttons
            && let Some(stick) = &mut self.stick
        {
            stick.wired(wired, &mut out.stick);
        }
        Fed::Said
    }

    /// Lets go of every finger and button.
    pub fn release(&mut self, out: &mut Out) {
        self.reporter.write(&Frame::default(), &mut out.pad);
        if let Some(stick) = &mut self.stick {
            stick.release(&mut out.stick);
        }
        (self.touching, self.second, self.count, self.extra_down) = (false, None, 0, 0);
    }

    /// An advanced gesture packet: on an image sensor its kind is in byte
    /// 5; a profile sensor sends only the second finger. The second
    /// finger is at half resolution, its Z too.
    fn advanced(&mut self, packet: [u8; PACKET_LEN]) {
        let kind = match self.sensor {
            Sensor::Image => (packet[5] & 0x30) >> 4,
            _ => ADVANCED_FINGER,
        };
        if kind == ADVANCED_COUNT {
            self.count = packet[1].min(5);
            return;
        }
        if kind != ADVANCED_FINGER {
            return;
        }
        let x = ((i32::from(packet[4] & 0x0f) << 8) | i32::from(packet[1])) << 1;
        let y = ((i32::from(packet[4] & 0xf0) << 4) | i32::from(packet[2])) << 1;
        let z = (i32::from(packet[3] & 0x30) | i32::from(packet[5] & 0x0f)) << 1;
        self.second = Some(Touch { x, y: self.turned_over(y), pressure: z, ..Touch::default() });
    }

    /// The frame an ordinary packet says.
    fn frame(&mut self, packet: [u8; PACKET_LEN]) -> Frame {
        let [first, _, z, fourth, _, _] = packet;
        let w = w_of(packet);
        let z = i32::from(z);
        let mut x = ((i32::from(fourth & 0x10)) << 8)
            | (i32::from(packet[1] & 0x0f) << 8)
            | i32::from(packet[4]);
        let mut y = ((i32::from(fourth & 0x20)) << 7)
            | (i32::from(packet[1] & 0xf0) << 4)
            | i32::from(packet[5]);
        let marked = (first ^ fourth) & 0x02 != 0;
        let extra_bits = self.answers.extra_buttons().div_ceil(2);
        if marked && extra_bits > 0 {
            // A marked packet's low bits of X and Y are the extra
            // buttons, not the position.
            let mask = (1 << extra_bits) - 1;
            let (across, down) = (u32::from(packet[4]) & mask, u32::from(packet[5]) & mask);
            self.extra_down = across | (down << extra_bits);
            // At most 15: four bits.
            (x, y) = (x & !(mask as i32), y & !(mask as i32));
        } else if !matches!(self.answers.firmware(), FIRMWARE_8_1 | FIRMWARE_8_2) {
            self.extra_down = 0;
        }
        self.touching = if self.touching { z >= LIFT_Z } else { z >= TOUCH_Z };
        if !self.touching {
            // The next touch starts its own count and second finger.
            (self.second, self.count) = (None, 0);
        }
        let palm = self.shape.palms && w >= W_PALM;
        let main = Touch { x, y: self.turned_over(y), pressure: z, major: 0, palm };
        let count = match (self.touching, w) {
            (false, _) => 0,
            (true, W_TWO_FINGERS) => 2,
            (true, W_THREE_FINGERS) if self.sensor == Sensor::Image => self.count.max(3),
            (true, W_THREE_FINGERS) => 3,
            (true, _) => 1,
        };
        let count = match self.sensor {
            Sensor::Counting { counts: false } => count.min(1),
            _ => count,
        };
        let mut frame = Frame {
            fingers: if palm { 0 } else { count },
            buttons: self.buttons(packet),
            ..Frame::default()
        };
        let second = self.second.filter(|_| count >= 2);
        let placed = match (self.touching, self.sensor, second) {
            (false, ..) => [None, None],
            (true, Sensor::Image, _) => {
                place_two(&self.reporter.sent().touches, [Some(main), second])
            }
            (true, Sensor::Profile, Some(second)) => corners(&main, &second),
            (true, ..) => [Some(main), None],
        };
        frame.touches[..2].copy_from_slice(&placed);
        frame
    }

    /// The buttons a packet holds down, as [`Frame::buttons`].
    fn buttons(&self, packet: [u8; PACKET_LEN]) -> u16 {
        let [first, .., fourth, _, _] = packet;
        // A ClickPad's one button, and a middle button, are where bit 0
        // of bytes 0 and 3 differ.
        let differs = (first ^ fourth) & 0x01 != 0;
        let mut buttons =
            if self.clickpad { if differs { LEFT } else { 0 } } else { u16::from(first & 0x03) };
        if !self.clickpad && self.shape.buttons & MIDDLE != 0 && differs {
            buttons |= MIDDLE;
        }
        // BTN_0 is the first bit of byte 4's, BTN_1 the first of byte 5's,
        // and so on in turn.
        let extra_bits = self.answers.extra_buttons().div_ceil(2);
        for button in 0..self.extra {
            let bit = (button / 2) + (button % 2) * extra_bits;
            if self.extra_down & (1 << bit) != 0 {
                buttons |= 1 << (EXTRA_SHIFT + button);
            }
        }
        buttons
    }

    /// The TrackPoint's buttons wired to the pad, as its packets' are:
    /// left, right and middle, from the extra buttons' left, middle and
    /// right.
    fn wired_stick_buttons(&self) -> u8 {
        let down = |bit: u32| u8::from(self.extra_down & (1 << bit) != 0);
        down(0) | (down(2) << 1) | (down(1) << 2)
    }

    /// `y` as the hub counts it: the pad counts upward.
    fn turned_over(&self, y: i32) -> i32 {
        self.shape.y.0 + self.shape.y.1 - y
    }
}

/// W of a packet: bits 5 and 4 of byte 0 are its bits 3 and 2, bit 2 of
/// byte 0 its bit 1, and bit 2 of byte 3 its bit 0.
fn w_of(packet: [u8; PACKET_LEN]) -> u8 {
    ((packet[0] & 0x30) >> 2) | ((packet[0] & 0x04) >> 1) | ((packet[3] & 0x04) >> 2)
}

/// Whether `bytes` can start a packet: byte 0's two high bits are 10 and
/// byte 3's are 11, and where `strict`, bit 3 of both is clear.
fn fits(strict: bool, bytes: &[u8]) -> bool {
    let mask = if strict { 0xc8 } else { 0xc0 };
    let first = bytes[0] & mask == 0x80;
    let fourth = bytes.get(3).is_none_or(|&byte| byte & mask == 0xc0);
    first && fourth
}

/// A profile sensor's two places as the corners of the box around the
/// fingers, as Linux reports them: the smaller X and Y in the first slot.
fn corners(a: &Touch, b: &Touch) -> [Option<Touch>; 2] {
    let low = Touch { x: a.x.min(b.x), y: a.y.min(b.y), ..*a };
    let high = Touch { x: a.x.max(b.x), y: a.y.max(b.y), ..*a };
    [Some(low), Some(high)]
}

/// The pad's pass-through port as a port of its own, for the TrackPoint
/// behind it: a byte for the TrackPoint travels as a special command
/// that Set Sample Rate 0x28 completes, and each byte it answers comes
/// back as byte 1 of a pass-through packet (W 3). The pad's own packets
/// in between are dropped.
pub struct PassThrough<'a> {
    port: &'a mut dyn Port,
    framer: Framer,
}

impl Port for PassThrough<'_> {
    fn send(&mut self, byte: u8) -> bool {
        command::synaptics_set(self.port, byte, TO_PASS_THROUGH).is_ok()
    }

    fn receive(&mut self, deadline_ns: u64) -> Option<(u64, u8)> {
        loop {
            let (at_ns, byte) = self.port.receive(deadline_ns)?;
            if let Framed::Packet(packet) =
                self.framer.feed(byte, at_ns, &|bytes| fits(false, bytes))
                && w_of(packet) == W_PASS_THROUGH
            {
                return Some((at_ns, packet[1]));
            }
        }
    }

    fn now_ns(&self) -> u64 {
        self.port.now_ns()
    }
}

// The slots of a pad that places two fingers fit a frame.
const _: () = assert!(SLOTS >= 2);

#[cfg(test)]
mod tests;
