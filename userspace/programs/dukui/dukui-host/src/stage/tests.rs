// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dukui_platform::capture::{Asks, Frame, How, Kind, Pointer, SharedMemory};

use super::*;

fn stage() -> Stage {
    Stage::new(Dress::Dukovo, Look::default())
}

fn pick(how: How, max_rate: u32) -> Wants {
    let sources = vec![Kind::Window, Kind::Screen];
    Wants::Pick(Asks { sources, how, pointer: Pointer::Hidden, max_rate })
}

/// What the stage tells the app of the capture `id`, which its next frame's
/// time brings too when it `waits`.
fn told(stage: &mut Stage, id: u32, waits: bool) -> Vec<Told> {
    if waits {
        let next = stage.deadline().expect("frames come");
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    let of = |event| match event {
        Event::Capture { id: of, told } if of == id => Some(told),
        _ => None,
    };
    stage.events().into_iter().filter_map(of).collect()
}

fn frame(told: &[Told]) -> Option<Frame> {
    told.iter().find_map(|told| if let Told::Frame(frame) = told { Some(*frame) } else { None })
}

#[test]
fn an_app_that_streams_gets_a_pattern_that_moves_and_two_frames_at_the_most() {
    let mut stage = stage();
    let link = stage.capture(7, &pick(How::Stream, 0)).unwrap();
    assert_eq!(stage.prepare().unwrap(), Interest::Nothing, "the loop does not wait");
    let first = told(&mut stage, 7, false);
    let [Told::Chosen { source: Kind::Window, token }, Told::Memory(memory), ..] = &first[..]
    else {
        panic!("{first:?}")
    };
    assert_eq!(token.len(), 64);
    let one = frame(&first).unwrap();
    let two = frame(&told(&mut stage, 7, true)).unwrap();
    let pixels = |memory: &SharedMemory, frame: Frame| {
        let mut row = vec![0; frame.stride as usize];
        memory.0.read(&mut row, u64::from(frame.offset)).unwrap();
        row
    };
    assert_ne!(pixels(memory, one), pixels(memory, two), "it moves");
    assert_eq!(told(&mut stage, 7, true), [], "the app has both");
    link.release(one.number);
    assert_eq!(frame(&told(&mut stage, 7, true)).unwrap().number, 3);
    link.stop();
    assert_eq!(told(&mut stage, 7, true), []);
    assert_eq!(stage.deadline(), None, "nothing wakes the app for one that ended");
}

#[test]
fn a_picture_is_one_frame_and_ends() {
    let mut stage = stage();
    stage.capture(1, &pick(How::Picture, 0)).unwrap();
    let told = told(&mut stage, 1, false);
    assert!(frame(&told).is_some(), "{told:?}");
    assert_eq!(told.last(), Some(&Told::Ended(Reason::Done)));
    assert_eq!(stage.deadline(), None);
}

#[test]
fn a_stream_shows_no_more_frames_than_its_app_asked_for() {
    let mut stage = stage();
    stage.capture(1, &pick(How::Stream, 1)).unwrap();
    assert!(frame(&told(&mut stage, 1, false)).is_some());
    assert_eq!(told(&mut stage, 1, true), [], "a second has not passed");
}

#[test]
fn a_token_counts_once_and_one_of_another_run_not_at_all() {
    let mut stage = stage();
    stage.capture(1, &pick(How::Stream, 0)).unwrap().stop();
    let first = told(&mut stage, 1, false);
    let Told::Chosen { token, .. } = &first[0] else { panic!("{first:?}") };
    let again =
        |token: &str| Wants::Again { token: token.into(), pointer: Pointer::Hidden, max_rate: 0 };
    stage.capture(2, &again(token)).unwrap().stop();
    assert!(frame(&told(&mut stage, 2, false)).is_some());
    for (id, token) in [(3, token.clone()), (4, "f".repeat(64))] {
        stage.capture(id, &again(&token)).unwrap();
        assert_eq!(told(&mut stage, id, false), [Told::Ended(Reason::Gone)], "{token}");
    }
}

#[test]
fn an_app_that_ends_no_capture_is_given_no_more_of_them() {
    let mut stage = stage();
    for id in 0..=CAPTURES_MOST as u32 {
        stage.capture(id, &pick(How::Stream, 0)).unwrap();
    }
    let last = CAPTURES_MOST as u32;
    assert_eq!(told(&mut stage, last, false), [Told::Ended(Reason::NotNow)]);
}

#[test]
fn a_person_who_points_at_a_color_gets_one_though_there_is_no_screen() {
    let mut stage = stage();
    assert!(stage.picks_colors());
    stage.events();
    let _link = stage.pick_color(5, WindowId(1), "The ink").unwrap();
    assert_eq!(stage.events(), [Event::ColorPicked { id: 5, color: Ok(POINTED_AT) }]);
    assert_eq!(stage.events(), [], "once");
}
