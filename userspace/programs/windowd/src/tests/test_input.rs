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
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use display_pattern::pattern;
use dukui_driver::{Driver, Error};
use input::abi::{
    BTN_LEFT, BTN_RIGHT, KEY_A, KEY_B, KEY_D, KEY_F2, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL,
    KEY_LEFTSHIFT, KEY_RIGHT, KEY_TAB,
};
use window_protocols::client::{TreeSaid, WindowSaid, WindowsSaid};
use window_protocols::test_input::Axis;
use window_test::{Client, Heard, PowerState, PowerTold};

use super::desks::{SUPER_CTRL, chord};
use super::{PATIENCE, PERSON, Program, World, middle};
use crate::clients::{Kind, Who};
use crate::keys::Chord;

/// What a test asks the driver to do, in the driver's thread.
type Job = Box<dyn FnOnce(&mut Driver) + Send>;

/// What a test has the driver ask of the test input.
type Ask = fn(&Driver);

/// A test program that drives the desktop: a thread with the driver.
pub(super) struct Tester {
    jobs: Sender<Job>,
}

/// A driver on a connection the desktop took in, started while the
/// desktop runs: binding the global takes turns of both.
pub(super) fn start(world: &mut World) -> Tester {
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
pub(super) fn drive<T: Send + 'static>(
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

/// Has the driver ask for what `send` does while the desktop does nothing: it
/// is there when the desktop turns next, with all that others sent meanwhile.
pub(super) fn sends_meanwhile(tester: &Tester, send: impl FnOnce(&Driver) + Send + 'static) {
    let (sent, was_sent) = mpsc::channel();
    let job = move |driver: &mut Driver| {
        send(driver);
        driver.flush().unwrap();
        sent.send(()).unwrap();
    };
    tester.jobs.send(Box::new(job)).unwrap();
    was_sent.recv_timeout(PATIENCE).unwrap();
}

/// Has the driver do what `send` asks of the test input, and wait for
/// the window server to take it: the result of that.
pub(super) fn send(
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
pub(super) fn with_window() -> (World, Program, Tester) {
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
fn a_test_is_told_how_the_frames_came_since_it_last_asked() {
    let (mut world, program, tester) = with_window();
    let ask = |world: &mut World| drive(world, &tester, |driver| driver.frames().unwrap());
    let first = ask(&mut world);
    assert!(first.drawn > 0 && first.late <= first.drawn, "{first:?}");
    assert!(first.longest > Duration::ZERO);
    world.settle();
    ask(&mut world);
    assert_eq!(ask(&mut world).drawn, 0, "nothing changed");
    world.show(&program, (320, 200), 9);
    world.settle();
    assert!(ask(&mut world).drawn > 0);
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
    assert_eq!(world.desktop.asked(), [Chord::Console(2)]);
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
fn a_private_window_is_in_no_driver_s_list_of_windows() {
    let (mut world, program, tester) = with_window();
    world.ask(&program, |client| {
        let private = window_protocols::title_bar::bar::PRIVATE;
        let kind = window_protocols::title_bar::Kind::Normal;
        client.hint(|object| object.hints(private, kind)).unwrap();
    });
    let said = windows_of(&mut world, &tester, 0);
    assert_eq!(said.active, 0);
}

#[test]
fn a_dialog_of_a_private_window_is_in_no_driver_s_list_of_windows() {
    let (mut world, program, tester) = with_window();
    world.ask(&program, |client| {
        let private = window_protocols::title_bar::bar::PRIVATE;
        let kind = window_protocols::title_bar::Kind::Normal;
        client.hint(|object| object.hints(private, kind)).unwrap();
        client.dialog((200, 100), 30, None, false).unwrap();
    });
    world.settle();
    let said = windows_of(&mut world, &tester, 0);
    assert_eq!(said.active, 0);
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
fn a_power_that_is_neither_zero_nor_one_ends_the_connection() {
    let sends: [Ask; 2] = [
        |driver| driver.input().power_numbered(2, 0).unwrap(),
        |driver| driver.input().power_numbered(0, 2).unwrap(),
    ];
    for send_it in sends {
        let (mut world, _program, tester) = with_window();
        let refused = send(&mut world, &tester, send_it);
        let Err(Error::Refused(why)) = refused else { panic!("not refused: {refused:?}") };
        assert!(why.contains("saving"), "{why}");
    }
}

#[test]
fn the_power_a_test_says_is_what_the_programs_hear() {
    let (mut world, program, tester) = with_window();
    world.ask(&program, |client| client.hear_power().unwrap());
    let saving = PowerState { on_battery: true, saving: true };
    send(&mut world, &tester, move |driver| driver.input().power(saving).unwrap()).unwrap();
    let told = world.ask(&program, |client| client.power_told().unwrap());
    assert_eq!(told.last(), Some(&PowerTold::State(saving)));
}

#[test]
fn two_fingers_scroll_the_window_under_the_pointer_and_lift() {
    let (mut world, program, tester) = with_window();
    let (left, top) = middle((320, 200));
    let (x, y) = (f64::from(left + 10), f64::from(top + 10));
    send(&mut world, &tester, move |driver| driver.input().pointer_to(x, y).unwrap()).unwrap();
    world.heard(&program, |heard| matches!(heard, Heard::Enter(..)));
    world.told(&program);
    send(&mut world, &tester, |driver| {
        for (dx, dy) in [(0.0, 24.0), (-3.0, 6.5), (0.0, 0.0)] {
            driver.input().fingers(dx, dy).unwrap();
        }
    })
    .unwrap();
    assert_eq!(
        world.told(&program),
        [
            Heard::Scroll { horizontal: false, by: 24.0 },
            Heard::Scroll { horizontal: true, by: -3.0 },
            Heard::Scroll { horizontal: false, by: 6.5 },
            Heard::ScrollStop { horizontal: true },
            Heard::ScrollStop { horizontal: false },
        ]
    );
    assert!(world.ask(&program, |client| client.scrolled_by_fingers()));
}

#[test]
fn fingers_that_go_too_far_or_by_no_number_end_the_connection() {
    let sends: [Ask; 4] = [
        |driver| driver.input().fingers(10_001.0, 0.0).unwrap(),
        |driver| driver.input().fingers(0.0, -10_001.0).unwrap(),
        |driver| driver.input().fingers(f64::NAN, 0.0).unwrap(),
        |driver| driver.input().fingers(0.0, f64::INFINITY).unwrap(),
    ];
    for send_it in sends {
        let (mut world, _program, tester) = with_window();
        let refused = send(&mut world, &tester, send_it);
        let Err(Error::Refused(why)) = refused else { panic!("not refused: {refused:?}") };
        assert!(why.contains("fingers"), "{why}");
    }
}

#[test]
fn a_mouse_that_reports_often_is_heard_report_by_report() {
    let (mut world, program, tester) = with_window();
    let (left, top) = middle((320, 200));
    let (x, y) = (f64::from(left + 10), f64::from(top + 10));
    send(&mut world, &tester, move |driver| driver.input().pointer_to(x, y).unwrap()).unwrap();
    world.heard(&program, |heard| matches!(heard, Heard::Enter(..)));
    world.ask(&program, window_test::Client::hear_mouse).unwrap();
    world.told(&program);
    send(&mut world, &tester, |driver| {
        for _ in 0..100 {
            driver.input().mouse(1, 0).unwrap();
        }
    })
    .unwrap();
    let told = world.told(&program);
    let counts = |heard: &Heard| match heard {
        Heard::Mouse { counts, .. } => Some(*counts),
        _ => None,
    };
    assert_eq!(told.iter().filter_map(counts).collect::<Vec<_>>(), [(256, 0); 100]);
}

#[test]
fn a_mouse_that_reports_more_than_a_mouse_can_ends_the_connection() {
    let sends: [Ask; 2] = [
        |driver| driver.input().mouse(32_768, 0).unwrap(),
        |driver| driver.input().mouse(0, i32::MIN).unwrap(),
    ];
    for send_it in sends {
        let (mut world, _program, tester) = with_window();
        let refused = send(&mut world, &tester, send_it);
        let Err(Error::Refused(why)) = refused else { panic!("not refused: {refused:?}") };
        assert!(why.contains("a mouse reports"), "{why}");
    }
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

const SAVE: &str = r#"{"root":1,"focus":2,"nodes":[
    {"id":1,"role":"window","name":"Notes","at":[0,0,320,200],"children":[2]},
    {"id":2,"role":"button","name":"Save","at":[10,20,60,24]}]}"#;

/// The tree the driver is given of the window `number`, and where the
/// window is.
fn tree_of(world: &mut World, tester: &Tester, number: u32) -> Result<Option<TreeSaid>, Error> {
    drive(world, tester, move |driver| driver.tree(number, PATIENCE))
}

/// Has the driver ask for the tree of the window `number`, without
/// running the desktop: where the answer comes.
fn asks_tree(tester: &Tester, number: u32) -> Receiver<Result<Option<TreeSaid>, Error>> {
    let (answer, answered) = mpsc::channel();
    let job = move |driver: &mut Driver| {
        // The test that asked may have failed meanwhile.
        let _ = answer.send(driver.tree(number, PATIENCE));
    };
    tester.jobs.send(Box::new(job)).unwrap();
    answered
}

/// Runs the desktop until `done` says it is, for as long as a program
/// waits for it.
fn turn_until(world: &mut World, done: impl Fn(&World) -> bool) {
    let until = Instant::now() + PATIENCE;
    while !done(world) {
        assert!(Instant::now() < until, "the desktop never got there");
        world.turn();
    }
}

fn nodes(json: &str) -> Vec<serde_json::Value> {
    let tree: serde_json::Value = serde_json::from_str(json).unwrap();
    tree["nodes"].as_array().unwrap().clone()
}

#[test]
fn the_tree_of_a_window_that_described_itself_is_what_its_program_sent() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    // The test is bound: the program is asked for its tree, though no
    // reader listens.
    assert!(world.wants_tree(&program));
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    world.settle();
    windows_of(&mut world, &tester, 1);
    let tree = tree_of(&mut world, &tester, 1).unwrap().expect("no tree");
    let sent: serde_json::Value = serde_json::from_str(SAVE).unwrap();
    let kept: serde_json::Value = serde_json::from_str(&tree.json).unwrap();
    assert_eq!(kept, sent);
    // The window is where the driver puts the pointer to click it.
    let (left, top) = middle((320, 200));
    assert_eq!(tree.at, (i32::try_from(left).unwrap(), i32::try_from(top).unwrap()));
}

#[test]
fn no_program_makes_a_tree_for_a_test_that_wants_none() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    windows_of(&mut world, &tester, 1);
    send(&mut world, &tester, |driver| driver.input().want_trees(false).unwrap()).unwrap();
    assert!(!world.wants_tree(&program));
    assert_eq!(tree_of(&mut world, &tester, 1).unwrap(), None);

    // Another test wants them, as each does until it says so.
    let other = start(&mut world);
    assert!(world.wants_tree(&program));
    send(&mut world, &other, |driver| driver.input().want_trees(false).unwrap()).unwrap();
    assert!(!world.wants_tree(&program));

    // Wanted again, the tree is waited for as after binding.
    send(&mut world, &tester, |driver| driver.input().want_trees(true).unwrap()).unwrap();
    assert!(world.wants_tree(&program));
    let answered = asks_tree(&tester, 1);
    turn_until(&mut world, |world| world.desktop.trees_held() == 1);
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    assert!(wait_for(&mut world, &answered).unwrap().is_some());
}

#[test]
fn a_number_no_window_has_is_answered_with_none() {
    let mut world = World::one_screen();
    let _program = world.describing(7);
    let tester = start(&mut world);
    windows_of(&mut world, &tester, 1);
    assert_eq!(tree_of(&mut world, &tester, 99).unwrap(), None);
}

#[test]
fn a_tree_asked_for_before_its_program_sent_it_is_sent_when_it_comes() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    windows_of(&mut world, &tester, 1);
    // The program was asked for its tree when the test bound, and has
    // sent nothing yet: the request waits for it, as a driver that
    // binds for one look asks at once.
    let answered = asks_tree(&tester, 1);
    turn_until(&mut world, |world| world.desktop.trees_held() == 1);
    for _ in 0..20 {
        world.turn();
    }
    assert!(matches!(answered.try_recv(), Err(TryRecvError::Empty)));
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    let tree = wait_for(&mut world, &answered).unwrap().expect("no tree");
    let sent: serde_json::Value = serde_json::from_str(SAVE).unwrap();
    let kept: serde_json::Value = serde_json::from_str(&tree.json).unwrap();
    assert_eq!(kept, sent);
    assert_eq!(world.desktop.trees_held(), 0);
}

#[test]
fn a_tree_that_was_coming_is_none_once_its_window_goes_or_is_described_no_more() {
    type End = fn(&mut window_test::Client) -> window_test::Outcome;
    let ends: [(&str, End); 2] = [
        ("closed", window_test::Client::close_window),
        ("described no more", window_test::Client::describe_no_more),
    ];
    for (what, end) in ends {
        let mut world = World::one_screen();
        let program = world.describing(7);
        let tester = start(&mut world);
        windows_of(&mut world, &tester, 1);
        let answered = asks_tree(&tester, 1);
        turn_until(&mut world, |world| world.desktop.trees_held() == 1);
        world.ask(&program, move |client| end(client).unwrap());
        assert_eq!(wait_for(&mut world, &answered).unwrap(), None, "{what}");
        assert_eq!(world.desktop.trees_held(), 0, "{what}");
    }
}

/// A menu has its items in the tree before it shows: a click on one would
/// go to what is there still.
#[test]
fn a_tree_waits_for_the_popup_that_its_window_opens() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    windows_of(&mut world, &tester, 1);
    assert!(tree_of(&mut world, &tester, 1).unwrap().is_some());

    let ((placed, is_placed), (draw, drawn)) = (mpsc::channel(), mpsc::channel());
    let opens = move |client: &mut Client| {
        let waits = move || {
            placed.send(()).unwrap();
            drawn.recv().unwrap();
        };
        client.popup_drawn_after((100, 60), (20, 20), 21, false, waits).unwrap();
    };
    program.jobs.send(Box::new(opens)).unwrap();
    wait_for(&mut world, &is_placed);
    let answered = asks_tree(&tester, 1);
    turn_until(&mut world, |world| world.desktop.trees_held() == 1);
    for _ in 0..20 {
        world.turn();
    }
    assert!(matches!(answered.try_recv(), Err(TryRecvError::Empty)));
    draw.send(()).unwrap();
    assert!(wait_for(&mut world, &answered).unwrap().is_some());
    let (left, top) = middle((320, 200));
    world.settle();
    assert_eq!(world.colour(left + 20, top + 20), pattern::colour(21, 0, 0));
}

/// So a look for something in every window does not wait for one behind the
/// others.
#[test]
fn a_window_that_nobody_can_see_has_no_tree_until_its_program_sent_one() {
    let mut world = World::one_screen();
    let program = world.program();
    // From this version on a program is told that nobody can see it.
    world.ask(&program, |client| client.speak_xdg_shell_of(6).unwrap());
    world.show(&program, (320, 200), 7);
    world.ask(&program, |client| client.describe().unwrap());
    chord(&mut world, &SUPER_CTRL, KEY_D);
    let tester = start(&mut world);
    windows_of(&mut world, &tester, 1);
    assert_eq!(tree_of(&mut world, &tester, 1).unwrap(), None);
    // It goes on another desktop too while the answer is awaited.
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    let answered = asks_tree(&tester, 1);
    turn_until(&mut world, |world| world.desktop.trees_held() == 1);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    assert_eq!(wait_for(&mut world, &answered).unwrap(), None);
    // What it sent is there, whether it shows or not.
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    world.settle();
    assert!(tree_of(&mut world, &tester, 1).unwrap().is_some());
}

#[test]
fn a_test_that_gives_up_waiting_for_a_tree_takes_its_request_with_it() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    windows_of(&mut world, &tester, 1);
    let gave_up = drive(&mut world, &tester, |driver| driver.tree(1, Duration::from_millis(100)));
    assert!(matches!(gave_up, Err(Error::Silent)), "{gave_up:?}");
    assert_eq!(world.desktop.trees_held(), 1);
    drop(tester);
    turn_until(&mut world, |world| world.desktop.trees_held() == 0);
    // The tree that comes then is sent to no one.
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    world.settle();
}

#[test]
fn a_tree_that_came_is_sent_at_once_to_a_test_that_binds_after() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let first = start(&mut world);
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    world.settle();
    windows_of(&mut world, &first, 1);
    // The program was asked already, and is not asked again: what came
    // is the tree.
    let second = start(&mut world);
    windows_of(&mut world, &second, 1);
    assert!(tree_of(&mut world, &second, 1).unwrap().is_some());
    assert_eq!(world.desktop.trees_held(), 0);
}

#[test]
fn a_window_that_does_not_describe_itself_has_no_tree() {
    let (mut world, _program, tester) = with_window();
    windows_of(&mut world, &tester, 1);
    assert_eq!(tree_of(&mut world, &tester, 1).unwrap(), None);
}

#[test]
fn an_update_after_the_tree_is_put_into_it() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    world.settle();
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    let more = r#"{"focus":3,"nodes":[
        {"id":1,"role":"window","name":"Notes","at":[0,0,320,200],"children":[2,3]},
        {"id":2,"role":"button","name":"Save as","at":[10,20,60,24]},
        {"id":3,"role":"heading","name":"Today","at":[10,60,100,30]}]}"#;
    world.ask(&program, move |client| client.update(more, None).unwrap());
    world.settle();
    windows_of(&mut world, &tester, 1);
    let tree = tree_of(&mut world, &tester, 1).unwrap().expect("no tree");
    let kept: serde_json::Value = serde_json::from_str(&tree.json).unwrap();
    assert_eq!(kept["focus"], 3);
    let names: Vec<String> =
        nodes(&tree.json).iter().map(|node| node["name"].as_str().unwrap().to_owned()).collect();
    assert_eq!(names, ["Notes", "Save as", "Today"]);
}

#[test]
fn an_update_in_pieces_is_kept_whole() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    world.settle();
    world.ask(&program, |client| client.update_in_pieces(SAVE, 23).unwrap());
    world.settle();
    windows_of(&mut world, &tester, 1);
    let tree = tree_of(&mut world, &tester, 1).unwrap().expect("no tree");
    assert_eq!(nodes(&tree.json).len(), 2);
}

#[test]
fn a_window_that_comes_after_the_test_is_asked_for_its_tree_once_described() {
    let mut world = World::one_screen();
    let tester = start(&mut world);
    let program = world.describing(7);
    assert!(world.wants_tree(&program));
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    world.settle();
    windows_of(&mut world, &tester, 1);
    assert!(tree_of(&mut world, &tester, 1).unwrap().is_some());
}

#[test]
fn a_tree_that_is_more_than_a_socket_holds_comes_whole() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    world.settle();
    let name = "n".repeat(200);
    let ids: Vec<u32> = (2..3002).collect();
    let node = |id: &u32| format!(r#"{{"id":{id},"role":"label","name":"{name}"}}"#);
    let window = format!(
        r#"{{"id":1,"role":"window","name":"Notes","at":[0,0,320,200],"children":{ids:?}}}"#
    );
    // As many updates as it takes, since each file has at most 256 KiB.
    let mut updates = vec![format!(r#"{{"root":1,"nodes":[{window}]}}"#)];
    updates.extend(ids.chunks(1000).map(|ids| {
        let nodes: Vec<String> = ids.iter().map(node).collect();
        format!(r#"{{"nodes":[{}]}}"#, nodes.join(","))
    }));
    for update in updates {
        world.ask(&program, move |client| client.update(&update, None).unwrap());
    }
    world.settle();
    windows_of(&mut world, &tester, 1);
    let tree = tree_of(&mut world, &tester, 1).unwrap().expect("no tree");
    assert_eq!(nodes(&tree.json).len(), 3001);
}

#[test]
fn a_program_is_no_longer_asked_for_its_tree_when_the_last_test_is_gone() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    assert!(world.wants_tree(&program));
    drop(tester);
    // The desktop notices the connection is gone.
    for _ in 0..8 {
        world.turn();
    }
    assert!(!world.wants_tree(&program));
}

#[test]
fn the_driver_finds_a_control_by_role_and_name_and_says_where_it_is() {
    let mut world = World::one_screen();
    let program = world.describing(7);
    let tester = start(&mut world);
    world.settle();
    world.ask(&program, |client| client.update(SAVE, None).unwrap());
    world.settle();
    windows_of(&mut world, &tester, 1);
    let (left, top) = middle((320, 200));
    let said = drive(&mut world, &tester, |driver| {
        let mut out = Vec::new();
        let found = dukui_driver::command::find_lines(driver, "button", "Save");
        out.extend(found.unwrap());
        out
    });
    assert_eq!(said, ["button Save 10 20 60 24"]);
    // Clicking it moves the pointer to its middle on the desktop.
    drive(&mut world, &tester, |driver| {
        let left = dukui_driver::command::Button::Left;
        dukui_driver::command::click_on(driver, left, "button", "Save").unwrap();
    });
    let (x, y) = (f64::from(left) + 40.0, f64::from(top) + 32.0);
    world.settle();
    assert_eq!(world.desktop.pointer_at(), (x, y));
}

#[test]
fn input_a_test_asked_for_lets_the_window_paste_and_copy() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.ask(&program, |client| client.use_clipboard().unwrap());
    let tester = start(&mut world);
    // The program copies with the serial of the key the test typed.
    send(&mut world, &tester, |driver| driver.input().type_text("a").unwrap()).unwrap();
    keys(&mut world, &program, KEY_A);
    world.ask(&program, |client| client.copy("typed for").unwrap());
    let kinds = |heard: &Heard| matches!(heard, Heard::Clipboard(Some(_))).then_some(());
    world.ask(&program, move |client| client.wait(PATIENCE, kinds).unwrap());
    // And pastes it within the second after another key.
    send(&mut world, &tester, |driver| driver.input().type_text("a").unwrap()).unwrap();
    keys(&mut world, &program, KEY_A);
    assert_eq!(world.pastes_as_is(&program).as_deref(), Some("typed for"));
}
