// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The test input of a test image's windowd (`dukovo_test_input_v1`,
//! ADR 1039): input that goes through the desktop as a device's does,
//! and the list of windows with the one that has the keyboard. The
//! tests drive the desktop with `dukui-driver`'s own connection, as a
//! boot test does, and a program of `window-test` is the program that
//! hears the keys and the pointer.
//!
//! Run with `--features test-input`: a windowd without it has no code
//! for the protocol.

use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Sender, TryRecvError};

use dukui_driver::{Driver, Error};
use input::abi::{
    BTN_LEFT, BTN_RIGHT, KEY_A, KEY_B, KEY_F2, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_TAB,
};
use window_protocols::client::{WindowSaid, WindowsSaid};
use window_protocols::test_input::Axis;
use window_test::Heard;

use super::{PATIENCE, PERSON, Program, World, middle};
use crate::clients::{Kind, Who};
use crate::keys::Chord;

/// What a test asks the driver to do, in the driver's thread.
type Job = Box<dyn FnOnce(&mut Driver) + Send>;

/// What a test has the driver ask of the test input.
type Ask = fn(&Driver);

/// A test program that drives the desktop: a thread with the driver.
struct Tester {
    jobs: Sender<Job>,
}

/// A driver on a connection the desktop took in, started while the
/// desktop runs: binding the global takes turns of both.
fn start(world: &mut World) -> Tester {
    let (ours, theirs) = UnixStream::pair().unwrap();
    world.desktop.take_in(ours, Who { user: PERSON, process: 0, kind: Kind::Own }).unwrap();
    let (jobs, todo) = mpsc::channel::<Job>();
    let (ready, started) = mpsc::channel();
    std::thread::spawn(move || {
        let mut driver = Driver::from_socket(theirs).expect("the driver could not start");
        ready.send(()).unwrap();
        for job in todo {
            job(&mut driver);
        }
    });
    wait_for(world, &started);
    Tester { jobs }
}

/// Runs the desktop until `answered` has something.
fn wait_for<T>(world: &mut World, answered: &mpsc::Receiver<T>) -> T {
    loop {
        match answered.try_recv() {
            Ok(answer) => return answer,
            Err(TryRecvError::Empty) => world.turn(),
            Err(TryRecvError::Disconnected) => panic!("the driver ended"),
        }
    }
}

/// Has the driver do `job`, and runs the desktop until it has.
fn drive<T: Send + 'static>(
    world: &mut World,
    tester: &Tester,
    job: impl FnOnce(&mut Driver) -> T + Send + 'static,
) -> T {
    let (answer, answered) = mpsc::channel();
    let job = move |driver: &mut Driver| {
        // The test that asked may have failed meanwhile.
        let _ = answer.send(job(driver));
    };
    tester.jobs.send(Box::new(job)).unwrap();
    wait_for(world, &answered)
}

/// Has the driver do what `send` asks of the test input, and wait for
/// the window server to take it: the result of that.
fn send(
    world: &mut World,
    tester: &Tester,
    send: impl FnOnce(&Driver) + Send + 'static,
) -> Result<(), Error> {
    drive(world, tester, move |driver| {
        send(driver);
        driver.finish()
    })
}

fn key(code: u16, pressed: bool) -> Heard {
    Heard::Key { code: u32::from(code), pressed }
}

/// The keys `program` was told of, up to the release of `last`.
fn keys(world: &mut World, program: &Program, last: u16) -> Vec<Heard> {
    let told = world.heard(program, move |heard| *heard == key(last, false));
    told.into_iter().filter(|heard| matches!(heard, Heard::Key { .. })).collect()
}

/// A desktop with a window that has the keyboard, and a driver.
fn with_window() -> (World, Program, Tester) {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    let tester = start(&mut world);
    (world, program, tester)
}

/// What the driver says of the windows, once there are `count` of them.
fn windows_of(world: &mut World, tester: &Tester, count: usize) -> WindowsSaid {
    drive(world, tester, move |driver| {
        let found =
            driver.wait_for(PATIENCE, |said| (said.windows.len() == count).then(|| said.clone()));
        found.unwrap().expect("the windows never were so many")
    })
}

#[test]
fn a_key_reaches_the_window_with_the_keyboard() {
    let (mut world, program, tester) = with_window();
    send(&mut world, &tester, |driver| {
        for down in [true, false] {
            driver.input().key(u32::from(KEY_A), down).unwrap();
        }
    })
    .unwrap();
    assert_eq!(keys(&mut world, &program, KEY_A), [key(KEY_A, true), key(KEY_A, false)]);
}

#[test]
fn a_shortcut_of_the_desktop_is_the_desktop_s_and_no_program_hears_it() {
    let (mut world, program, tester) = with_window();
    send(&mut world, &tester, |driver| {
        for (code, down) in [
            (KEY_LEFTCTRL, true),
            (KEY_LEFTALT, true),
            (KEY_F2, true),
            (KEY_F2, false),
            (KEY_LEFTALT, false),
            (KEY_LEFTCTRL, false),
        ] {
            driver.input().key(u32::from(code), down).unwrap();
        }
    })
    .unwrap();
    assert_eq!(world.desktop.asked(), Some(Chord::Console(2)));
    // The window is told of no key but the modifiers, which come
    // before the chord is known, and the key after.
    send(&mut world, &tester, |driver| {
        for down in [true, false] {
            driver.input().key(u32::from(KEY_B), down).unwrap();
        }
    })
    .unwrap();
    let heard = keys(&mut world, &program, KEY_B);
    assert!(!heard.contains(&key(KEY_F2, true)), "{heard:?}");
    assert_eq!(&heard[heard.len() - 2..], [key(KEY_B, true), key(KEY_B, false)]);
}

#[test]
fn typed_text_is_each_character_s_key_with_shift_where_the_layout_needs_it() {
    let (mut world, program, tester) = with_window();
    send(&mut world, &tester, |driver| driver.input().type_text("aB").unwrap()).unwrap();
    assert_eq!(
        keys(&mut world, &program, KEY_LEFTSHIFT),
        [
            key(KEY_A, true),
            key(KEY_A, false),
            key(KEY_LEFTSHIFT, true),
            key(KEY_B, true),
            key(KEY_B, false),
            key(KEY_LEFTSHIFT, false),
        ]
    );
}

#[test]
fn text_with_a_character_no_key_types_types_none_of_it_and_ends_the_connection() {
    let (mut world, program, tester) = with_window();
    let refused = send(&mut world, &tester, |driver| driver.input().type_text("abé").unwrap());
    let Err(Error::Refused(why)) = refused else { panic!("not refused: {refused:?}") };
    assert!(why.contains("'é'"), "{why}");
    // The text's first characters went nowhere: the next key is the
    // first the window hears.
    world.tap(KEY_TAB);
    assert_eq!(keys(&mut world, &program, KEY_TAB), [key(KEY_TAB, true), key(KEY_TAB, false)]);
}

#[test]
fn what_a_test_asked_after_its_text_was_untypable_is_not_done() {
    let (mut world, program, tester) = with_window();
    let refused = send(&mut world, &tester, |driver| {
        driver.input().type_text("é").unwrap();
        for down in [true, false] {
            driver.input().key(u32::from(KEY_A), down).unwrap();
        }
    });
    assert!(matches!(refused, Err(Error::Refused(_))), "{refused:?}");
    world.tap(KEY_TAB);
    assert_eq!(keys(&mut world, &program, KEY_TAB), [key(KEY_TAB, true), key(KEY_TAB, false)]);
}

#[test]
fn the_pointer_goes_where_it_is_told_and_its_buttons_and_wheels_reach_the_window_under_it() {
    let (mut world, program, tester) = with_window();
    let (left, top) = middle((320, 200));
    let (x, y) = (f64::from(left) + 10.0, f64::from(top) + 20.0);
    send(&mut world, &tester, move |driver| driver.input().pointer_to(x, y).unwrap()).unwrap();
    // The pointer was in the middle of the screen, over the window, and
    // is moved on it.
    let told = world.heard(&program, |heard| *heard == Heard::Motion(10.0, 20.0));
    assert!(told.contains(&Heard::Enter(160.0, 85.0)), "{told:?}");
    assert_eq!(world.desktop.pointer_at(), (x, y));
    send(&mut world, &tester, |driver| {
        for code in [BTN_LEFT, BTN_RIGHT] {
            for down in [true, false] {
                driver.input().button(u32::from(code), down).unwrap();
            }
        }
        driver.input().scroll(Axis::Vertical, 2).unwrap();
        driver.input().scroll(Axis::Horizontal, -1).unwrap();
    })
    .unwrap();
    let told =
        world.heard(&program, |heard| matches!(heard, Heard::Wheel { horizontal: true, .. }));
    let ours: Vec<&Heard> = told
        .iter()
        .filter(|heard| matches!(heard, Heard::Button { .. } | Heard::Wheel { .. }))
        .collect();
    let button = |code: u16, pressed| Heard::Button { code: u32::from(code), pressed };
    // Up and to the right turn a wheel the positive way, and a window
    // is told of a wheel as it is of a mouse's: down and right are
    // positive.
    assert_eq!(
        ours,
        [
            &button(BTN_LEFT, true),
            &button(BTN_LEFT, false),
            &button(BTN_RIGHT, true),
            &button(BTN_RIGHT, false),
            &Heard::Wheel { horizontal: false, turned: -240 },
            &Heard::Wheel { horizontal: true, turned: -120 },
        ]
    );
}

#[test]
fn a_driver_is_told_of_the_mapped_windows_when_it_binds_and_of_each_change_after() {
    let mut world = World::one_screen();
    let first = world.program();
    world.show(&first, (320, 200), 7);
    let tester = start(&mut world);
    let said = drive(&mut world, &tester, |driver| driver.said());
    let expected = [WindowSaid {
        number: 1,
        app_id: "org.dukovo.window-test".into(),
        title: "window-test".into(),
    }];
    assert_eq!((said.windows.as_slice(), said.active, said.batches), (&expected[..], 1, 1));
    // A second window comes in front and has the keyboard.
    let second = world.program();
    world.show(&second, (200, 120), 8);
    let said = windows_of(&mut world, &tester, 2);
    assert_eq!(said.windows.iter().map(|window| window.number).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(said.active, 2);
    // A title that changes is told again, under the same number.
    world.ask(&first, |client| client.title("Renamed").unwrap());
    let said = drive(&mut world, &tester, |driver| {
        let found = driver.wait_for(PATIENCE, |said| {
            said.windows.iter().find(|window| window.title == "Renamed").map(|window| window.number)
        });
        found.unwrap().expect("the title never changed")
    });
    assert_eq!(said, 1);
    // A window that closes is gone from the list, and the other has the
    // keyboard.
    world.ask(&second, |client| client.close_window().unwrap());
    let said = windows_of(&mut world, &tester, 1);
    assert_eq!((said.windows[0].number, said.active), (1, 1));
}

#[test]
fn a_wheel_turned_by_more_clicks_than_fit_turns_as_far_as_fits_either_way() {
    let (mut world, program, tester) = with_window();
    send(&mut world, &tester, |driver| {
        driver.input().scroll(Axis::Vertical, i32::MIN).unwrap();
        driver.input().scroll(Axis::Vertical, i32::MAX).unwrap();
        driver.input().scroll(Axis::Horizontal, i32::MIN).unwrap();
        driver.input().scroll(Axis::Horizontal, i32::MAX).unwrap();
    })
    .unwrap();
    let told = world.heard(
        &program,
        |heard| matches!(heard, Heard::Wheel { horizontal: true, turned } if *turned > 0),
    );
    let ours: Vec<&Heard> =
        told.iter().filter(|heard| matches!(heard, Heard::Wheel { .. })).collect();
    // A window is told of a wheel as of a mouse's: down and right are
    // positive.
    let most = i32::MAX / 120 * 120;
    assert_eq!(
        ours,
        [
            &Heard::Wheel { horizontal: false, turned: most },
            &Heard::Wheel { horizontal: false, turned: -most },
            &Heard::Wheel { horizontal: true, turned: -most },
            &Heard::Wheel { horizontal: true, turned: most },
        ]
    );
}

#[test]
fn a_key_or_button_no_device_sends_ends_the_connection_as_invalid() {
    let sends: [(&str, Ask); 4] = [
        ("a key above the codes", |driver| driver.input().key(0x1_0000, true).unwrap()),
        ("a key with a state of 2", |driver| driver.input().key_numbered(30, 2).unwrap()),
        ("a button above the codes", |driver| driver.input().button(0x1_0000, true).unwrap()),
        ("a button with a state of 2", |driver| driver.input().button_numbered(272, 2).unwrap()),
    ];
    for (what, send_it) in sends {
        let (mut world, program, tester) = with_window();
        let refused = send(&mut world, &tester, send_it);
        let Err(Error::Refused(why)) = refused else { panic!("{what}: not refused: {refused:?}") };
        assert!(why.contains("evdev"), "{what}: {why}");
        // Nothing of it reached the window: the next key is the first it hears.
        world.tap(KEY_TAB);
        assert_eq!(keys(&mut world, &program, KEY_TAB), [key(KEY_TAB, true), key(KEY_TAB, false)]);
    }
}

#[test]
fn a_scroll_of_an_axis_that_is_neither_ends_the_connection() {
    let (mut world, _program, tester) = with_window();
    let refused = send(&mut world, &tester, |driver| driver.input().scroll_numbered(2, 1).unwrap());
    let Err(Error::Refused(why)) = refused else { panic!("not refused: {refused:?}") };
    assert!(why.contains("vertical"), "{why}");
}

#[test]
fn a_second_driver_is_told_of_the_windows_that_are_there_and_the_first_still_hears() {
    let (mut world, _program, tester) = with_window();
    let other = start(&mut world);
    let said = drive(&mut world, &other, |driver| driver.said());
    assert_eq!(said.windows.len(), 1);
    assert_eq!(said.active, 1);
    // The first driver still hears.
    assert_eq!(windows_of(&mut world, &tester, 1).windows.len(), 1);
}
