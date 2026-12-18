// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packets written from `elantech.rst`'s layouts, read back.

use alloc::vec::Vec;

use radix_abi::input::{
    ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_MT_TOUCH_MAJOR, ABS_MT_TRACKING_ID,
    BTN_LEFT, BTN_RIGHT, BTN_TOOL_DOUBLETAP, BTN_TOOL_FINGER, BTN_TOOL_QUINTTAP,
    BTN_TOOL_TRIPLETAP, INPUT_PROP_BUTTONPAD, INPUT_PROP_SEMI_MT, REL_X, REL_Y,
};

use super::*;
use crate::event::Said;

/// The firmware versions: a version 4 pad (IC body 6), one with check
/// bits, one with its button under the surface, and a version 3 pad.
const V4: u32 = 0x46_0f01;
const V4_CRC: u32 = V4 | CRC_ENABLED;
const V4_CLICKPAD: u32 = V4 | CLICKPAD;
const V3: u32 = 0x35_0f01;

/// A pad with `firmware`, a TrackPoint, 15 traces across, and the
/// largest X and Y 1400 and 900.
fn pad(firmware: u32) -> Elantech {
    let answers = Answers {
        firmware,
        capabilities: TRACKPOINT | (15 << 8) | 0x0a,
        sample: 0x00_0064,
        firmware_id: 0x35_7884,
        resolution: 0x00_2200,
    };
    Elantech::new(&answers, &Machine::default()).expect("a pad spoken to")
}

/// Version 4's packets: a status naming fingers, a head placing finger
/// `id` (from 1), a motion moving two fingers by signed bytes.
fn status(fingers: u8, buttons: u8) -> [u8; 6] {
    [0x04 | buttons, fingers, 0, 0x10, 0, 0]
}

fn head(id: u8, x: u16, y: u16, pressure: u8, traces: u8) -> [u8; 6] {
    let high = (pressure & 0xf0) | (x >> 8) as u8;
    let low = ((pressure & 0x0f) << 4) | (y >> 8) as u8;
    [(traces << 4) | 0x04, high, x as u8, (id << 5) | 0x11, low, y as u8]
}

fn motion(first: (u8, i8, i8), second: (u8, i8, i8), heavy: bool) -> [u8; 6] {
    let weight = if heavy { 0x10 } else { 0 };
    [
        (first.0 << 5) | weight | 0x04,
        first.1 as u8,
        first.2 as u8,
        (second.0 << 5) | 0x12,
        second.1 as u8,
        second.2 as u8,
    ]
}

/// Version 3's packet for `fingers`, a head or (for two) a tail.
fn v3(fingers: u8, tail: bool, x: u16, y: u16) -> [u8; 6] {
    let (first, fourth) = if tail { (0x0c, 0x0c) } else { (0x04, 0x02) };
    [(fingers << 6) | first, (x >> 8) as u8, x as u8, fourth, (y >> 8) as u8, y as u8]
}

/// A TrackPoint packet: `dx` right, `up` up, nine bits each, `buttons`.
fn trackpoint(dx: i32, up: i32, buttons: u8) -> [u8; 6] {
    let (x_negative, y_negative) = (u8::from(dx < 0), u8::from(up < 0));
    [
        (y_negative << 5) | (x_negative << 4) | buttons,
        (1 - x_negative) << 7,
        (1 - y_negative) << 7,
        ((1 - y_negative) << 5) | ((1 - x_negative) << 4) | 0x06,
        dx as u8,
        up as u8,
    ]
}

fn feed(pad: &mut Elantech, packets: &[[u8; 6]]) -> (Vec<Said>, Vec<Said>) {
    let (mut said, mut stick, mut out) = (Vec::new(), Vec::new(), Out::default());
    for (at, byte) in packets.iter().flatten().enumerate() {
        out.clear();
        if pad.feed(*byte, at as u64 * 1_000_000, &mut out) == Fed::Said {
            said.extend_from_slice(out.pad.as_slice());
            stick.extend_from_slice(out.stick.as_slice());
        }
    }
    (said, stick)
}

fn has_all(said: &[Said], expected: &[Said]) {
    for each in expected {
        assert!(said.contains(each), "{each:?} missing from {said:?}");
    }
}

#[test]
fn version_4_places_fingers_by_status_and_head_packets() {
    let mut pad = pad(V4);
    // 0x357884: the largest X is 0x578 (1400), Y 0x384 (900).
    let (said, _) =
        feed(&mut pad, &[status(0b11, 0), head(1, 100, 200, 0x80, 3), head(2, 700, 800, 0x40, 2)]);
    has_all(
        &said,
        &[
            Said::at(ABS_MT_TRACKING_ID, 0),
            Said::at(ABS_MT_POSITION_X, 100),
            Said::at(ABS_MT_POSITION_Y, 700),
            // Three traces of 1400 / 14 each.
            Said::at(ABS_MT_TOUCH_MAJOR, 300),
            Said::at(ABS_MT_SLOT, 1),
            Said::at(ABS_MT_POSITION_Y, 100),
            Said::key(BTN_TOOL_DOUBLETAP, true),
        ],
    );
    // Slot 1 is still the one named, so the lift needs no ABS_MT_SLOT.
    let (said, _) = feed(&mut pad, &[status(0b01, 0)]);
    has_all(&said, &[Said::at(ABS_MT_TRACKING_ID, -1), Said::key(BTN_TOOL_FINGER, true)]);
}

#[test]
fn version_4_motion_moves_two_fingers_five_times_as_far_when_heavy() {
    let mut pad = pad(V4);
    feed(&mut pad, &[status(0b11, 0), head(1, 100, 200, 0x80, 3), head(2, 700, 800, 0x40, 2)]);
    let (said, _) = feed(&mut pad, &[motion((1, 10, 5), (2, -4, -2), false)]);
    has_all(
        &said,
        &[
            Said::at(ABS_MT_POSITION_X, 110),
            Said::at(ABS_MT_POSITION_Y, 695),
            Said::at(ABS_MT_POSITION_X, 696),
            Said::at(ABS_MT_POSITION_Y, 102),
        ],
    );
    let (said, _) = feed(&mut pad, &[motion((1, 10, 0), (0, 0, 0), true)]);
    has_all(&said, &[Said::at(ABS_MT_POSITION_X, 160)]);
}

#[test]
fn a_finger_number_past_the_slots_is_dropped() {
    let mut pad = pad(V4);
    let (said, _) = feed(&mut pad, &[head(6, 100, 200, 0x80, 3)]);
    assert!(said.is_empty());
}

#[test]
fn version_4_tells_five_fingers_apart() {
    let mut pad = pad(V4);
    let heads: Vec<[u8; 6]> =
        (1..=5).map(|id| head(id, u16::from(id) * 100, 300, 0x50, 2)).collect();
    let mut packets = alloc::vec![status(0b1_1111, 0)];
    packets.extend(heads);
    let (said, _) = feed(&mut pad, &packets);
    has_all(&said, &[Said::at(ABS_MT_SLOT, 4), Said::key(BTN_TOOL_QUINTTAP, true)]);
}

#[test]
fn check_bits_change_which_packets_fit() {
    // A head whose byte 0 has bit 3 set: a pad with check bits keeps
    // nothing fixed there, a pad without them drops it.
    let mut odd = head(1, 100, 200, 0x80, 3);
    odd[0] |= 0x08;
    assert!(feed(&mut pad(V4), &[odd]).0.is_empty());
    let (said, _) = feed(&mut pad(V4_CRC), &[odd]);
    assert!(said.contains(&Said::at(ABS_MT_POSITION_X, 100)));
}

#[test]
fn a_clickpads_one_button_is_either_bit() {
    let mut pad = pad(V4_CLICKPAD);
    let about = pad.about("ps2-aux");
    assert!(about.props.has(INPUT_PROP_BUTTONPAD));
    assert!(!about.keys.has(BTN_RIGHT));
    let (said, _) = feed(&mut pad, &[status(0, 0b10)]);
    assert!(said.contains(&Said::key(BTN_LEFT, true)));
    let mut plain = self::pad(V4);
    let (said, _) = feed(&mut plain, &[status(0, 0b10)]);
    assert!(said.contains(&Said::key(BTN_RIGHT, true)));
}

#[test]
fn version_3_reports_two_fingers_as_a_box_from_a_head_and_a_tail() {
    let mut pad = pad(V3);
    assert!(pad.about("ps2-aux").props.has(INPUT_PROP_SEMI_MT));
    let (said, _) = feed(&mut pad, &[v3(2, false, 800, 100)]);
    assert!(said.is_empty(), "a head waits for its tail");
    let (said, _) = feed(&mut pad, &[v3(2, true, 200, 600)]);
    has_all(
        &said,
        &[
            Said::at(ABS_MT_POSITION_X, 200),
            Said::at(ABS_MT_POSITION_Y, 300),
            Said::at(ABS_MT_POSITION_X, 800),
            Said::at(ABS_MT_POSITION_Y, 800),
            Said::key(BTN_TOOL_DOUBLETAP, true),
        ],
    );
    let (said, _) = feed(&mut pad, &[v3(3, false, 500, 500)]);
    has_all(&said, &[Said::key(BTN_TOOL_TRIPLETAP, true)]);
    let (said, _) = feed(&mut pad, &[v3(1, false, 500, 500)]);
    has_all(&said, &[Said::key(BTN_TOOL_FINGER, true)]);
}

#[test]
fn version_3s_debounce_packet_is_ignored() {
    let mut pad = pad(V3);
    assert!(feed(&mut pad, &[DEBOUNCE]).0.is_empty());
}

#[test]
fn trackpoint_packets_are_the_sticks_and_one_out_of_range_is_dropped() {
    for firmware in [V4, V4_CRC, V3] {
        let mut pad = pad(firmware);
        let (said, stick) = feed(&mut pad, &[trackpoint(-20, 7, 0b001)]);
        assert!(said.is_empty());
        let expected = [Said::moved(REL_X, -20), Said::moved(REL_Y, -7), Said::key(BTN_LEFT, true)];
        assert_eq!(stick, expected, "firmware {firmware:#x}");
        let (_, stick) = feed(&mut pad, &[trackpoint(200, 0, 0b001)]);
        assert!(stick.is_empty(), "firmware {firmware:#x}");
    }
}

#[test]
fn trackpoint_packets_take_the_four_sign_patterns_linux_checks() {
    // `elantech_report_trackpoint`'s patterns of bytes 0 to 3, each with
    // a move its signs allow, and the move read.
    let patterns = [
        ([0x30, 0x00, 0x00, 0x06], [0xff, 0xff], (-1, 1)),
        ([0x20, 0x80, 0x00, 0x16], [0x05, 0xfe], (5, 2)),
        ([0x10, 0x00, 0x80, 0x26], [0xfd, 0x04], (-3, -4)),
        ([0x00, 0x80, 0x80, 0x36], [0x06, 0x07], (6, -7)),
    ];
    for firmware in [V4, V4_CRC, V3] {
        let mut pad = pad(firmware);
        for ([b0, b1, b2, b3], [b4, b5], (dx, dy)) in patterns {
            let (said, stick) = feed(&mut pad, &[[b0, b1, b2, b3, b4, b5]]);
            assert!(said.is_empty());
            let expected = [Said::moved(REL_X, dx), Said::moved(REL_Y, dy)];
            assert_eq!(stick, expected, "firmware {firmware:#x}, byte 0 {b0:#04x}");
        }
    }
}

#[test]
fn a_mouse_that_answers_the_knock_is_told_by_its_firmware_version() {
    // A first byte of 0, or a sample rate as the third byte.
    assert!(!is_pad_firmware(0x00_4501));
    assert!(!is_pad_firmware(0x01_0264));
    assert!(is_pad_firmware(0x46_0f01));
    assert!(is_pad_firmware(0x02_0064));
    // A later version 4 pad whose revision is 20.
    assert!(is_pad_firmware(0x46_0f14));
}

#[test]
fn versions_1_and_2_and_a_broken_version_3_stay_mice() {
    let answers = |firmware, sample| Answers { firmware, sample, ..Answers::default() };
    let none = Machine::default();
    for firmware in [0x02_0022, 0x02_0600, 0x02_0800, 0x04_0201] {
        let left = Elantech::new(&answers(firmware, 0), &none).err();
        assert_eq!(left, Some(Left::Old(Maker::Elantech)), "firmware {firmware:#x}");
    }
    let left = Elantech::new(&answers(V3, 0x00_7400), &none).err();
    assert_eq!(left, Some(Left::BrokenAbsolute));
}

#[test]
fn fujitsus_listed_lifebooks_take_the_framing_with_check_bits() {
    let lifebook = Machine { maker: b"FUJITSU", product: b"LIFEBOOK E554", ..Machine::default() };
    let answers = Answers { firmware: V4, firmware_id: 0x35_7884, ..Answers::default() };
    let pad = Elantech::new(&answers, &lifebook).expect("spoken to");
    assert!(pad.framing.crc);
    assert!(!Elantech::new(&answers, &Machine::default()).expect("spoken to").framing.crc);
}
