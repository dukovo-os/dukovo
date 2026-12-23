// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The engine as a whole: frame streams written by hand from the rules
//! (design 4.18.4 and 4.18.5), and those a Dell Inspiron 15 5570's
//! touchpad recorded (`recordings/`), to what they come to.

use radix_abi::input::{BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, KEY_A};

use super::*;
use crate::events::{Frames, Held};

/// The Dell's touchpad: 101 by 76 mm at 12 units a millimeter, five
/// slots, a clickpad.
fn dell() -> Surface {
    Surface {
        x: Axis { min: 0, max: 1223, per_mm: 12 },
        y: Axis { min: 0, max: 923, per_mm: 12 },
        slots: 5,
        clickpad: true,
        semi_mt: false,
        top_buttons: false,
    }
}

/// A finger in `slot`, numbered `id`, at (`x`, `y`) millimeters.
fn finger(slot: usize, id: i32, x: f64, y: f64) -> Contact {
    // Places on a 12-units-a-millimeter pad are whole units.
    let unit = |mm: f64| (mm * 12.0).round() as i32;
    Contact { slot, id, x: unit(x), y: unit(y), palm: false }
}

/// A touchpad with its engine, fed frame by frame as windowd feeds it:
/// what is due is ticked before each frame.
struct Pad {
    engine: Engine,
    acts: Vec<Act>,
    now_ns: u64,
}

impl Pad {
    fn new(surface: Surface, settings: Settings) -> Pad {
        Pad { engine: Engine::new(surface, settings), acts: Vec::new(), now_ns: 0 }
    }

    fn dell() -> Pad {
        Pad::new(dell(), Settings::default())
    }

    /// Ticks what is due up to `time_ns`.
    fn wait_until(&mut self, time_ns: u64) {
        while let Some(due) = self.engine.due().filter(|due| *due <= time_ns) {
            self.engine.tick(due.max(self.now_ns), &mut self.acts);
            self.now_ns = due.max(self.now_ns);
        }
        self.now_ns = time_ns;
    }

    /// A frame at `ms` with `contacts`, as many fingers as there are
    /// contacts, and the clickpad down if `pressed`.
    fn frame(&mut self, ms: u64, contacts: &[Contact], pressed: bool) {
        let fingers = contacts.len();
        self.frame_of(ms, contacts, fingers, u8::from(pressed));
    }

    fn frame_of(&mut self, ms: u64, contacts: &[Contact], fingers: usize, buttons: u8) {
        self.wait_until(ms * MS);
        let frame = Frame { time_ns: ms * MS, contacts: contacts.to_vec(), fingers, buttons };
        self.engine.frame(&frame, &mut self.acts);
    }

    /// One finger in slot 0 from `from` to `to` millimeters, a frame
    /// every 8 ms from `ms` for `frames` frames, then lifted.
    fn stroke(&mut self, ms: u64, from: (f64, f64), to: (f64, f64), frames: u32) -> u64 {
        for frame in 0..=frames {
            let along = f64::from(frame) / f64::from(frames);
            let (x, y) = (from.0 + (to.0 - from.0) * along, from.1 + (to.1 - from.1) * along);
            self.frame(ms + 8 * u64::from(frame), &[finger(0, 1, x, y)], false);
        }
        let end = ms + 8 * u64::from(frames) + 8;
        self.frame(end, &[], false);
        end
    }

    /// The acts so far, and none kept.
    fn take(&mut self) -> Vec<Act> {
        std::mem::take(&mut self.acts)
    }

    /// The buttons of the acts so far, and none kept.
    fn buttons(&mut self) -> Vec<(u16, bool)> {
        let acts = self.take();
        acts.iter()
            .filter_map(|act| match *act {
                Act::Button { code, pressed } => Some((code, pressed)),
                _ => None,
            })
            .collect()
    }
}

/// A tap of `fingers` fingers at `ms` that lifts after `lasts` ms.
fn tap(pad: &mut Pad, ms: u64, fingers: usize, lasts: u64) {
    let down: Vec<Contact> = [30.0, 42.0, 54.0, 66.0, 78.0][..fingers]
        .iter()
        .zip(0..)
        .map(|(x, at)| finger(at, 10 + i32::try_from(at).unwrap(), *x, 40.0))
        .collect();
    pad.frame(ms, &down, false);
    pad.frame(ms + lasts, &down, false);
    pad.frame(ms + lasts, &[], false);
}

const LEFT: (u16, bool) = (BTN_LEFT, true);
const LEFT_UP: (u16, bool) = (BTN_LEFT, false);

#[test]
fn a_tap_is_a_click_at_179_ms_and_none_at_181() {
    let mut pad = Pad::dell();
    tap(&mut pad, 0, 1, 179);
    // The press goes down as the finger lifts, the release 180 ms
    // later with no new touch.
    assert_eq!(pad.buttons(), [LEFT]);
    pad.wait_until(179 * MS + tap::TAP_NS);
    assert_eq!(pad.buttons(), [LEFT_UP]);
    tap(&mut pad, 1000, 1, 181);
    pad.wait_until(2000 * MS);
    assert_eq!(pad.buttons(), []);
}

#[test]
fn two_fingers_tapped_are_the_right_button_three_the_middle_and_more_none() {
    let mut pad = Pad::dell();
    for (fingers, code, ms) in
        [(2, Some(BTN_RIGHT), 0), (3, Some(BTN_MIDDLE), 1000), (4, None, 2000), (5, None, 3000)]
    {
        tap(&mut pad, ms, fingers, 100);
        pad.wait_until((ms + 500) * MS);
        let clicked: Vec<_> =
            code.into_iter().flat_map(|code| [(code, true), (code, false)]).collect();
        assert_eq!(pad.buttons(), clicked, "{fingers} fingers");
    }
    let settings = Settings { three_finger_tap: ThreeFingerTap::Off, ..Settings::default() };
    let mut pad = Pad::new(dell(), settings);
    tap(&mut pad, 0, 3, 100);
    pad.wait_until(MS * 1000);
    assert_eq!(pad.buttons(), []);
}

#[test]
fn four_fingers_tapped_are_told_as_that_once_and_no_other_touch_is() {
    let four = |pad: &mut Pad| pad.take().iter().filter(|act| **act == Act::FourTap).count();
    let mut pad = Pad::dell();
    for (fingers, held_ms, told, ms) in
        [(4, 100, 1, 0), (3, 100, 0, 2000), (5, 100, 0, 4000), (4, 900, 0, 6000)]
    {
        tap(&mut pad, ms, fingers, held_ms);
        pad.wait_until((ms + 1500) * MS);
        assert_eq!(four(&mut pad), told, "{fingers} fingers for {held_ms} ms");
    }
    swipe(&mut pad, 8000, 4, (-55.0, 0.0), 20);
    pad.wait_until(10_000 * MS);
    assert_eq!(four(&mut pad), 0, "they swiped");
    let mut pad = Pad::new(dell(), Settings { tap: false, ..Settings::default() });
    tap(&mut pad, 0, 4, 100);
    pad.wait_until(1000 * MS);
    assert_eq!(four(&mut pad), 0, "tapping is off");
}

#[test]
fn tapping_off_taps_nothing() {
    let mut pad = Pad::new(dell(), Settings { tap: false, ..Settings::default() });
    tap(&mut pad, 0, 1, 100);
    pad.wait_until(1000 * MS);
    assert_eq!(pad.buttons(), []);
}

#[test]
fn a_tap_and_a_touch_drag_and_a_program_never_sees_a_double_click_first() {
    let mut pad = Pad::dell();
    tap(&mut pad, 0, 1, 80);
    // The finger lands again within 180 ms and drags: the tap's press
    // holds, and goes up when the finger lifts.
    pad.stroke(200, (30.0, 40.0), (60.0, 40.0), 10);
    let acts = pad.take();
    let pressed = acts.iter().position(|act| *act == Act::Button { code: BTN_LEFT, pressed: true });
    let released =
        acts.iter().position(|act| *act == Act::Button { code: BTN_LEFT, pressed: false });
    let moved = acts.iter().position(|act| matches!(act, Act::Move { .. }));
    assert!(pressed < moved && moved < released, "{acts:?}");
    let buttons = acts.iter().filter(|act| matches!(act, Act::Button { .. })).count();
    assert_eq!(buttons, 2, "{acts:?}");
}

#[test]
fn a_second_tap_that_does_not_move_is_a_double_click() {
    let mut pad = Pad::dell();
    tap(&mut pad, 0, 1, 80);
    tap(&mut pad, 200, 1, 80);
    pad.wait_until(1000 * MS);
    assert_eq!(pad.buttons(), [LEFT, LEFT_UP, LEFT, LEFT_UP]);
}

#[test]
fn with_the_drag_lock_a_drag_holds_until_the_next_tap() {
    let settings = Settings { tap_drag_lock: true, ..Settings::default() };
    let mut pad = Pad::new(dell(), settings);
    tap(&mut pad, 0, 1, 80);
    let end = pad.stroke(200, (30.0, 40.0), (60.0, 40.0), 10);
    pad.wait_until((end + 1000) * MS);
    assert_eq!(pad.buttons(), [LEFT]);
    tap(&mut pad, end + 1000, 1, 80);
    assert_eq!(pad.buttons(), [LEFT_UP]);
}

#[test]
fn one_finger_moves_the_pointer_on_the_curve_and_rests_in_its_box() {
    let mut pad = Pad::dell();
    // 30 mm in 240 ms: 125 mm/s, where a millimeter is 10 pixels.
    pad.stroke(0, (20.0, 40.0), (50.0, 40.0), 30);
    let dx: f64 = pad
        .take()
        .iter()
        .map(|act| match act {
            Act::Move { dx, .. } => *dx,
            _ => 0.0,
        })
        .sum();
    assert!((dx - 300.0).abs() < 1.0, "{dx}");
    // A finger that trembles under 0.2 mm moves nothing.
    for frame in 0..20u32 {
        let wobble = if frame % 2 == 0 { 0.0 } else { 0.15 };
        pad.frame(1000 + 8 * u64::from(frame), &[finger(0, 2, 30.0 + wobble, 40.0)], false);
    }
    assert!(!pad.take().iter().any(|act| matches!(act, Act::Move { .. })));
}

/// Two fingers 12 mm apart from (`x`, `y`) moving by (`dx`, `dy`) mm
/// over `frames` frames from `ms`, then lifted one after the other.
fn two_fingers(pad: &mut Pad, ms: u64, (x, y): (f64, f64), (dx, dy): (f64, f64), frames: u32) {
    for frame in 0..=frames {
        let along = f64::from(frame) / f64::from(frames);
        let (x, y) = (x + dx * along, y + dy * along);
        let at = [finger(0, 1, x, y), finger(1, 2, x + 12.0, y)];
        pad.frame(ms + 8 * u64::from(frame), &at, false);
    }
    let end = ms + 8 * u64::from(frames);
    let (x, y) = (x + dx, y + dy);
    pad.frame(end + 8, &[finger(0, 1, x, y)], false);
    pad.frame(end + 16, &[finger(0, 1, x, y + 3.0)], false);
    pad.frame(end + 24, &[], false);
}

#[test]
fn two_fingers_scroll_by_themselves_and_stop_when_they_lift() {
    let mut pad = Pad::dell();
    two_fingers(&mut pad, 0, (40.0, 20.0), (0.0, 20.0), 20);
    let acts = pad.take();
    let dy: f64 =
        acts.iter().map(|act| if let Act::Scroll { dy, .. } = act { *dy } else { 0.0 }).sum();
    // Down 20 mm, 10 pixels a millimeter, less the 1.5 mm it takes to
    // tell a scroll.
    assert!(dy > 170.0 && dy <= 200.0, "{dy}");
    // Fingers scroll as fingers: no wheel's notches, no pointer motion,
    // not even from the finger that lifts last.
    assert!(
        !acts.iter().any(|act| matches!(act, Act::Move { .. } | Act::Button { .. })),
        "{acts:?}"
    );
    assert_eq!(acts.iter().filter(|act| **act == Act::ScrollStop).count(), 1);
}

#[test]
fn natural_scrolling_turns_the_direction_around() {
    let mut pad = Pad::new(dell(), Settings { natural_scroll: true, ..Settings::default() });
    two_fingers(&mut pad, 0, (40.0, 20.0), (0.0, 20.0), 20);
    let dy: f64 =
        pad.take().iter().map(|act| if let Act::Scroll { dy, .. } = act { *dy } else { 0.0 }).sum();
    assert!(dy < -170.0, "{dy}");
}

#[test]
fn a_flick_coasts_for_a_program_that_asks_and_a_touch_ends_it() {
    let mut pad = Pad::dell();
    two_fingers(&mut pad, 0, (40.0, 10.0), (0.0, 40.0), 8);
    pad.take();
    pad.engine.coast(pad.now_ns);
    pad.wait_until(pad.now_ns + 100 * MS);
    let coasted = pad.take();
    assert!(
        coasted.iter().any(|act| matches!(act, Act::Coast { dy, .. } if *dy > 0.0)),
        "{coasted:?}"
    );
    pad.frame(pad.now_ns / MS + 1, &[finger(0, 9, 50.0, 40.0)], false);
    pad.wait_until(pad.now_ns + 500 * MS);
    assert!(!pad.take().iter().any(|act| matches!(act, Act::Coast { .. })));
}

#[test]
fn two_fingers_that_spread_pinch_and_zoom_in_tenths() {
    let mut pad = Pad::dell();
    for frame in 0..=20u32 {
        let spread = f64::from(frame);
        let at = [finger(0, 1, 40.0 - spread, 40.0), finger(1, 2, 52.0 + spread, 40.0)];
        pad.frame(8 * u64::from(frame), &at, false);
    }
    pad.frame(200, &[], false);
    let acts = pad.take();
    assert_eq!(acts.first(), Some(&Act::PinchBegin), "{acts:?}");
    assert_eq!(acts.last(), Some(&Act::PinchEnd));
    let steps: i32 =
        acts.iter().map(|act| if let Act::Zoom { steps } = act { *steps } else { 0 }).sum();
    // Counted from where the pinch was told, 8 mm wider than the 12 mm
    // the fingers landed apart: from 20 mm to 52 is ln(2.6) / ln(1.1),
    // ten steps.
    assert_eq!(steps, 10, "{acts:?}");
}

/// Three or four fingers from (40, 40) moving by (`dx`, `dy`) mm over
/// `frames` frames of 8 ms from `ms`, then lifted.
fn swipe(pad: &mut Pad, ms: u64, fingers: usize, (dx, dy): (f64, f64), frames: u32) {
    for frame in 0..=frames {
        let along = f64::from(frame) / f64::from(frames);
        let at: Vec<Contact> = (0..fingers)
            .map(|slot| {
                let x = 30.0 + 10.0 * f64::from(u32::try_from(slot).unwrap()) + dx * along;
                finger(slot, 20 + i32::try_from(slot).unwrap(), x, 40.0 + dy * along)
            })
            .collect();
        pad.frame(ms + 8 * u64::from(frame), &at, false);
    }
    pad.frame(ms + 8 * u64::from(frames) + 8, &[], false);
}

fn swipes(acts: &[Act]) -> Vec<(usize, Toward, Phase)> {
    acts.iter()
        .filter_map(|act| match *act {
            Act::Swipe { fingers, toward, phase } => Some((fingers, toward, phase)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_slow_swipe_is_armed_steps_and_acts_as_the_fingers_lift() {
    let mut pad = Pad::dell();
    // 55 mm in a second: armed at 25, a step at 50.
    swipe(&mut pad, 0, 3, (-55.0, 0.0), 125);
    let said = swipes(&pad.take());
    let left = |phase| (3, Toward::Left, phase);
    assert_eq!(said, [left(Phase::Armed), left(Phase::Step { back: false }), left(Phase::Done)]);
    // Four fingers fast: done at once, and nothing at the lift.
    swipe(&mut pad, 2000, 4, (0.0, -30.0), 10);
    assert_eq!(swipes(&pad.take()), [(4, Toward::Up, Phase::Done)]);
}

/// Each swipe that ended, as it was said to: how many fingers, which way,
/// how far they were, which was said with their last frame too, and how
/// fast they went as they lifted.
fn followed(acts: &[Act]) -> Vec<(usize, Toward, f64, Option<f64>)> {
    let mut last = None;
    let mut ends = Vec::new();
    for act in acts {
        match *act {
            Act::SwipeMoved { share, .. } => last = Some(share),
            Act::SwipeEnded { fingers, toward, share, speed } => {
                assert_eq!(last.take(), Some(share), "it ends where it was");
                ends.push((fingers, toward, share, speed));
            }
            _ => {}
        }
    }
    ends
}

#[test]
fn the_fingers_of_a_swipe_are_followed_until_they_lift_or_others_land_or_press() {
    let mut pad = Pad::dell();
    swipe(&mut pad, 0, 3, (-55.0, 0.0), 125);
    let [(3, Toward::Left, share, Some(speed))] = followed(&pad.take())[..] else { panic!() };
    assert!((2.15..2.25).contains(&share) && (0.0..FLICK).contains(&speed), "{share} {speed}");
    // Three that are joined by a fourth, which swipe on together, and a
    // press that ends that.
    let row = |fingers: usize, x: f64| -> Vec<Contact> {
        let at = (0..fingers).map(|slot| (slot, 60 + i32::try_from(slot).unwrap()));
        at.map(|(slot, id)| finger(slot, id, 20.0 + 10.0 * f64::from(id - 60) + x, 40.0)).collect()
    };
    for frame in 0..=20_u32 {
        pad.frame(2000 + 8 * u64::from(frame), &row(3, f64::from(frame)), false);
    }
    for frame in 21..=40_u32 {
        pad.frame(2000 + 8 * u64::from(frame), &row(4, f64::from(frame)), false);
    }
    pad.frame(2400, &row(4, 40.0), true);
    let ends = followed(&pad.take());
    let expected = [(3, Toward::Right, None), (4, Toward::Right, None)];
    assert_eq!(ends.iter().map(|end| (end.0, end.1, end.3)).collect::<Vec<_>>(), expected);
    // A touchpad that is turned off says so too.
    let mut pad = Pad::dell();
    for frame in 0..=20_u32 {
        pad.frame(8 * u64::from(frame), &row(3, f64::from(frame)), false);
    }
    pad.engine.stop(200 * MS, &mut pad.acts);
    assert_eq!(followed(&pad.take()).len(), 1);
}

#[test]
fn a_swipe_that_comes_back_does_nothing_and_gestures_off_swipe_never() {
    let mut pad = Pad::dell();
    for frame in 0..=60u32 {
        let x = if frame <= 30 { f64::from(frame) } else { f64::from(60 - frame) };
        let at: Vec<Contact> = (0..3)
            .map(|slot| {
                finger(
                    slot,
                    30 + i32::try_from(slot).unwrap(),
                    20.0 + 10.0 * f64::from(u32::try_from(slot).unwrap()) + x,
                    40.0,
                )
            })
            .collect();
        pad.frame(16 * u64::from(frame), &at, false);
    }
    pad.frame(1000, &[], false);
    let said: Vec<Phase> = swipes(&pad.take()).into_iter().map(|(_, _, phase)| phase).collect();
    assert_eq!(said.first(), Some(&Phase::Armed));
    assert_eq!(said.last(), Some(&Phase::Canceled));
    let mut pad = Pad::new(dell(), Settings { gestures: false, ..Settings::default() });
    swipe(&mut pad, 0, 3, (-55.0, 0.0), 125);
    let acts = pad.take();
    assert!(acts.is_empty(), "{acts:?}");
}

#[test]
fn clicking_a_clickpad_is_by_fingers_or_by_where() {
    let mut pad = Pad::dell();
    let one = [finger(0, 1, 50.0, 40.0)];
    pad.frame(0, &one, false);
    pad.frame(8, &one, true);
    pad.frame(16, &one, false);
    assert_eq!(pad.buttons(), [LEFT, LEFT_UP]);
    let two = [finger(0, 1, 50.0, 40.0), finger(1, 2, 62.0, 40.0)];
    pad.frame(1000, &two, false);
    pad.frame(1008, &two, true);
    pad.frame(1016, &two, false);
    assert_eq!(pad.buttons(), [(BTN_RIGHT, true), (BTN_RIGHT, false)]);
    // One finger at the bottom right is the right button with `both`,
    // the left with `fingers`.
    let corner = [finger(0, 3, 90.0, 72.0)];
    pad.frame(2000, &corner, false);
    pad.frame(2008, &corner, true);
    pad.frame(2016, &corner, false);
    assert_eq!(pad.buttons(), [(BTN_RIGHT, true), (BTN_RIGHT, false)]);
    let mut pad = Pad::new(dell(), Settings { click: ClickMethod::Fingers, ..Settings::default() });
    pad.frame(0, &corner, false);
    pad.frame(8, &corner, true);
    pad.frame(16, &corner, false);
    assert_eq!(pad.buttons(), [LEFT, LEFT_UP]);
}

#[test]
fn a_thumb_presses_while_a_finger_drags_and_does_not_count() {
    let mut pad = Pad::dell();
    let thumb = finger(0, 1, 50.0, 72.0);
    pad.frame(0, &[thumb], false);
    pad.frame(300, &[thumb, finger(1, 2, 40.0, 30.0)], false);
    // The finger moves away while the thumb rests: a thumb.
    for frame in 1..=10u32 {
        let x = 40.0 + f64::from(frame);
        pad.frame(300 + 8 * u64::from(frame), &[thumb, finger(1, 2, x, 30.0)], false);
    }
    // The thumb presses: one finger counts, in the middle, so the left.
    pad.frame(400, &[thumb, finger(1, 2, 50.0, 30.0)], true);
    for frame in 1..=10u32 {
        let x = 50.0 + f64::from(frame);
        pad.frame(400 + 8 * u64::from(frame), &[thumb, finger(1, 2, x, 30.0)], true);
    }
    pad.frame(500, &[thumb, finger(1, 2, 60.0, 30.0)], false);
    let acts = pad.take();
    let dragged = acts.iter().skip_while(|act| !matches!(act, Act::Button { pressed: true, .. }));
    assert!(
        dragged.filter(|act| matches!(act, Act::Move { dx, .. } if *dx > 0.0)).count() >= 5,
        "{acts:?}"
    );
    let buttons: Vec<_> = acts.iter().filter(|act| matches!(act, Act::Button { .. })).collect();
    assert_eq!(
        buttons,
        [
            &Act::Button { code: BTN_LEFT, pressed: true },
            &Act::Button { code: BTN_LEFT, pressed: false }
        ]
    );
}

#[test]
fn a_touch_299_ms_after_a_key_does_nothing_and_one_at_301_taps() {
    let mut pad = Pad::dell();
    pad.engine.key(1000 * MS, KEY_A, true);
    pad.engine.key(1010 * MS, KEY_A, false);
    tap(&mut pad, 1299, 1, 80);
    // A hand that typed does nothing until it lifts, however it moves.
    pad.engine.key(3000 * MS, KEY_A, true);
    pad.stroke(3299, (30.0, 40.0), (60.0, 40.0), 20);
    let acts = pad.take();
    assert!(acts.is_empty(), "{acts:?}");
    pad.engine.key(5000 * MS, KEY_A, true);
    tap(&mut pad, 5301, 1, 80);
    assert_eq!(pad.buttons(), [LEFT]);
}

#[test]
fn a_palm_never_counts_and_a_touch_at_the_side_that_comes_in_moves_late() {
    let mut pad = Pad::dell();
    let palm = Contact { palm: true, ..finger(0, 1, 50.0, 40.0) };
    pad.frame(0, &[palm], false);
    pad.frame(100, &[Contact { x: 700, ..palm }], false);
    pad.frame(120, &[], false);
    pad.wait_until(1000 * MS);
    assert!(pad.take().is_empty());
    // Landing 3 mm from the left edge and coming in too slowly to be a
    // finger, 2.5 mm in 200 ms: nothing while it is in the side's 6 mm,
    // then the pointer moves; no tap ever.
    let at = |frame: u32| finger(0, 2, 3.0 + f64::from(frame) * 0.1, 40.0);
    for frame in 0..=30u32 {
        pad.frame(2000 + 8 * u64::from(frame), &[at(frame)], false);
    }
    assert_eq!(pad.take(), []);
    for frame in 31..=60u32 {
        pad.frame(2000 + 8 * u64::from(frame), &[at(frame)], false);
    }
    pad.frame(2500, &[], false);
    let acts = pad.take();
    assert!(acts.iter().any(|act| matches!(act, Act::Move { .. })), "{acts:?}");
    assert!(!acts.iter().any(|act| matches!(act, Act::Button { .. })));
    // One that comes in fast enough, 5 mm in 80 ms, is a finger then.
    for frame in 0..=20u32 {
        let x = 3.0 + f64::from(frame) * 0.5;
        pad.frame(3000 + 8 * u64::from(frame), &[finger(0, 3, x, 40.0)], false);
    }
    assert!(pad.take().iter().any(|act| matches!(act, Act::Move { .. })));
}

/// A PS/2 pad of `slots` slots, as Synaptics' and Elantech's are: 70
/// by 50 mm at 40 units a millimeter.
fn ps2(slots: usize, semi_mt: bool, top_buttons: bool) -> Surface {
    Surface {
        x: Axis { min: 0, max: 2800, per_mm: 40 },
        y: Axis { min: 0, max: 2000, per_mm: 40 },
        slots,
        clickpad: true,
        semi_mt,
        top_buttons,
    }
}

/// A finger on a PS/2 pad of 40 units a millimeter.
fn at40(slot: usize, id: i32, x: f64, y: f64) -> Contact {
    // A few thousand units.
    let unit = |mm: f64| (mm * 40.0).round() as i32;
    Contact { slot, id, x: unit(x), y: unit(y), palm: false }
}

#[test]
fn a_two_slot_pad_counts_a_third_finger_for_taps_and_swipes() {
    let mut pad = Pad::new(ps2(2, false, false), Settings::default());
    let two = [at40(0, 1, 20.0, 25.0), at40(1, 2, 32.0, 25.0)];
    pad.frame_of(0, &two, 3, 0);
    pad.frame_of(100, &two, 3, 0);
    pad.frame_of(100, &[], 0, 0);
    pad.wait_until(500 * MS);
    assert_eq!(pad.buttons(), [(BTN_MIDDLE, true), (BTN_MIDDLE, false)]);
    for frame in 0..=40u32 {
        let x = 20.0 - f64::from(frame);
        let two = [at40(0, 3, x + 30.0, 25.0), at40(1, 4, x + 42.0, 25.0)];
        pad.frame_of(1000 + 8 * u64::from(frame), &two, 3, 0);
    }
    pad.frame_of(1400, &[], 0, 0);
    assert_eq!(done(&pad.take()), [(3, Toward::Left)]);
}

#[test]
fn a_one_slot_pad_scrolls_with_two_fingers_as_its_one_known_finger_moves() {
    let mut pad = Pad::new(ps2(1, false, false), Settings::default());
    for frame in 0..=20u32 {
        let y = 10.0 + f64::from(frame);
        pad.frame_of(8 * u64::from(frame), &[at40(0, 1, 30.0, y)], 2, 0);
    }
    pad.frame_of(200, &[], 0, 0);
    let acts = pad.take();
    let dy: f64 =
        acts.iter().map(|act| if let Act::Scroll { dy, .. } = act { *dy } else { 0.0 }).sum();
    assert!((dy - 200.0).abs() < 1.0, "{acts:?}");
    assert!(!acts.iter().any(|act| matches!(act, Act::Move { .. })));
}

#[test]
fn a_box_scrolls_by_its_middle_and_never_pinches() {
    let mut pad = Pad::new(ps2(2, true, false), Settings::default());
    // The corners move apart as the box grows, and together down.
    for frame in 0..=20u32 {
        let (grow, down) = (f64::from(frame) * 0.5, f64::from(frame));
        let corners = [at40(0, 1, 20.0 - grow, 10.0 + down), at40(1, 2, 40.0 + grow, 14.0 + down)];
        pad.frame_of(8 * u64::from(frame), &corners, 2, 0);
    }
    pad.frame_of(200, &[], 0, 0);
    let acts = pad.take();
    assert!(acts.iter().any(|act| matches!(act, Act::Scroll { dy, .. } if *dy > 0.0)), "{acts:?}");
    assert!(!acts.iter().any(|act| matches!(act, Act::PinchBegin | Act::Zoom { .. })));
    // Spreading in place: no scroll, no pinch.
    for frame in 0..=20u32 {
        let grow = f64::from(frame);
        let corners = [at40(0, 3, 30.0 - grow, 20.0), at40(1, 4, 40.0 + grow, 24.0)];
        pad.frame_of(1000 + 8 * u64::from(frame), &corners, 2, 0);
    }
    pad.frame_of(1200, &[], 0, 0);
    let acts = pad.take();
    assert!(!acts.iter().any(|act| matches!(act, Act::PinchBegin | Act::Zoom { .. })), "{acts:?}");
}

#[test]
fn the_top_strip_presses_the_stick_s_three_buttons_and_never_moves_the_pointer() {
    let mut pad = Pad::new(ps2(2, false, true), Settings::default());
    for (ms, x, code) in [(0, 10.0, BTN_LEFT), (1000, 35.0, BTN_MIDDLE), (2000, 60.0, BTN_RIGHT)] {
        let resting = [at40(0, 1, x, 4.0)];
        pad.frame(ms, &resting, false);
        pad.frame(ms + 8, &[at40(0, 1, x + 3.0, 5.0)], true);
        pad.frame(ms + 16, &[at40(0, 1, x + 6.0, 5.0)], false);
        pad.frame(ms + 24, &[], false);
        let acts = pad.take();
        let pressed = Act::StickButton { code, pressed: true };
        let released = Act::StickButton { code, pressed: false };
        assert_eq!(acts, [pressed, released], "{x} mm");
    }
}

#[test]
fn events_make_frames_of_every_slot_and_count_fingers_past_the_slots() {
    use radix_abi::input::{
        ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_MT_TOOL_TYPE, ABS_MT_TRACKING_ID,
        BTN_TOOL_FINGER, BTN_TOOL_TRIPLETAP, EV_ABS, EV_KEY, EV_SYN, MT_TOOL_PALM, SYN_REPORT,
    };
    let mut frames = Frames::default();
    let mut feed = |events: &[(u16, u16, i32)]| {
        let mut made = None;
        for &(kind, code, value) in events {
            made = frames.take(5, kind, code, value).cloned();
        }
        made
    };
    let first = feed(&[
        (EV_ABS, ABS_MT_TRACKING_ID, 7),
        (EV_ABS, ABS_MT_POSITION_X, 100),
        (EV_ABS, ABS_MT_POSITION_Y, 200),
        (EV_ABS, ABS_MT_SLOT, 1),
        (EV_ABS, ABS_MT_TRACKING_ID, 8),
        (EV_ABS, ABS_MT_POSITION_X, 300),
        (EV_ABS, ABS_MT_TOOL_TYPE, MT_TOOL_PALM),
        (EV_KEY, BTN_TOOL_TRIPLETAP, 1),
        (EV_KEY, BTN_LEFT, 1),
        (EV_SYN, SYN_REPORT, 0),
    ])
    .unwrap();
    let contacts = [
        Contact { slot: 0, id: 7, x: 100, y: 200, palm: false },
        Contact { slot: 1, id: 8, x: 300, y: 0, palm: true },
    ];
    assert_eq!(first, Frame { time_ns: 5, contacts: contacts.to_vec(), fingers: 3, buttons: 1 });
    // Slot 1 stays named: its finger lifts; slot 0's keeps its place.
    let second = feed(&[
        (EV_ABS, ABS_MT_TRACKING_ID, -1),
        (EV_KEY, BTN_TOOL_TRIPLETAP, 0),
        (EV_KEY, BTN_TOOL_FINGER, 1),
        (EV_KEY, BTN_LEFT, 0),
        (EV_SYN, SYN_REPORT, 0),
    ])
    .unwrap();
    assert_eq!(second.contacts, [contacts[0]]);
    assert_eq!((second.fingers, second.buttons), (1, 0));
    // After lost events, what the device holds stands.
    let mut keys = vec![0u8; 64];
    keys[usize::from(BTN_TOOL_FINGER / 8)] |= 1 << (BTN_TOOL_FINGER % 8);
    let held =
        Held { ids: vec![-1, 9], x: vec![0, 50], y: vec![0, 60], tools: vec![], slot: 1, keys };
    frames.resync(&held);
    let third = frames.take(9, EV_SYN, SYN_REPORT, 0).unwrap();
    assert_eq!(third.contacts, [Contact { slot: 1, id: 9, x: 50, y: 60, palm: false }]);
    assert_eq!((third.fingers, third.buttons), (1, 0));
}

#[test]
fn letting_go_forgets_the_fingers_but_not_the_typing() {
    let mut pad = Pad::dell();
    pad.engine.key(0, KEY_A, true);
    pad.frame(100, &[finger(0, 1, 50.0, 40.0)], false);
    pad.engine.let_go();
    // The same finger after the loss is new, and lands 110 ms after a
    // key: a hand that typed.
    pad.frame(110, &[finger(0, 1, 50.0, 40.0)], false);
    pad.frame(150, &[finger(0, 1, 60.0, 40.0)], false);
    pad.frame(160, &[], false);
    assert!(pad.take().is_empty());
}

/// A recording of `hardware inputs --record`: the touchpad it was made
/// on, what its slots held when it began, and its events.
struct Recording {
    surface: Surface,
    held: Held,
    events: Vec<(u64, u16, u16, i32)>,
}

/// Reads a recording's text: `# axis CODE min A max B ... resolution R`
/// lines, a `# is:` line, `# slots CODE V...` lines, then one event a
/// line, `time_ns kind code value`.
fn recording(text: &str) -> Recording {
    let mut axes = std::collections::HashMap::new();
    let (mut held, mut clickpad, mut events) = (Held::default(), false, Vec::new());
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let number = |at: usize| words[at].parse::<i32>().unwrap();
        match words[..] {
            ["#", "axis", code, ..] => {
                let axis = Axis { min: number(4), max: number(6), per_mm: number(12) };
                axes.insert(code.parse::<u16>().unwrap(), axis);
            }
            ["#", "is:", ..] => clickpad = line.contains("clickpad"),
            ["#", "slots", code, ..] => {
                let values: Vec<i32> = (3..words.len()).map(number).collect();
                match code.parse::<u16>().unwrap() {
                    radix_abi::input::ABS_MT_TRACKING_ID => held.ids = values,
                    radix_abi::input::ABS_MT_POSITION_X => held.x = values,
                    radix_abi::input::ABS_MT_POSITION_Y => held.y = values,
                    radix_abi::input::ABS_MT_TOOL_TYPE => held.tools = values,
                    _ => {}
                }
            }
            [time, kind, code, value] if !time.starts_with('#') => events.push((
                time.parse().unwrap(),
                kind.parse().unwrap(),
                code.parse().unwrap(),
                value.parse().unwrap(),
            )),
            _ => {}
        }
    }
    let surface = Surface {
        x: axes[&radix_abi::input::ABS_MT_POSITION_X],
        y: axes[&radix_abi::input::ABS_MT_POSITION_Y],
        slots: held.ids.len(),
        clickpad,
        semi_mt: false,
        top_buttons: false,
    };
    Recording { surface, held, events }
}

/// What the recording `text` comes to with `settings`, ticked as
/// windowd ticks the engine.
fn played(text: &str, settings: Settings) -> Vec<Act> {
    let recording = recording(text);
    let mut pad = Pad::new(recording.surface, settings);
    let mut frames = Frames::default();
    frames.resync(&recording.held);
    for (time_ns, kind, code, value) in recording.events {
        pad.wait_until(time_ns);
        if let Some(frame) = frames.take(time_ns, kind, code, value) {
            pad.engine.frame(frame, &mut pad.acts);
        }
    }
    pad.wait_until(pad.now_ns + 3_000 * MS);
    pad.take()
}

fn buttons_of(acts: &[Act]) -> Vec<(u16, bool)> {
    acts.iter()
        .filter_map(|act| match *act {
            Act::Button { code, pressed } => Some((code, pressed)),
            _ => None,
        })
        .collect()
}

/// The Done swipes of `acts`.
fn done(acts: &[Act]) -> Vec<(usize, Toward)> {
    swipes(acts)
        .into_iter()
        .filter(|(_, _, phase)| *phase == Phase::Done)
        .map(|(fingers, toward, _)| (fingers, toward))
        .collect()
}

#[test]
fn the_dell_s_taps_click_unless_the_finger_rolled_away() {
    // Three taps of one finger, then two of two. The second and third
    // of one finger rolled 3 and 6.7 mm towards the person as they
    // lifted, and the second of two fingers 3.5 and 5 mm the same way:
    // they move the pointer and scroll, and click nothing.
    let acts = played(include_str!("../recordings/tap.events"), Settings::default());
    let right = [(BTN_RIGHT, true), (BTN_RIGHT, false)];
    assert_eq!(buttons_of(&acts), [[LEFT, LEFT_UP], right].concat());
}

#[test]
fn the_dell_s_tap_then_a_touch_338_ms_later_is_a_click_and_then_motion() {
    // The finger landed again 338 ms after the tap lifted, past the
    // 180 ms in which a touch continues the tap's press: the tap is a
    // click, and the finger then moves the pointer with no button held.
    let acts = played(include_str!("../recordings/tap-drag.events"), Settings::default());
    assert_eq!(buttons_of(&acts), [LEFT, LEFT_UP]);
    let released =
        acts.iter().position(|act| *act == Act::Button { code: BTN_LEFT, pressed: false });
    let moved_after =
        acts[released.unwrap()..].iter().filter(|act| matches!(act, Act::Move { .. }));
    assert!(moved_after.count() > 100);
}

#[test]
fn the_dell_s_two_fingers_scroll_both_ways_and_click_nothing() {
    let acts = played(include_str!("../recordings/scroll.events"), Settings::default());
    let scrolled = |down: bool| {
        acts.iter().any(|act| matches!(act, Act::Scroll { dy, .. } if (*dy > 0.0) == down))
    };
    assert!(scrolled(true) && scrolled(false));
    assert!(acts.contains(&Act::ScrollStop));
    let other = |act: &&Act| {
        matches!(act, Act::Button { .. } | Act::Zoom { .. } | Act::PinchBegin | Act::Swipe { .. })
    };
    assert_eq!(acts.iter().filter(other).count(), 0, "{acts:?}");
}

#[test]
fn the_dell_s_swipes_act_each_way() {
    // The person swiped three fingers left and right, four left and
    // right, then three up and down.
    let acts = played(include_str!("../recordings/swipes.events"), Settings::default());
    let said = done(&acts);
    let expected = [
        (3, Toward::Left),
        (3, Toward::Right),
        (4, Toward::Left),
        (4, Toward::Right),
        (3, Toward::Up),
        (3, Toward::Down),
        // The take holds one more three-finger swipe left after the six
        // asked for, and a three-finger flick up too short to act.
        (3, Toward::Left),
    ];
    assert_eq!(said, expected, "{said:?}");
    assert!(!acts.iter().any(|act| matches!(act, Act::Button { .. })));
    // Of all of them that flick alone did not go far enough, and it was as
    // fast as one that is meant.
    let short = followed(&acts).into_iter().filter(|end| end.2 < 1.0);
    let [(3, Toward::Up, _, Some(speed))] = short.collect::<Vec<_>>()[..] else { panic!() };
    assert!(speed > FLICK, "{speed}");
}

#[test]
fn the_dell_s_slow_finger_moves_the_pointer_less_a_millimeter_than_its_fast_one() {
    let acts = played(include_str!("../recordings/slow-fast.events"), Settings::default());
    let gains: Vec<f64> = acts
        .iter()
        .filter_map(|act| match *act {
            Act::Move { dx, dy, raw } => {
                let mm = raw.0.hypot(raw.1) / motion::COUNTS_PER_MM;
                Some(dx.hypot(dy) / mm)
            }
            _ => None,
        })
        .collect();
    let least = gains.iter().copied().fold(f64::INFINITY, f64::min);
    let most = gains.iter().copied().fold(0.0, f64::max);
    // Slowly, under 7 mm/s, a millimeter is less than the 10 pixels of an
    // ordinary speed; quickly back, at about 180 mm/s, it is more.
    assert!(least < 8.0 && most > 12.0, "from {least} to {most}");
}

#[test]
fn the_dell_s_thumb_resting_above_the_thumb_zone_counts_and_its_finger_taps_nothing() {
    // The thumb rested about 61 mm down the 77 mm pad, above its bottom
    // 15%, so it is a finger that was down first: the other finger's
    // taps are no taps, and nothing is a right click. The thumb rule is
    // `a_thumb_presses_while_a_finger_drags_and_does_not_count`'s.
    let acts = played(include_str!("../recordings/thumb-click.events"), Settings::default());
    assert_eq!(buttons_of(&acts), [], "{acts:?}");
}

#[test]
fn the_dell_s_clicks_with_one_and_two_fingers_are_the_left_and_the_right() {
    let acts = played(include_str!("../recordings/fingers.events"), Settings::default());
    let right = [(BTN_RIGHT, true), (BTN_RIGHT, false)];
    assert_eq!(buttons_of(&acts), [[LEFT, LEFT_UP], right].concat());
}

#[test]
fn a_touchpad_turned_off_lets_go_of_what_it_holds() {
    // A tap's button, which goes up when the tap's time passes.
    let mut pad = Pad::dell();
    tap(&mut pad, 0, 1, 50);
    assert_eq!(pad.buttons(), [LEFT]);
    pad.engine.stop(60 * MS, &mut pad.acts);
    assert_eq!(pad.buttons(), [LEFT_UP]);
    assert_eq!(pad.engine.due(), None);
    // The clickpad, pressed.
    pad.frame(1000, &[finger(0, 1, 30.0, 40.0)], true);
    assert_eq!(pad.buttons(), [LEFT]);
    pad.engine.stop(1010 * MS, &mut pad.acts);
    assert_eq!(pad.buttons(), [LEFT_UP]);
    // Fingers that scroll, which do not go on by themselves.
    for frame in 0..=10_u32 {
        let y = 30.0 + 2.0 * f64::from(frame);
        pad.frame(
            2000 + 8 * u64::from(frame),
            &[finger(0, 1, 30.0, y), finger(1, 2, 42.0, y)],
            false,
        );
    }
    assert!(pad.take().iter().any(|act| matches!(act, Act::Scroll { .. })));
    pad.engine.stop(2090 * MS, &mut pad.acts);
    assert_eq!(pad.take(), [Act::ScrollStop]);
    pad.engine.coast(2090 * MS);
    assert_eq!(pad.engine.due(), None);
}

#[test]
fn a_finger_in_the_slot_of_one_that_lifted_lands_where_it_lands() {
    use radix_abi::input::{
        ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_TRACKING_ID, EV_ABS, EV_SYN, SYN_REPORT,
    };
    let mut frames = Frames::default();
    let mut feed = |events: &[(u16, i32)]| {
        let mut made = None;
        for &(code, value) in events {
            made = frames.take(5, EV_ABS, code, value).cloned();
        }
        made.or_else(|| frames.take(5, EV_SYN, SYN_REPORT, 0).cloned())
    };
    feed(&[(ABS_MT_TRACKING_ID, 1), (ABS_MT_POSITION_X, 100), (ABS_MT_POSITION_Y, 200)]);
    assert_eq!(feed(&[(ABS_MT_TRACKING_ID, -1)]).unwrap().contacts, []);
    // The device does not say again the X it holds.
    let next = feed(&[(ABS_MT_TRACKING_ID, 2), (ABS_MT_POSITION_Y, 260)]).unwrap();
    assert_eq!(next.contacts, [Contact { slot: 0, id: 2, x: 100, y: 260, palm: false }]);
}

#[test]
fn a_finger_the_device_calls_a_palm_after_it_landed_taps_nothing() {
    let mut pad = Pad::dell();
    let touch = finger(0, 1, 50.0, 40.0);
    pad.frame(0, &[touch], false);
    pad.frame(8, &[Contact { palm: true, ..touch }], false);
    pad.frame(50, &[], false);
    pad.wait_until(500 * MS);
    assert_eq!(pad.buttons(), []);
    // A second tap's finger that turns out a palm ends the first.
    tap(&mut pad, 1000, 1, 50);
    let again = finger(0, 9, 50.0, 40.0);
    pad.frame(1100, &[again], false);
    pad.frame(1108, &[Contact { palm: true, ..again }], false);
    pad.frame(1150, &[], false);
    pad.wait_until(2000 * MS);
    assert_eq!(pad.buttons(), [LEFT, LEFT_UP]);
}

#[test]
fn a_tap_beside_a_thumb_that_says_nothing_for_long_still_clicks() {
    let mut pad = Pad::dell();
    // The thumb rests in the bottom 15% and the pad sends no frame for
    // it while it is still.
    let thumb = finger(1, 5, 35.0, 72.0);
    pad.frame(0, &[thumb], false);
    pad.frame(300, &[thumb, finger(0, 6, 40.0, 30.0)], false);
    pad.frame(380, &[thumb], false);
    pad.wait_until(700 * MS);
    assert_eq!(pad.buttons(), [LEFT, LEFT_UP]);
}

#[test]
fn a_finger_that_lands_as_the_pad_is_pressed_clicks_once() {
    let mut pad = Pad::dell();
    let touch = finger(0, 1, 30.0, 40.0);
    pad.frame(0, &[touch], true);
    pad.frame(60, &[touch], false);
    pad.frame(100, &[], false);
    pad.wait_until(500 * MS);
    assert_eq!(pad.buttons(), [LEFT, LEFT_UP]);
}

#[test]
fn a_finger_that_lands_on_a_scroll_ends_it_where_it_is() {
    let mut pad = Pad::dell();
    for frame in 0..=10_u32 {
        let y = 30.0 + 2.0 * f64::from(frame);
        let at = [finger(0, 1, 30.0, y), finger(1, 2, 42.0, y)];
        pad.frame(8 * u64::from(frame), &at, false);
    }
    let y = 50.0;
    let three = [finger(0, 1, 30.0, y), finger(1, 2, 42.0, y), finger(2, 3, 54.0, y)];
    pad.frame(88, &three, false);
    assert!(pad.take().contains(&Act::ScrollStop));
    pad.engine.coast(88 * MS);
    assert_eq!(pad.engine.due(), None);
}

#[test]
fn the_finger_left_after_two_moves_the_pointer_from_where_it_is() {
    let mut pad = Pad::dell();
    let rest = finger(1, 2, 60.0, 40.0);
    // One finger moves 6 mm while another rests: neither a scroll nor a
    // pinch, and the pointer stays.
    for frame in 0..=12_u32 {
        let at = [finger(0, 1, 30.0 + 0.5 * f64::from(frame), 40.0), rest];
        pad.frame(8 * u64::from(frame), &at, false);
    }
    assert_eq!(pad.take(), []);
    // The resting one lifts; the other moves on by 0.5 mm a frame.
    for frame in 13..=16_u32 {
        pad.frame(
            8 * u64::from(frame),
            &[finger(0, 1, 30.0 + 0.5 * f64::from(frame), 40.0)],
            false,
        );
    }
    let most = pad.take().iter().fold(0.0_f64, |most, act| match act {
        Act::Move { dx, .. } => most.max(dx.abs()),
        _ => most,
    });
    assert!(most < 20.0, "a move of {most} px");
}

#[test]
fn fingers_down_when_events_were_lost_tap_nothing() {
    let mut pad = Pad::dell();
    pad.frame(1000, &[finger(0, 2, 30.0, 40.0)], false);
    pad.engine.let_go();
    pad.frame(1010, &[finger(0, 2, 30.0, 40.0)], false);
    pad.frame(1050, &[], false);
    pad.wait_until(1500 * MS);
    assert_eq!(pad.buttons(), []);
    tap(&mut pad, 2000, 1, 50);
    assert_eq!(pad.buttons(), [LEFT]);
}
