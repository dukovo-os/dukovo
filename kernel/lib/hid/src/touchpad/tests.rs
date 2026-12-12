// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Touchpads written from the HID Usage Tables' Digitizers page and
//! Microsoft's Precision Touchpad collections, and their reports.

use std::alloc::Global;
use std::vec::Vec;

use super::*;
use crate::Layout;

/// Report descriptor items, written as HID 1.11 6.2.2 lays them out.
#[derive(Default)]
struct Items(Vec<u8>);

impl Items {
    /// An item of `prefix` (tag and type) with `value` in `bytes` bytes.
    fn item(mut self, prefix: u8, value: u32, bytes: usize) -> Items {
        let size = match bytes {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 3,
        };
        self.0.push(prefix | size);
        self.0.extend_from_slice(&value.to_le_bytes()[..bytes]);
        self
    }
    fn page(self, page: u16) -> Items {
        self.item(0x04, page.into(), 2)
    }
    fn usage(self, id: u16) -> Items {
        self.item(0x08, id.into(), 2)
    }
    fn collection(self, kind: u8) -> Items {
        self.item(0xa0, kind.into(), 1)
    }
    fn end(self) -> Items {
        self.item(0xc0, 0, 0)
    }
    fn logical(self, min: i32, max: i32) -> Items {
        self.item(0x14, min as u32, 4).item(0x24, max as u32, 4)
    }
    fn physical(self, min: i32, max: i32) -> Items {
        self.item(0x34, min as u32, 4).item(0x44, max as u32, 4)
    }
    fn unit(self, unit: u8, exponent: u8) -> Items {
        self.item(0x64, unit.into(), 1).item(0x54, exponent.into(), 1)
    }
    fn bits(self, size: u8, count: u16) -> Items {
        self.item(0x74, size.into(), 1).item(0x94, count.into(), 2)
    }
    fn report(self, id: u8) -> Items {
        self.item(0x84, id.into(), 1)
    }
    fn input(self) -> Items {
        self.item(0x80, 0x02, 1)
    }
    fn padding(self) -> Items {
        self.item(0x80, 0x03, 1)
    }
    fn feature(self) -> Items {
        self.item(0xb0, 0x02, 1)
    }
}

/// What a test touchpad has.
#[derive(Clone, Copy)]
struct Shape {
    fingers: usize,
    pressure: bool,
    buttons: u16,
    /// Contact Count Maximum and Button Type, in Feature report 5.
    button_type: bool,
    /// Input Mode in report 7 and the switches in report 8.
    input_mode: bool,
    /// X's unit and exponent.
    unit: (u8, u8),
    /// Width and Height, 0 to 100, and Azimuth, 0 to 359, after the
    /// pressure.
    size: bool,
}

const PAD: Shape = Shape {
    fingers: 2,
    pressure: false,
    buttons: 1,
    button_type: true,
    input_mode: true,
    unit: (0x11, 0x0e),
    size: false,
};

/// A Precision Touchpad of `shape`: report 1 its mouse, report 3 its
/// fingers (a byte of tip and confidence, the contact ID, X and Y in 16
/// bits, then the pressure in 8 if it has it), the scan time, the contact
/// count and the buttons; Feature report 5 its Contact Count Maximum and
/// Button Type, 6 the vendor blob, 7 Input Mode and 8 the switches.
fn descriptor(shape: Shape) -> Vec<u8> {
    let mut items = Items::default()
        .page(0x01)
        .usage(0x02)
        .collection(1)
        .report(1)
        .usage(0x01)
        .collection(0)
        .page(0x09)
        .usage(1)
        .logical(0, 1)
        .bits(1, 1)
        .input()
        .bits(7, 1)
        .padding()
        .page(0x01)
        .usage(0x30)
        .usage(0x31)
        .logical(-127, 127)
        .bits(8, 2)
        .item(0x80, 0x06, 1)
        .end()
        .end()
        .page(0x0d)
        .usage(0x05)
        .collection(1)
        .report(3);
    for _ in 0..shape.fingers {
        items = items
            .page(0x0d)
            .usage(0x22)
            .collection(2)
            .usage(0x42)
            .usage(0x47)
            .logical(0, 1)
            .bits(1, 2)
            .input()
            .bits(6, 1)
            .padding()
            .usage(0x51)
            .logical(0, 255)
            .bits(8, 1)
            .input()
            .page(0x01)
            .usage(0x30)
            .logical(0, 1224)
            .physical(0, 1020)
            .unit(shape.unit.0, shape.unit.1)
            .bits(16, 1)
            .input()
            .usage(0x31)
            .logical(0, 816)
            .physical(0, 680)
            .bits(16, 1)
            .input()
            .physical(0, 0)
            .unit(0, 0);
        if shape.pressure {
            items = items.page(0x0d).usage(0x30).logical(0, 255).bits(8, 1).input();
        }
        if shape.size {
            items = items
                .page(0x0d)
                .usage(0x48)
                .usage(0x49)
                .logical(0, 100)
                .bits(8, 2)
                .input()
                .usage(0x3f)
                .logical(0, 359)
                .bits(16, 1)
                .input();
        }
        items = items.end();
    }
    items = items
        .page(0x0d)
        .usage(0x56)
        .logical(0, 65535)
        .bits(16, 1)
        .input()
        .usage(0x54)
        .logical(0, 127)
        .bits(8, 1)
        .input()
        .page(0x09)
        .item(0x18, 1, 1)
        .item(0x28, shape.buttons.into(), 1)
        .logical(0, 1)
        .bits(1, shape.buttons)
        .input()
        .bits(8 - shape.buttons as u8, 1)
        .padding();
    if shape.button_type {
        items = items
            .report(5)
            .page(0x0d)
            .usage(0x55)
            .logical(0, 15)
            .bits(4, 1)
            .feature()
            .usage(0x59)
            .logical(0, 2)
            .bits(4, 1)
            .feature()
            .report(6)
            .item(0x04, 0xff00, 2)
            .usage(0xc5)
            .logical(0, 255)
            .bits(8, 256)
            .feature();
    }
    items = items.end();
    if shape.input_mode {
        items = items
            .page(0x0d)
            .usage(0x0e)
            .collection(1)
            .usage(0x23)
            .collection(2)
            .report(7)
            .usage(0x52)
            .usage(0x53)
            .logical(0, 10)
            .bits(8, 2)
            .feature()
            .end()
            .usage(0x23)
            .collection(2)
            .report(8)
            .usage(0x57)
            .usage(0x58)
            .logical(0, 1)
            .bits(1, 2)
            .feature()
            .bits(6, 1)
            .item(0xb0, 0x03, 1)
            .end()
            .end();
    }
    items.0
}

fn pad_of(shape: Shape) -> Pad {
    let layout = Layout::parse(&descriptor(shape), Global).expect("the descriptor parses");
    Pad::find(&layout).expect("it is a touchpad")
}

/// A finger in a report: tip, confidence, contact ID, X, Y.
type Finger = (bool, bool, u8, u16, u16);

/// Report 3 of a touchpad of `shape`: `fingers` in its first finger
/// collections, the rest empty, then `count` and `buttons`.
fn report(shape: Shape, fingers: &[Finger], count: u8, buttons: u8) -> Vec<u8> {
    let mut bytes = std::vec![3];
    for at in 0..shape.fingers {
        let (tip, confidence, id, x, y) = fingers.get(at).copied().unwrap_or_default();
        bytes.push(u8::from(tip) | u8::from(confidence) << 1);
        bytes.push(id);
        bytes.extend_from_slice(&x.to_le_bytes());
        bytes.extend_from_slice(&y.to_le_bytes());
        if shape.pressure {
            bytes.push(x as u8 / 2);
        }
        if shape.size {
            // 30 wide, 50 tall, and a quarter turn clockwise.
            bytes.extend_from_slice(&[30, 50]);
            bytes.extend_from_slice(&270u16.to_le_bytes());
        }
    }
    bytes.extend_from_slice(&[0x34, 0x12, count, buttons]);
    bytes
}

fn feed(touchpad: &mut Touchpad, report: &[u8], now_ns: u64) -> Vec<(u16, u16, i32)> {
    let mut events = Vec::new();
    assert!(touchpad.report(report, now_ns, &mut |e| events.push((e.kind, e.code, e.value))));
    events
}

fn abs(code: u16, value: i32) -> (u16, u16, i32) {
    (EV_ABS, code, value)
}

fn key(code: u16, down: bool) -> (u16, u16, i32) {
    (EV_KEY, code, i32::from(down))
}

const SYN: (u16, u16, i32) = (EV_SYN, SYN_REPORT, 0);

fn finger(id: u8, x: u16, y: u16) -> Finger {
    (true, true, id, x, y)
}

/// The events of a finger landing in a slot: its tracking ID, its tool,
/// X and Y.
fn lands(tracking: i32, x: i32, y: i32) -> [(u16, u16, i32); 4] {
    [
        abs(ABS_MT_TRACKING_ID, tracking),
        abs(ABS_MT_TOOL_TYPE, MT_TOOL_FINGER),
        abs(ABS_MT_POSITION_X, x),
        abs(ABS_MT_POSITION_Y, y),
    ]
}

#[test]
fn five_finger_collections_are_five_slots_and_five_tools() {
    let shape = Shape { fingers: 5, button_type: false, ..PAD };
    let pad = pad_of(shape);
    assert_eq!(pad.report(), 3);
    let surface = pad.surface();
    assert_eq!(surface.slots, 5);
    assert_eq!(
        surface.keys(),
        [
            BTN_TOUCH,
            BTN_TOOL_FINGER,
            BTN_TOOL_DOUBLETAP,
            BTN_TOOL_TRIPLETAP,
            BTN_TOOL_QUADTAP,
            BTN_TOOL_QUINTTAP,
            BTN_LEFT
        ]
    );
    let codes: Vec<u16> = surface.axes().iter().map(|axis| axis.code).collect();
    assert_eq!(
        codes,
        [
            ABS_X,
            ABS_Y,
            ABS_MT_SLOT,
            ABS_MT_POSITION_X,
            ABS_MT_POSITION_Y,
            ABS_MT_TOOL_TYPE,
            ABS_MT_TRACKING_ID
        ]
    );
    let axis = |code| *surface.axes().iter().find(|axis| axis.code == code).unwrap();
    assert_eq!(axis(ABS_X), Axis { code: ABS_X, min: 0, max: 1224, resolution: 12 });
    assert_eq!(
        axis(ABS_MT_POSITION_Y),
        Axis { code: ABS_MT_POSITION_Y, min: 0, max: 816, resolution: 12 }
    );
    assert_eq!((axis(ABS_MT_SLOT).max, axis(ABS_MT_TRACKING_ID).max), (4, 65535));
    // One button and no Button Type: a clickpad, as Linux takes it.
    assert_eq!(surface.props, 1 << INPUT_PROP_POINTER | 1 << INPUT_PROP_BUTTONPAD);

    // Five fingers in one report.
    let mut touchpad = Touchpad::new(pad);
    let fingers: Vec<Finger> = (0..5).map(|n| finger(n, 100 * u16::from(n) + 10, 50)).collect();
    let events = feed(&mut touchpad, &report(shape, &fingers, 5, 0), 0);
    assert_eq!(events.iter().filter(|e| e.1 == ABS_MT_TRACKING_ID).count(), 5);
    assert_eq!(
        events[events.len() - 5..],
        [key(BTN_TOUCH, true), key(BTN_TOOL_QUINTTAP, true), abs(ABS_X, 10), abs(ABS_Y, 50), SYN]
    );
}

#[test]
fn the_resolution_is_read_in_centimeters_and_inches() {
    // 1224 units over 10.20 cm, with the exponent as a nibble and as a
    // signed byte.
    let x = |unit| pad_of(Shape { unit, ..PAD }).surface().axes()[0];
    assert_eq!(x((0x11, 0x0e)).resolution, 12);
    assert_eq!(x((0x11, 0xfe)).resolution, 12);
    // 1020 thousandths of an inch is 25.9 mm: 47 units a millimeter.
    assert_eq!(x((0x13, 0x0d)).resolution, 47);
    // No unit, or one that is not a length: none.
    assert_eq!(x((0x00, 0x0e)).resolution, 0);
    assert_eq!(x((0x14, 0x0e)).resolution, 0);
}

#[test]
fn its_features_say_what_it_is_and_turn_it_on() {
    let mut pad = pad_of(PAD);
    assert_eq!(pad.blob_report(), Some(6));
    assert_eq!(pad.capability_reports(), [Some(5), None]);
    // Contact Count Maximum 4, Button Type 2: separate buttons.
    pad.capabilities(5, &[0x24]);
    let surface = pad.surface();
    assert_eq!(surface.slots, 4);
    assert_eq!(surface.props, 1 << INPUT_PROP_POINTER | 1 << INPUT_PROP_BUTTONPAD);
    pad.capabilities(5, &[0x04]);
    assert_eq!(pad.surface().props, 1 << INPUT_PROP_POINTER | 1 << INPUT_PROP_BUTTONPAD);
    assert_eq!(pad.on_reports(), [Some(7), Some(8), None]);
    // Input Mode to 3, the next value as it was; both switches on.
    let mut mode = [0, 9];
    assert!(pad.set_on(7, &mut mode));
    assert_eq!(mode, [3, 9]);
    let mut switches = [0xc0];
    assert!(pad.set_on(8, &mut switches));
    assert_eq!(switches, [0xc3]);
    assert!(!pad.set_on(5, &mut [0]));
    assert!(!pad.set_on(7, &mut []));
}

#[test]
fn a_clickpad_a_pressure_pad_and_separate_buttons() {
    // Button Type 0: a clickpad.
    let mut clickpad = pad_of(PAD);
    clickpad.capabilities(5, &[0x05]);
    assert_eq!(clickpad.surface().props & 1 << INPUT_PROP_BUTTONPAD, 1 << INPUT_PROP_BUTTONPAD);
    assert_eq!(clickpad.surface().slots, 5);

    // Three buttons of their own: Button Type 2, and no BUTTONPAD.
    let shape = Shape { buttons: 3, ..PAD };
    let mut buttons = pad_of(shape);
    buttons.capabilities(5, &[0x25]);
    let surface = buttons.surface();
    assert_eq!(surface.props, 1 << INPUT_PROP_POINTER);
    assert_eq!(surface.keys()[surface.keys().len() - 3..], [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE]);
    let mut touchpad = Touchpad::new(buttons);
    // The right button, with no finger on the surface.
    assert_eq!(feed(&mut touchpad, &report(shape, &[], 0, 0b010), 0), [key(BTN_RIGHT, true), SYN]);
    assert_eq!(feed(&mut touchpad, &report(shape, &[], 0, 0), 1), [key(BTN_RIGHT, false), SYN]);

    // A pressure pad: Tip Pressure is ABS_MT_PRESSURE, and the first
    // finger's ABS_PRESSURE.
    let shape = Shape { pressure: true, ..PAD };
    let pad = pad_of(shape);
    let codes: Vec<u16> = pad.surface().axes().iter().map(|axis| axis.code).collect();
    assert!(codes.contains(&ABS_PRESSURE) && codes.contains(&ABS_MT_PRESSURE));
    let mut touchpad = Touchpad::new(pad);
    let events = feed(&mut touchpad, &report(shape, &[finger(1, 200, 30)], 1, 0), 0);
    assert!(
        events.contains(&abs(ABS_MT_PRESSURE, 100)) && events.contains(&abs(ABS_PRESSURE, 100))
    );
}

#[test]
fn a_touchpad_without_input_mode_has_nothing_to_turn_on() {
    let pad = pad_of(Shape { input_mode: false, button_type: false, ..PAD });
    assert_eq!(pad.on_reports(), [None; 3]);
    assert_eq!(pad.blob_report(), None);
    assert_eq!(pad.capability_reports(), [None, None]);
    assert!(!pad.set_on(7, &mut [0, 0]));
    // Without Contact Count Maximum, a slot for each finger collection.
    assert_eq!(pad.surface().slots, 2);
}

#[test]
fn a_mouse_is_no_touchpad() {
    let layout = Layout::parse(crate::BOOT_MOUSE, Global).unwrap();
    assert_eq!(Pad::find(&layout), None);
}

#[test]
fn fingers_land_move_and_lift_with_arbitrary_contact_ids() {
    let mut touchpad = Touchpad::new(pad_of(PAD));
    let at = |fingers: &[Finger], count| report(PAD, fingers, count, 0);
    // Contact 200 lands in slot 0, then 7 in slot 1.
    let mut first = std::vec![];
    first.extend(lands(0, 100, 50));
    first.extend([
        key(BTN_TOUCH, true),
        key(BTN_TOOL_FINGER, true),
        abs(ABS_X, 100),
        abs(ABS_Y, 50),
        SYN,
    ]);
    assert_eq!(feed(&mut touchpad, &at(&[finger(200, 100, 50)], 1), 0), first);
    let mut second = std::vec![abs(ABS_MT_POSITION_X, 110), abs(ABS_MT_SLOT, 1)];
    second.extend(lands(1, 600, 400));
    second.extend([
        key(BTN_TOOL_FINGER, false),
        key(BTN_TOOL_DOUBLETAP, true),
        abs(ABS_X, 110),
        SYN,
    ]);
    let both = [finger(200, 110, 50), finger(7, 600, 400)];
    assert_eq!(feed(&mut touchpad, &at(&both, 2), 1), second);
    // The first finger lifts in the middle of the frame: the pointer
    // follows the second.
    let leaves = [(false, true, 200, 110, 50), finger(7, 600, 400)];
    assert_eq!(
        feed(&mut touchpad, &at(&leaves, 2), 2),
        [
            abs(ABS_MT_SLOT, 0),
            abs(ABS_MT_TRACKING_ID, -1),
            key(BTN_TOOL_DOUBLETAP, false),
            key(BTN_TOOL_FINGER, true),
            abs(ABS_X, 600),
            abs(ABS_Y, 400),
            SYN
        ]
    );
    // A contact the frame does not report is lifted too.
    assert_eq!(
        feed(&mut touchpad, &at(&[], 0), 3),
        [
            abs(ABS_MT_SLOT, 1),
            abs(ABS_MT_TRACKING_ID, -1),
            key(BTN_TOUCH, false),
            key(BTN_TOOL_FINGER, false),
            SYN
        ]
    );
    // The next finger gets the next tracking ID.
    let events = feed(&mut touchpad, &at(&[finger(9, 1, 1)], 1), 4);
    assert_eq!(events[..2], [abs(ABS_MT_SLOT, 0), abs(ABS_MT_TRACKING_ID, 2)]);
}

#[test]
fn a_palm_is_in_a_slot_but_not_a_finger() {
    let mut touchpad = Touchpad::new(pad_of(PAD));
    let palm = (true, false, 4, 300, 300);
    assert_eq!(
        feed(&mut touchpad, &report(PAD, &[palm], 1, 0), 0),
        [
            abs(ABS_MT_TRACKING_ID, 0),
            abs(ABS_MT_TOOL_TYPE, MT_TOOL_PALM),
            abs(ABS_MT_POSITION_X, 300),
            abs(ABS_MT_POSITION_Y, 300),
            SYN
        ]
    );
    // It becomes a finger, which touches.
    let events = feed(&mut touchpad, &report(PAD, &[finger(4, 300, 300)], 1, 0), 1);
    assert_eq!(
        events,
        [
            abs(ABS_MT_TOOL_TYPE, MT_TOOL_FINGER),
            key(BTN_TOUCH, true),
            key(BTN_TOOL_FINGER, true),
            abs(ABS_X, 300),
            abs(ABS_Y, 300),
            SYN
        ]
    );
}

#[test]
fn a_three_finger_click_across_a_hybrid_frame_holds_its_button() {
    let mut touchpad = Touchpad::new(pad_of(PAD));
    let three = [finger(1, 100, 100), finger(2, 200, 100), finger(3, 300, 100)];
    // Two fingers and the button in the first report; the frame waits
    // for the third, whose report says count 0 and no button.
    let mut events = feed(&mut touchpad, &report(PAD, &three[..2], 3, 1), 0);
    assert!(!events.contains(&SYN));
    events.extend(feed(&mut touchpad, &report(PAD, &three[2..], 0, 0), 1));
    assert_eq!(events.iter().filter(|e| e.1 == ABS_MT_TRACKING_ID).count(), 3);
    assert_eq!(
        events[events.len() - 6..],
        [
            key(BTN_TOUCH, true),
            key(BTN_TOOL_TRIPLETAP, true),
            abs(ABS_X, 100),
            abs(ABS_Y, 100),
            key(BTN_LEFT, true),
            SYN
        ]
    );
    // The next frame, the button still down: the second report's 0
    // lets nothing go.
    let moved = [finger(1, 101, 100), finger(2, 200, 100), finger(3, 300, 100)];
    feed(&mut touchpad, &report(PAD, &moved[..2], 3, 1), 2);
    let events = feed(&mut touchpad, &report(PAD, &moved[2..], 0, 0), 3);
    assert_eq!(events, [abs(ABS_X, 101), SYN]);
    // The button goes up.
    feed(&mut touchpad, &report(PAD, &moved[..2], 3, 0), 4);
    assert_eq!(
        feed(&mut touchpad, &report(PAD, &moved[2..], 0, 0), 5),
        [key(BTN_LEFT, false), SYN]
    );
    // A report with a count while a frame is open ends that frame: the
    // third finger, missing from it, is lifted.
    let events = feed(&mut touchpad, &report(PAD, &moved[..2], 3, 0), 6);
    assert_eq!(events, []);
    let events = feed(&mut touchpad, &report(PAD, &moved[..2], 2, 0), 7);
    assert_eq!(
        events,
        [
            abs(ABS_MT_SLOT, 2),
            abs(ABS_MT_TRACKING_ID, -1),
            key(BTN_TOOL_TRIPLETAP, false),
            key(BTN_TOOL_DOUBLETAP, true),
            SYN,
            SYN
        ]
    );
}

#[test]
fn a_lost_lift_is_released_after_100_ms() {
    let mut touchpad = Touchpad::new(pad_of(PAD));
    assert_eq!(touchpad.deadline(), None);
    feed(&mut touchpad, &report(PAD, &[finger(1, 10, 10)], 1, 1), 1_000);
    let at = 1_000 + RELEASE_AFTER_NS;
    assert_eq!(touchpad.deadline(), Some(at));
    let mut events = Vec::new();
    touchpad.expire(at - 1, &mut |e| events.push((e.kind, e.code, e.value)));
    assert_eq!(events, []);
    touchpad.expire(at, &mut |e| events.push((e.kind, e.code, e.value)));
    // The button stays down: only the contacts are let go.
    assert_eq!(
        events,
        [abs(ABS_MT_TRACKING_ID, -1), key(BTN_TOUCH, false), key(BTN_TOOL_FINGER, false), SYN]
    );
    assert_eq!(touchpad.deadline(), None);
}

#[test]
fn a_short_report_and_another_report_s_are_not_read() {
    let mut touchpad = Touchpad::new(pad_of(PAD));
    let whole = report(PAD, &[finger(1, 10, 10)], 1, 0);
    assert_eq!(feed(&mut touchpad, &whole[..whole.len() - 1], 0), []);
    let mut events = Vec::new();
    assert!(!touchpad.report(&[1, 1, 5, 5], 0, &mut |e| events.push(e)));
    assert!(events.is_empty());
}

#[test]
fn a_contact_s_size_and_turn_read_as_linux_reads_them() {
    let shape = Shape { size: true, ..PAD };
    let pad = pad_of(shape);
    let axis = |code| pad.surface().axes().iter().find(|a| a.code == code).copied();
    // Both sides have both ranges; a quarter of Azimuth's turn either way.
    assert_eq!(axis(ABS_MT_TOUCH_MAJOR).map(|a| (a.min, a.max)), Some((0, 100)));
    assert_eq!(axis(ABS_MT_TOUCH_MINOR).map(|a| (a.min, a.max)), Some((0, 100)));
    assert_eq!(axis(ABS_MT_ORIENTATION).map(|a| (a.min, a.max)), Some((-89, 89)));
    let mut touchpad = Touchpad::new(pad);
    let events = feed(&mut touchpad, &report(shape, &[finger(1, 100, 50)], 1, 0), 0);
    // The taller side is the major one; 270 counterclockwise is 89
    // clockwise, as Linux takes the logical maximum, 359, for a whole turn.
    for wanted in [abs(ABS_MT_TOUCH_MAJOR, 50), abs(ABS_MT_TOUCH_MINOR, 30)] {
        assert!(events.contains(&wanted), "{events:?}");
    }
    assert!(events.contains(&abs(ABS_MT_ORIENTATION, 89)), "{events:?}");
}

#[test]
fn a_collection_filled_with_zeros_does_not_lift_finger_0() {
    let mut touchpad = Touchpad::new(pad_of(PAD));
    let at = |fingers: &[Finger]| report(PAD, fingers, 2, 0);
    // A device without Contact Count that zero-fills its second collection:
    // ID 0 and no tip, after finger 0 touching.
    let landed = feed(&mut touchpad, &at(&[finger(0, 100, 50)]), 0);
    assert!(landed.contains(&abs(ABS_MT_TRACKING_ID, 0)), "{landed:?}");
    let moved = feed(&mut touchpad, &at(&[finger(0, 110, 50)]), 10_000_000);
    assert_eq!(moved, std::vec![abs(ABS_MT_POSITION_X, 110), abs(ABS_X, 110), SYN]);
}
