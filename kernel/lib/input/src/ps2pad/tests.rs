// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use radix_abi::input::{
    ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_MT_TRACKING_ID, BTN_LEFT,
    BTN_TOOL_DOUBLETAP, BTN_TOOL_TRIPLETAP, INPUT_PROP_BUTTONPAD, INPUT_PROP_SEMI_MT, REL_X, REL_Y,
};

use super::sim::{Kind, SimulatedPad};
use super::*;
use crate::event::Said;
use crate::ps2::{ENABLE, ERROR, Failure, RESET, SET_RATE, SET_RESOLUTION};

const MS: u64 = 1_000_000;

/// A port to a simulated pad: a millisecond for each byte either way, and
/// the time of the deadline once the pad has nothing more to say.
struct SimPort {
    pad: SimulatedPad,
    now_ns: u64,
    queue: VecDeque<u8>,
    /// Every byte sent to the pad.
    sent: Vec<u8>,
}

impl SimPort {
    fn new(kind: Kind) -> SimPort {
        SimPort::with(SimulatedPad::new(kind))
    }

    fn with(pad: SimulatedPad) -> SimPort {
        SimPort { pad, now_ns: 0, queue: VecDeque::new(), sent: Vec::new() }
    }
}

impl Port for SimPort {
    fn send(&mut self, byte: u8) -> bool {
        self.now_ns += MS;
        self.sent.push(byte);
        self.queue.extend(self.pad.answer(byte).as_slice());
        true
    }

    fn receive(&mut self, deadline_ns: u64) -> Option<(u64, u8)> {
        let Some(byte) = self.queue.pop_front() else {
            self.now_ns = self.now_ns.max(deadline_ns);
            return None;
        };
        self.now_ns += MS;
        Some((self.now_ns, byte))
    }

    fn now_ns(&self) -> u64 {
        self.now_ns
    }
}

/// A port with no device on it.
struct DeafPort(u64);

impl Port for DeafPort {
    fn send(&mut self, _byte: u8) -> bool {
        true
    }

    fn receive(&mut self, deadline_ns: u64) -> Option<(u64, u8)> {
        self.0 = self.0.max(deadline_ns);
        None
    }

    fn now_ns(&self) -> u64 {
        self.0
    }
}

fn find_on(port: &mut SimPort) -> Found {
    find(port, &Machine::default())
}

/// The pad `kind` is found as.
fn pad_of(kind: Kind) -> (Pad, SimPort) {
    let mut port = SimPort::new(kind);
    let Found::Pad(pad) = find_on(&mut port) else { panic!("{kind:?} is not found as a pad") };
    (pad, port)
}

/// What one byte of a stream did.
struct Heard {
    fed: Fed,
    pad: Vec<Said>,
    stick: Vec<Said>,
}

/// Feeds `pad` the stream `name` of its simulated device a millisecond a
/// byte, from the port's time on.
fn play(pad: &mut Pad, port: &SimPort, name: &str) -> Vec<Heard> {
    let bytes = port.pad.stream(name).unwrap_or_else(|| panic!("no stream {name}"));
    let mut out = Out::default();
    let mut now_ns = port.now_ns;
    let mut heard = Vec::new();
    for &byte in bytes {
        now_ns += MS;
        let fed = pad.feed(byte, now_ns, &mut out);
        heard.push(Heard {
            fed,
            pad: out.pad.as_slice().to_vec(),
            stick: out.stick.as_slice().to_vec(),
        });
    }
    heard
}

fn pad_said(heard: &[Heard]) -> Vec<Said> {
    heard.iter().flat_map(|heard| heard.pad.iter().copied()).collect()
}

fn stick_said(heard: &[Heard]) -> Vec<Said> {
    heard.iter().flat_map(|heard| heard.stick.iter().copied()).collect()
}

/// How many fingers landed: tracking IDs that are not -1.
fn landings(said: &[Said]) -> usize {
    said.iter().filter(|said| said.code == ABS_MT_TRACKING_ID && said.value >= 0).count()
}

/// The bytes of a Synaptics special command that carries `byte`.
fn special(byte: u8) -> Vec<u8> {
    let mut bytes = alloc::vec![0xe6];
    for shift in [6, 4, 2, 0] {
        bytes.extend([SET_RESOLUTION, (byte >> shift) & 0x03]);
    }
    bytes
}

fn special_set(byte: u8, rate: u8) -> Vec<u8> {
    let mut bytes = special(byte);
    bytes.extend([SET_RATE, rate]);
    bytes
}

/// The bytes of an Elantech register write, `version_4` or not.
fn write(version_4: bool, register: u8, value: u8) -> Vec<u8> {
    let mut bytes = alloc::vec![0xf8, 0x00, 0xf8, register];
    if version_4 {
        bytes.extend([0xf8, 0x00]);
    }
    bytes.extend([0xf8, value, 0xe6]);
    bytes
}

#[test]
fn each_simulated_pad_is_found_as_what_it_is() {
    let kinds = [
        (Kind::SynapticsImage, "Synaptics touchpad (image sensor)", 2, true),
        (Kind::SynapticsProfile, "Synaptics touchpad (profile sensor)", 2, false),
        (Kind::ElantechVersion4, "Elantech touchpad (version 4)", 5, true),
        (Kind::ElantechVersion4Crc, "Elantech touchpad (version 4)", 5, true),
        (Kind::ElantechVersion3, "Elantech touchpad (version 3)", 2, false),
    ];
    for (kind, name, slots, has_stick) in kinds {
        let (pad, _) = pad_of(kind);
        assert_eq!(pad.name(), name);
        let about = pad.about("i8042/aux");
        assert_eq!(about.slots, slots, "{name}");
        assert_eq!(pad.stick("i8042/aux").is_some(), has_stick, "{name}");
        let semi = matches!(kind, Kind::SynapticsProfile | Kind::ElantechVersion3);
        assert_eq!(about.props.has(INPUT_PROP_SEMI_MT), semi, "{name}");
        assert!(about.keys.has(BTN_TOOL_DOUBLETAP), "{name}");
    }
}

#[test]
fn the_image_sensor_pad_is_a_clickpad_and_its_stick_a_pointing_stick() {
    let (pad, _) = pad_of(Kind::SynapticsImage);
    assert!(pad.about("p").props.has(INPUT_PROP_BUTTONPAD));
    let stick = pad.stick("p").expect("a TrackPoint");
    assert!(stick.moves.has(REL_X) && stick.keys.has(BTN_LEFT));
}

#[test]
fn the_image_sensor_pad_gets_its_mode_byte_advanced_gestures_and_reporting() {
    let (_, port) = pad_of(Kind::SynapticsImage);
    // 0xc5: absolute, 80 packets a second, its own taps off, W mode.
    let mut expected = special_set(0xc5, 0x14);
    expected.extend(special_set(0x03, 0xc8));
    expected.push(ENABLE);
    // Set Defaults and Enable to the TrackPoint.
    expected.extend(special_set(0xf6, 0x28));
    expected.extend(special_set(ENABLE, 0x28));
    assert!(port.sent.ends_with(&expected), "{:02x?}", port.sent);
    assert_eq!(port.sent[0], RESET);
}

#[test]
fn the_version_4_pad_gets_its_register_before_and_after_the_rate_and_reporting() {
    let (_, port) = pad_of(Kind::ElantechVersion4);
    let mut expected = write(true, 0x07, 0x01);
    expected.extend([SET_RATE, 100]);
    expected.extend(write(true, 0x07, 0x01));
    expected.push(ENABLE);
    assert!(port.sent.ends_with(&expected), "{:02x?}", port.sent);
}

#[test]
fn the_version_3_pad_gets_register_0x10_once() {
    let (_, port) = pad_of(Kind::ElantechVersion3);
    let mut expected = write(false, 0x10, 0x0b);
    expected.extend([SET_RATE, 100, ENABLE]);
    assert!(port.sent.ends_with(&expected), "{:02x?}", port.sent);
}

#[test]
fn a_resend_in_the_middle_of_a_question_still_finds_the_pad() {
    for (kind, byte) in [(Kind::SynapticsImage, 0xe9), (Kind::ElantechVersion4, 0xf8)] {
        let mut pad = SimulatedPad::new(kind);
        pad.resend_once(byte);
        let mut port = SimPort::with(pad);
        assert!(matches!(find_on(&mut port), Found::Pad(_)), "{kind:?}");
        // The byte went out twice where it was the first of its kind.
        let first = port.sent.iter().position(|&sent| sent == byte).unwrap();
        assert_eq!(port.sent[first + 1], byte, "{kind:?}");
    }
}

#[test]
fn a_mouse_that_answers_the_knock_but_has_a_rate_for_a_version_is_a_mouse() {
    let mut port = SimPort::new(Kind::KnockingMouse);
    assert!(matches!(find_on(&mut port), Found::Mouse(Left::NotAPad)));
}

#[test]
fn a_plain_mouse_is_a_mouse() {
    let mut port = SimPort::new(Kind::Mouse);
    assert!(matches!(find_on(&mut port), Found::Mouse(Left::NotAPad)));
}

#[test]
fn a_pad_that_refuses_absolute_mode_is_a_mouse_that_says_why() {
    let mut port = SimPort::new(Kind::SynapticsRefusing);
    let Found::Mouse(left) = find_on(&mut port) else { panic!("not left as a mouse") };
    assert_eq!(left, Left::Refused(Maker::Synaptics, Failure::Error));
    assert_eq!(port.sent.last(), Some(&0x14));
}

#[test]
fn a_port_with_no_device_fails_the_reset() {
    let found = find(&mut DeafPort(0), &Machine::default());
    assert!(matches!(found, Found::Failed(Failed::Command(Stage::Reset, Failure::Silent))));
}

/// Sends `bytes` to `pad` and returns the answer to the last.
fn send_all(pad: &mut SimulatedPad, bytes: &[u8]) -> Vec<u8> {
    let mut last = Vec::new();
    for &byte in bytes {
        last = pad.answer(byte).as_slice().to_vec();
    }
    last
}

#[test]
fn the_stick_answers_through_the_pad_only_in_absolute_mode_once_enabled() {
    let mut pad = SimulatedPad::new(Kind::SynapticsImage);
    assert_eq!(send_all(&mut pad, &special_set(0xf6, 0x28)), [0xfa]);
    send_all(&mut pad, &special_set(0xc5, 0x14));
    assert_eq!(send_all(&mut pad, &special_set(0xf6, 0x28)), [0xfa]);
    send_all(&mut pad, &[ENABLE]);
    let answer = send_all(&mut pad, &special_set(0xf6, 0x28));
    // The pad's acknowledgment, then the TrackPoint's in a W 3 packet.
    assert_eq!(answer, [0xfa, 0x84, 0xfa, 0x00, 0xc4, 0x00, 0x00]);
}

#[test]
fn two_fingers_on_an_image_sensor_fill_two_slots() {
    let (mut pad, port) = pad_of(Kind::SynapticsImage);
    let said = pad_said(&play(&mut pad, &port, "two-fingers"));
    assert_eq!(landings(&said), 2);
    assert!(said.contains(&Said::key(BTN_TOOL_DOUBLETAP, true)));
    assert!(said.contains(&Said::at(ABS_MT_SLOT, 1)));
    // Y is turned over: nominal 1408 and 4448 make 5856 less the pad's.
    for (x, y) in [(2000, 5856 - 2500), (3600, 5856 - 3000)] {
        assert!(said.contains(&Said::at(ABS_MT_POSITION_X, x)), "x {x}");
        assert!(said.contains(&Said::at(ABS_MT_POSITION_Y, y)), "y {y}");
    }
    assert!(said.contains(&Said::key(BTN_TOOL_DOUBLETAP, false)));
}

#[test]
fn two_fingers_on_a_profile_sensor_are_the_corners_of_a_box() {
    let (mut pad, port) = pad_of(Kind::SynapticsProfile);
    let said = pad_said(&play(&mut pad, &port, "two-fingers"));
    assert_eq!(landings(&said), 2);
    assert!(said.contains(&Said::key(BTN_TOOL_DOUBLETAP, true)));
}

#[test]
fn a_count_of_three_is_three_fingers() {
    let (mut pad, port) = pad_of(Kind::SynapticsImage);
    let said = pad_said(&play(&mut pad, &port, "three-fingers"));
    assert!(said.contains(&Said::key(BTN_TOOL_TRIPLETAP, true)));
    assert!(said.contains(&Said::key(BTN_TOOL_TRIPLETAP, false)));
}

#[test]
fn a_press_on_a_clickpad_is_the_left_button() {
    let (mut pad, port) = pad_of(Kind::SynapticsImage);
    let said = pad_said(&play(&mut pad, &port, "click"));
    let down = said.iter().position(|said| *said == Said::key(BTN_LEFT, true));
    let up = said.iter().position(|said| *said == Said::key(BTN_LEFT, false));
    assert!(down.is_some() && down < up, "{said:?}");
}

#[test]
fn the_stick_behind_a_synaptics_pad_moves_and_clicks_on_its_own_device() {
    let (mut pad, port) = pad_of(Kind::SynapticsImage);
    let heard = play(&mut pad, &port, "stick");
    // The mouse counts up, the hub down.
    let expected = [
        Said::moved(REL_X, 5),
        Said::moved(REL_Y, -3),
        Said::key(BTN_LEFT, true),
        Said::key(BTN_LEFT, false),
    ];
    assert_eq!(stick_said(&heard), expected);
    assert!(pad_said(&heard).is_empty());
}

#[test]
fn a_reset_after_a_packet_is_a_pad_that_reset_itself() {
    for kind in [
        Kind::SynapticsImage,
        Kind::ElantechVersion4,
        Kind::ElantechVersion4Crc,
        Kind::ElantechVersion3,
    ] {
        let (mut pad, port) = pad_of(kind);
        let heard = play(&mut pad, &port, "reset");
        assert_eq!(heard.last().map(|heard| heard.fed), Some(Fed::Lost(Feed::Reset)), "{kind:?}");
        assert!(heard[..heard.len() - 1].iter().all(|heard| heard.fed != Fed::Lost(Feed::Reset)));
    }
}

#[test]
fn two_fingers_on_a_version_4_pad_are_placed_and_one_of_them_moves() {
    for kind in [Kind::ElantechVersion4, Kind::ElantechVersion4Crc] {
        let (mut pad, port) = pad_of(kind);
        let said = pad_said(&play(&mut pad, &port, "two-fingers"));
        assert_eq!(landings(&said), 2, "{kind:?}");
        assert!(said.contains(&Said::key(BTN_TOOL_DOUBLETAP, true)), "{kind:?}");
        assert!(said.contains(&Said::at(ABS_MT_SLOT, 1)), "{kind:?}");
        // The first finger moves 3 right.
        assert!(said.contains(&Said::at(ABS_MT_POSITION_X, 1003)), "{kind:?}");
        assert!(said.contains(&Said::key(BTN_TOOL_DOUBLETAP, false)), "{kind:?}");
    }
}

#[test]
fn the_stick_of_a_version_4_pad_moves_and_clicks_on_its_own_device() {
    for kind in [Kind::ElantechVersion4, Kind::ElantechVersion4Crc] {
        let (mut pad, port) = pad_of(kind);
        let heard = play(&mut pad, &port, "stick");
        let said = stick_said(&heard);
        assert_eq!(said[..2], [Said::moved(REL_X, 10), Said::moved(REL_Y, -4)], "{kind:?}");
        assert!(said.contains(&Said::key(BTN_LEFT, true)), "{kind:?}");
    }
}

#[test]
fn the_head_and_tail_of_a_version_3_pad_are_two_corners() {
    let (mut pad, port) = pad_of(Kind::ElantechVersion3);
    let said = pad_said(&play(&mut pad, &port, "two-fingers"));
    assert_eq!(landings(&said), 2);
    assert!(said.contains(&Said::key(BTN_TOOL_DOUBLETAP, true)));
    assert!(said.contains(&Said::at(ABS_MT_POSITION_X, 1000)));
    assert!(said.contains(&Said::at(ABS_MT_POSITION_X, 2000)));
}

/// What can start a packet in the tests of the framer: byte 0's bits 7
/// and 3 are 1 and 0, byte 3's two high bits 11.
fn fits(bytes: &[u8]) -> bool {
    bytes[0] & 0xc8 == 0x80 && bytes.get(3).is_none_or(|&byte| byte & 0xc0 == 0xc0)
}

const PACKET: [u8; PACKET_LEN] = [0x84, 1, 2, 0xc4, 3, 4];

fn frame(framer: &mut Framer, bytes: &[u8], start_ns: u64) -> Vec<Framed> {
    let times = (0..).map(|step| start_ns + step * MS);
    bytes.iter().zip(times).map(|(&byte, at)| framer.feed(byte, at, &fits)).collect()
}

#[test]
fn six_bytes_that_fit_are_a_packet() {
    let mut framer = Framer::default();
    let framed = frame(&mut framer, &PACKET, 0);
    assert!(framed[..5].iter().all(|framed| *framed == Framed::More));
    assert_eq!(framed[5], Framed::Packet(PACKET));
}

#[test]
fn a_packet_that_lost_a_byte_is_dropped_one_byte_at_a_time_until_the_next_one_fits() {
    let mut framer = Framer::default();
    let mut stream = alloc::vec![0x01];
    // The first packet lost its second byte, and runs into the next.
    stream.extend([0x84, 2, 0xc4, 3, 4]);
    stream.extend(PACKET);
    let framed = frame(&mut framer, &stream, 0);
    assert_eq!(framed.last(), Some(&Framed::Packet(PACKET)));
    let packets = framed.iter().filter(|framed| matches!(framed, Framed::Packet(_))).count();
    assert_eq!(packets, 1);
}

#[test]
fn a_packet_that_waits_half_a_second_for_a_byte_is_dropped() {
    let mut framer = Framer::default();
    assert_eq!(frame(&mut framer, &PACKET[..3], 0), [Framed::More; 3]);
    let late = 2 * MS + PACKET_GAP_NS + 1;
    let framed = frame(&mut framer, &PACKET, late);
    assert_eq!(framed[5], Framed::Packet(PACKET));
}

#[test]
fn a_gap_of_exactly_half_a_second_is_kept() {
    let mut framer = Framer::default();
    assert_eq!(framer.feed(PACKET[0], 0, &fits), Framed::More);
    assert_eq!(framer.feed(PACKET[1], PACKET_GAP_NS, &fits), Framed::More);
    let framed = frame(&mut framer, &PACKET[2..], PACKET_GAP_NS + MS);
    assert_eq!(framed[3], Framed::Packet(PACKET));
}

#[test]
fn ten_bytes_dropped_within_a_second_are_a_stream_that_cannot_be_followed() {
    let mut framer = Framer::default();
    for step in 0..9 {
        assert_eq!(framer.feed(0x01, step * 100 * MS, &fits), Framed::More);
    }
    assert_eq!(framer.feed(0x01, 900 * MS, &fits), Framed::Lost(Feed::Garbled));
    // The count starts over.
    assert_eq!(framer.feed(0x01, 901 * MS, &fits), Framed::More);
}

#[test]
fn ten_drops_spread_over_more_than_a_second_are_not() {
    let mut framer = Framer::default();
    for step in 0..30 {
        assert_eq!(framer.feed(0x01, step * 150 * MS, &fits), Framed::More);
    }
}

#[test]
fn a_self_test_byte_and_a_zero_between_packets_is_a_reset() {
    let mut framer = Framer::default();
    let framed = frame(&mut framer, &[0x84, 1, 2, 0xc4, 3, 4, 0xaa, 0x00], 0);
    assert_eq!(framed[6], Framed::More);
    assert_eq!(framed[7], Framed::Lost(Feed::Reset));
}

#[test]
fn a_self_test_byte_that_ends_a_packet_and_a_zero_are_no_reset() {
    let mut framer = Framer::default();
    let mut stream = alloc::vec![0x84, 1, 2, 0xc4, 3, 0xaa, 0x00];
    stream.extend(PACKET);
    let framed = frame(&mut framer, &stream, 0);
    assert!(!framed.iter().any(|framed| matches!(framed, Framed::Lost(_))));
    assert_eq!(framed.last(), Some(&Framed::Packet(PACKET)));
}

#[test]
fn a_reset_is_not_a_garbled_stream_however_many_drops_came_before() {
    let mut framer = Framer::default();
    for step in 0..9 {
        framer.feed(0x01, step * MS, &fits);
    }
    assert_eq!(framer.feed(0xaa, 10 * MS, &fits), Framed::Lost(Feed::Garbled));
    assert_eq!(framer.feed(0x00, 11 * MS, &fits), Framed::Lost(Feed::Reset));
    assert_eq!(framer.feed(0x01, 12 * MS, &fits), Framed::More);
}

#[test]
fn a_refusing_pad_answers_error_to_the_rate_that_sets_the_mode() {
    let mut pad = SimulatedPad::new(Kind::SynapticsRefusing);
    assert_eq!(send_all(&mut pad, &special_set(0xc5, 0x14)), [ERROR]);
}
