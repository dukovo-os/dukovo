// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packets written from the Interfacing Guide's layouts, read back.

use alloc::vec::Vec;

use radix_abi::input::{
    ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_MT_TOOL_TYPE, ABS_MT_TRACKING_ID, BTN_0,
    BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, BTN_TOOL_DOUBLETAP, BTN_TOOL_FINGER, BTN_TOOL_QUADTAP,
    BTN_TOOL_QUINTTAP, BTN_TOOL_TRIPLETAP, BTN_TOUCH, INPUT_PROP_BUTTONPAD, INPUT_PROP_SEMI_MT,
    INPUT_PROP_TOPBUTTONPAD, MT_TOOL_PALM, REL_X, REL_Y,
};

use super::*;
use crate::event::Said;

/// Answers of a version 7.5 pad with the new absolute packet, extended
/// capabilities with seven further queries, and `continued`.
fn answers(continued: u32) -> Answers {
    Answers {
        identity: 0x05_4707,
        capabilities: EXTENDED | (7 << QUERIES_SHIFT) | (SYNAPTICS_MAGIC << 8) | MULTI_FINGER,
        model: NEW_ABSOLUTE,
        continued,
        resolution: 0x55_8040,
        ..Answers::default()
    }
}

fn pad(answers: &Answers) -> Synaptics {
    Synaptics::new(answers, &Machine::default()).expect("a pad spoken to")
}

/// An ordinary packet: X and Y in 13 bits, Z, W, and byte 0's buttons;
/// `differs` sets bit 0 of byte 3 against byte 0's (a ClickPad's button).
fn packet(x: i32, y: i32, z: u8, w: u8, buttons: u8, differs: bool) -> [u8; 6] {
    let (x, y) = (x as u32, y as u32);
    let first = 0x80 | ((w & 0x0c) << 2) | ((w & 0x02) << 1) | (buttons & 0x03);
    let fourth = 0xc0
        | (((y >> 12) & 1) << 5) as u8
        | (((x >> 12) & 1) << 4) as u8
        | ((w & 0x01) << 2)
        | ((first & 0x01) ^ u8::from(differs));
    let high = ((((y >> 8) & 0x0f) << 4) | ((x >> 8) & 0x0f)) as u8;
    [first, high, z, fourth, x as u8, y as u8]
}

/// An image sensor's advanced gesture packet of `kind`: a second finger
/// at half resolution, or a count in byte 1.
fn advanced(kind: u8, x: i32, y: i32, z: u8) -> [u8; 6] {
    let (x, y, z) = ((x >> 1) as u32, (y >> 1) as u32, z >> 1);
    let first = 0x80 | (W_ADVANCED & 0x02) << 1;
    let fourth = 0xc0 | (z & 0x30);
    let high = ((((y >> 8) & 0x0f) << 4) | ((x >> 8) & 0x0f)) as u8;
    [first, x as u8, y as u8, fourth, high, (kind << 4) | (z & 0x0f)]
}

/// Feeds `packets` a millisecond apart; returns what the pad and the
/// TrackPoint said.
fn feed(pad: &mut Synaptics, packets: &[[u8; 6]]) -> (Vec<Said>, Vec<Said>) {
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

fn key(code: u16, down: bool) -> Said {
    Said::key(code, down)
}

#[test]
fn one_finger_lands_in_slot_0_with_y_turned_over() {
    let mut pad = pad(&answers(IMAGE_SENSOR));
    let (said, _) = feed(&mut pad, &[packet(3000, 2000, 40, 6, 0, false)]);
    // Y counts up on the pad: 1408 + 4448 - 2000.
    for expected in [
        Said::at(ABS_MT_TRACKING_ID, 0),
        Said::at(ABS_MT_POSITION_X, 3000),
        Said::at(ABS_MT_POSITION_Y, 3856),
        key(BTN_TOUCH, true),
        key(BTN_TOOL_FINGER, true),
    ] {
        assert!(said.contains(&expected), "{expected:?} missing from {said:?}");
    }
}

#[test]
fn a_finger_touches_at_z_30_and_lifts_below_25() {
    let mut pad = pad(&answers(IMAGE_SENSOR));
    let touches = |pad: &mut Synaptics, z| feed(pad, &[packet(3000, 2000, z, 6, 0, false)]).0;
    assert!(!touches(&mut pad, 29).contains(&key(BTN_TOUCH, true)));
    assert!(touches(&mut pad, 30).contains(&key(BTN_TOUCH, true)));
    assert!(!touches(&mut pad, 25).contains(&key(BTN_TOUCH, false)));
    assert!(touches(&mut pad, 24).contains(&key(BTN_TOUCH, false)));
    assert!(touches(&mut pad, 31).contains(&key(BTN_TOUCH, true)));
}

#[test]
fn an_image_sensors_second_finger_comes_in_an_advanced_gesture_packet() {
    let mut pad = pad(&answers(IMAGE_SENSOR));
    let (said, _) = feed(
        &mut pad,
        &[
            advanced(ADVANCED_FINGER, 4000, 3000, 60),
            packet(2000, 2000, 50, W_TWO_FINGERS, 0, false),
        ],
    );
    for expected in [
        Said::at(ABS_MT_SLOT, 1),
        Said::at(ABS_MT_TRACKING_ID, 1),
        Said::at(ABS_MT_POSITION_X, 4000),
        key(BTN_TOOL_DOUBLETAP, true),
    ] {
        assert!(said.contains(&expected), "{expected:?} missing from {said:?}");
    }
}

#[test]
fn an_image_sensor_counts_three_to_five_fingers_by_w_and_its_count_packet() {
    let mut pad = pad(&answers(IMAGE_SENSOR));
    let three = packet(2000, 2000, 50, W_THREE_FINGERS, 0, false);
    assert!(feed(&mut pad, &[three]).0.contains(&key(BTN_TOOL_TRIPLETAP, true)));
    let mut count = advanced(ADVANCED_COUNT, 0, 0, 0);
    count[1] = 4;
    assert!(feed(&mut pad, &[count, three]).0.contains(&key(BTN_TOOL_QUADTAP, true)));
    count[1] = 5;
    assert!(feed(&mut pad, &[count, three]).0.contains(&key(BTN_TOOL_QUINTTAP, true)));
}

#[test]
fn a_profile_sensor_reports_the_corners_of_a_box() {
    let answers = answers(ADVANCED_GESTURE_MODE);
    let mut pad = pad(&answers);
    assert!(pad.about("ps2-aux").props.has(INPUT_PROP_SEMI_MT));
    let (said, _) = feed(
        &mut pad,
        &[
            advanced(ADVANCED_FINGER, 2000, 4000, 60),
            packet(4000, 2000, 50, W_TWO_FINGERS, 0, false),
        ],
    );
    // The box's corners, Y turned over: 5856 - 4000 and 5856 - 2000.
    for expected in [
        Said::at(ABS_MT_POSITION_X, 2000),
        Said::at(ABS_MT_POSITION_Y, 1856),
        Said::at(ABS_MT_POSITION_X, 4000),
        Said::at(ABS_MT_POSITION_Y, 3856),
        key(BTN_TOOL_DOUBLETAP, true),
    ] {
        assert!(said.contains(&expected), "{expected:?} missing from {said:?}");
    }
}

#[test]
fn a_pad_with_one_slot_counts_the_other_fingers_by_w() {
    let mut pad = pad(&answers(0));
    assert_eq!(pad.about("ps2-aux").slots, 1);
    let (said, _) = feed(&mut pad, &[packet(2000, 2000, 50, W_TWO_FINGERS, 0, false)]);
    assert!(said.contains(&key(BTN_TOOL_DOUBLETAP, true)));
    assert!(!said.contains(&Said::at(ABS_MT_SLOT, 1)));
    let (said, _) = feed(&mut pad, &[packet(2000, 2000, 50, W_THREE_FINGERS, 0, false)]);
    assert!(said.contains(&key(BTN_TOOL_TRIPLETAP, true)));
}

#[test]
fn a_clickpads_button_is_where_bit_0_of_bytes_0_and_3_differs() {
    let mut pad = pad(&answers(IMAGE_SENSOR | CLICKPAD));
    let about = pad.about("ps2-aux");
    assert!(about.props.has(INPUT_PROP_BUTTONPAD));
    assert!(!about.keys.has(BTN_RIGHT));
    let (said, _) = feed(&mut pad, &[packet(3000, 2000, 50, 6, 0, true)]);
    assert!(said.contains(&key(BTN_LEFT, true)));
    let (said, _) = feed(&mut pad, &[packet(3000, 2000, 50, 6, 0, false)]);
    assert!(said.contains(&key(BTN_LEFT, false)));
}

#[test]
fn a_middle_button_is_where_bit_0_differs_on_a_pad_that_has_one() {
    let mut answers = answers(0);
    answers.capabilities |= MIDDLE_BUTTON;
    let mut pad = pad(&answers);
    let (said, _) = feed(&mut pad, &[packet(3000, 2000, 50, 6, 0b10, true)]);
    assert!(said.contains(&key(BTN_RIGHT, true)));
    assert!(said.contains(&key(BTN_MIDDLE, true)));
}

#[test]
fn a_wide_finger_on_a_pad_that_detects_palms_is_a_palm() {
    let mut answers = answers(IMAGE_SENSOR);
    answers.capabilities |= PALM_DETECT;
    let mut pad = pad(&answers);
    let (said, _) = feed(&mut pad, &[packet(3000, 2000, 80, W_PALM, 0, false)]);
    assert!(said.contains(&Said::at(ABS_MT_TOOL_TYPE, MT_TOOL_PALM)));
    assert!(!said.contains(&key(BTN_TOUCH, true)));
}

#[test]
fn lenovos_2014_clickpads_have_the_top_strip() {
    let answers = answers(IMAGE_SENSOR | CLICKPAD);
    let thinkpad = Machine { aux_hid: "LEN0036", ..Machine::default() };
    let pad = Synaptics::new(&answers, &thinkpad).expect("spoken to");
    assert!(pad.about("ps2-aux").props.has(INPUT_PROP_TOPBUTTONPAD));
    // A 2015 ThinkPad has its TrackPoint's buttons wired to the pad
    // instead.
    let wired = Answers { buttons: STICK_BUTTONS, ..answers };
    let pad = Synaptics::new(&wired, &thinkpad).expect("spoken to");
    assert!(!pad.about("ps2-aux").props.has(INPUT_PROP_TOPBUTTONPAD));
    let other = Synaptics::new(&answers, &Machine::default()).expect("spoken to");
    assert!(!other.about("ps2-aux").props.has(INPUT_PROP_TOPBUTTONPAD));
}

#[test]
fn pass_through_packets_are_the_trackpoints() {
    let mut answers = answers(IMAGE_SENSOR);
    answers.capabilities |= PASS_THROUGH_PORT;
    let mut pad = pad(&answers);
    pad.stick = Some(Stick::new());
    // W 3, with the TrackPoint's packet (left button, 5 right, 3 up) in
    // bytes 1, 4 and 5.
    let through = [0x84, 0x09, 0x00, 0xc4, 0x05, 0x03];
    let (said, stick) = feed(&mut pad, &[through]);
    assert!(said.is_empty());
    assert_eq!(stick, [Said::moved(REL_X, 5), Said::moved(REL_Y, -3), key(BTN_LEFT, true)]);
}

#[test]
fn a_2015_thinkpads_stick_buttons_go_to_the_trackpoint() {
    let mut answers = answers(IMAGE_SENSOR | CLICKPAD);
    answers.capabilities |= PASS_THROUGH_PORT;
    answers.extended = 3 << EXTRA_BUTTONS_SHIFT;
    answers.buttons = STICK_BUTTONS;
    let mut pad = pad(&answers);
    pad.stick = Some(Stick::new());
    assert!(!pad.about("ps2-aux").keys.has(BTN_0));
    // A marked packet (bit 1 of bytes 0 and 3 differs): byte 4's bit 1 is
    // the TrackPoint's middle button.
    let mut marked = packet(3000, 2000, 0, 6, 0, false);
    marked[3] ^= 0x02;
    marked[4] = (marked[4] & !0x03) | 0x02;
    let (_, stick) = feed(&mut pad, &[marked]);
    assert_eq!(stick, [key(BTN_MIDDLE, true)]);
    let (_, stick) = feed(&mut pad, &[packet(3000, 2000, 0, 6, 0, false)]);
    assert_eq!(stick, [key(BTN_MIDDLE, false)]);
}

#[test]
fn firmware_8_1_keeps_its_extra_buttons_until_a_marked_packet_says_otherwise() {
    for (identity, kept) in [(0x01_4708, true), (0x05_4707, false)] {
        let answers = Answers { identity, extended: 2 << EXTRA_BUTTONS_SHIFT, ..answers(0) };
        let mut pad = pad(&answers);
        let mut marked = packet(3000, 2000, 0, 6, 0, false);
        marked[3] ^= 0x02;
        marked[4] |= 0x01;
        assert!(feed(&mut pad, &[marked]).0.contains(&key(BTN_0, true)));
        let (said, _) = feed(&mut pad, &[packet(3000, 2000, 0, 6, 0, false)]);
        assert_eq!(said.contains(&key(BTN_0, false)), !kept, "identity {identity:#x}");
    }
}

#[test]
fn pads_before_version_4_and_without_the_new_packet_stay_mice() {
    let old = Answers { identity: 0x01_4703, ..answers(0) };
    assert_eq!(Synaptics::new(&old, &Machine::default()).err(), Some(Left::Old(Maker::Synaptics)));
    let no_new_packet = Answers { model: 0, ..answers(0) };
    let left = Synaptics::new(&no_new_packet, &Machine::default()).err();
    assert_eq!(left, Some(Left::Old(Maker::Synaptics)));
}

#[test]
fn a_forcepad_is_left_a_mouse_before_anything_is_asked() {
    struct Unused;
    impl Port for Unused {
        fn send(&mut self, _: u8) -> bool {
            panic!("a ForcePad is asked nothing");
        }
        fn receive(&mut self, _: u64) -> Option<(u64, u8)> {
            None
        }
        fn now_ns(&self) -> u64 {
            0
        }
    }
    let forcepad = Machine { aux_hid: "SYN300D", ..Machine::default() };
    let left = Synaptics::start(&mut Unused, 0x05_4708, &forcepad).err();
    assert_eq!(left, Some(Left::ForcePad));
}

#[test]
fn coordinates_and_resolution_come_from_their_queries() {
    let answers = Answers {
        largest: 0xb0_4ae2,
        smallest: 0x2a_4a1e,
        ..answers(IMAGE_SENSOR | HAS_LARGEST | HAS_SMALLEST)
    };
    let about = pad(&answers).about("ps2-aux");
    let x = about.axes.iter().flatten().find(|axis| axis.code == ABS_MT_POSITION_X);
    let x = x.expect("an X");
    // 0xb0 << 5 | 0xa << 1, and 0x2a << 5 | 0xa << 1; 0x55 units a mm.
    assert_eq!((x.min, x.max, x.resolution), (1364, 5652, 0x55));
}

#[test]
fn capabilities_without_the_magic_byte_count_from_firmware_7_5() {
    // A firmware 8.1 pad's capabilities, whose middle byte is a submodel.
    let said = 0xd0_0123;
    let at = |identity| Answers { identity, ..Answers::default() }.capabilities_of(said);
    assert_eq!(at(0x01_4708), said);
    assert_eq!(at(0x05_4707), said);
    assert_eq!(at(0x04_4707), 0);
}

#[test]
fn an_edge_the_pad_does_not_say_is_the_nominal_one() {
    // The largest coordinates, without the smallest: queries 5 and 6.
    let answers = Answers { largest: 0xb0_4ae2, ..answers(IMAGE_SENSOR | HAS_LARGEST) };
    let about = pad(&answers).about("ps2-aux");
    let axis = |code| about.axes.iter().flatten().find(|axis| axis.code == code).copied();
    let (x, y) = (axis(ABS_MT_POSITION_X).expect("an X"), axis(ABS_MT_POSITION_Y).expect("a Y"));
    assert_eq!((x.min, x.max), (1472, 5652));
    assert_eq!(y.min, 1408);
}

#[test]
fn a_fresh_pad_names_the_slot_of_its_first_finger() {
    // A pad probed again keeps its device, whose last frames may have
    // chosen another slot.
    let mut pad = pad(&answers(IMAGE_SENSOR));
    let (said, _) = feed(&mut pad, &[packet(3000, 2000, 40, 6, 0, false)]);
    assert_eq!(said.first(), Some(&Said::at(ABS_MT_SLOT, 0)));
}
