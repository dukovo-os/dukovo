// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dkv::trace::{self, Part};

use crate::tests::{frame, span, trace};
use crate::{Doing, Trace};

/// The one frame of `trace`: when it began, how long it took, and what it
/// missed.
fn only(trace: &Trace) -> (u64, u64, u32) {
    let [frame] = trace.frames[..] else { panic!("{:?}", trace.frames) };
    (frame.start_ns, frame.took_ns, frame.missed)
}

#[test]
fn a_frame_begins_with_the_turns_that_led_to_it() {
    let parts = [
        // Long before: the app did something else.
        span(Doing::Turn, 1_000, 100),
        span(Doing::Turn, 9_000, 300),
        span(Doing::Turn, 9_400, 100),
        Part::Frame(frame(1, 9_600, 400)),
        // After it began to be built: for the next.
        span(Doing::Turn, 9_700, 10),
    ];
    assert_eq!(only(&trace(&[], &parts)), (9_000, 1_000, 0));
    assert_eq!(only(&trace(&[], &parts[3..])), (9_600, 400, 0));
}

#[test]
fn a_turn_belongs_to_the_first_frame_after_it() {
    let parts = [
        span(Doing::Turn, 0, 100),
        Part::Frame(frame(1, 150, 300)),
        span(Doing::Turn, 200, 100),
        Part::Frame(frame(2, 350, 300)),
    ];
    let trace = trace(&[], &parts);
    let starts: Vec<u64> = trace.frames.iter().map(|frame| frame.start_ns).collect();
    assert_eq!(starts, [0, 200]);
}

#[test]
fn a_frame_is_late_by_the_pictures_that_went_by_without_it() {
    let shown = |after: i64| {
        let mut frame = frame(1, 10_000, 500);
        frame.shown_ns = frame.due_ns.checked_add_signed(after).unwrap();
        Part::Frame(frame)
    };
    // A refresh is 1000 ns here. A screen's clock is not quite the app's.
    for (after, missed) in [(-900, 0), (0, 0), (400, 0), (600, 1), (1_000, 1), (2_900, 3)] {
        assert_eq!(only(&trace(&[], &[shown(after)])).2, missed, "{after}");
    }
    // The app aimed for the right picture as it began to build, but the
    // turn before took two of them.
    let turn = span(Doing::Turn, 7_900, 2_050);
    assert_eq!(only(&trace(&[], &[turn, shown(0)])), (7_900, 2_600, 2));
    // A turn that was over in time costs none.
    let turn = span(Doing::Turn, 9_100, 850);
    assert_eq!(only(&trace(&[], &[turn, shown(0)])).2, 0);
}

#[test]
fn a_frame_that_never_showed_is_late_only_by_what_led_to_it() {
    let never = trace::Frame { shown_ns: 0, refresh_ns: 0, ..frame(1, 90_000_000, 500) };
    assert_eq!(only(&trace(&[], &[Part::Frame(never)])).2, 0);
    // No frame says how long the screen shows a picture: 60 a second then.
    let turn = span(Doing::Turn, 40_000_000, 50_000_000);
    assert_eq!(only(&trace(&[], &[turn, Part::Frame(never)])).2, 2);
}

#[test]
fn only_what_the_screen_can_be_believed_of_is_counted_with() {
    let odd = trace::Frame { refresh_ns: 1, shown_ns: u64::MAX, ..frame(1, 5, 5) };
    assert_eq!(only(&trace(&[], &[Part::Frame(odd)])).2, u32::MAX);
    let slow = trace::Frame { refresh_ns: u64::MAX, ..frame(1, 5, 5) };
    let trace = trace(&[], &[Part::Frame(slow)]);
    assert_eq!((only(&trace).2, trace.refresh_ns), (0, super::REFRESH));
}
