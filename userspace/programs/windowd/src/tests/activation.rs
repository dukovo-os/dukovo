// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tokens by which programs bring their windows forward (ADR 1040):
//! one made in answer to the person's input gives its window the
//! keyboard, and every other shows its window behind theirs.

use input::abi::{KEY_F4, KEY_LEFTALT, KEY_LEFTSHIFT, KEY_TAB};
use window_protocols::client::ShellTold;
use window_test::{Heard, Open};

use super::desktopd::Desktopd;
use super::typed::program;
use super::who::{app, quiet_app};
use super::*;
use crate::clipboard::input::PASTE_WINDOW;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 160);

impl World {
    /// Taps a key into the window of `program`, which has the keyboard,
    /// and has the program make a token that answers to it.
    pub(super) fn token_of_a_key(&mut self, program: &Program) -> String {
        self.tap(KEY_LEFTSHIFT);
        self.ask(program, |client| {
            let let_go = |heard: &Heard| matches!(heard, Heard::Key { pressed: false, .. });
            client.wait(PATIENCE, |heard| let_go(heard).then_some(())).unwrap();
            client.token(client.input_serial()).unwrap()
        })
    }

    /// `program` asks for its window to come forward, by `token`.
    pub(super) fn comes_forward(&mut self, program: &Program, token: String) {
        self.ask(program, move |client| client.come_forward(&token).unwrap());
        self.settle();
    }

    /// `program` opens a window of `seed` that names `token` before it
    /// first shows.
    pub(super) fn opens_with(&mut self, program: &Program, token: String, seed: u32) {
        self.ask(program, move |client| {
            client.open(Open::default()).unwrap();
            client.come_forward(&token).unwrap();
        });
        self.show(program, SIZE, seed);
        self.settle();
    }

    /// Whether the window of `program` is the one the person works in.
    pub(super) fn works_in(&mut self, program: &Program) -> bool {
        self.settle();
        self.ask(program, |client| {
            client.caught_up().unwrap();
            client.active()
        })
    }

    /// Whether the first of two windows shows in front of the second,
    /// which came up a step down and to the right of it.
    fn first_in_front(&mut self, seed: u32) -> bool {
        let (left, top) = middle(SIZE);
        self.settle();
        self.colour(left + 100, top + 100) == pattern::colour(seed, 100, 100)
    }
}

/// Two programs' windows, of the seeds 1 and 2, the second in front with
/// the keyboard.
fn two(world: &mut World) -> (Program, Program) {
    let (back, front) = (world.program(), world.program());
    world.show(&back, SIZE, 1);
    world.show(&front, SIZE, 2);
    assert!(world.works_in(&front) && !world.first_in_front(1));
    (back, front)
}

#[test]
fn a_token_that_answers_a_key_brings_another_program_s_window_forward() {
    let mut world = World::one_screen();
    let (back, front) = two(&mut world);
    let token = world.token_of_a_key(&front);
    world.comes_forward(&back, token);
    assert!(world.works_in(&back) && !world.works_in(&front));
    assert!(world.first_in_front(1));
    world.types_into(&back);
}

#[test]
fn a_token_that_answers_no_input_brings_its_window_up_behind_the_active_one() {
    let mut world = World::one_screen();
    let lowest = world.program();
    world.show(&lowest, SIZE, 5);
    let (_between, front) = two(&mut world);
    let token = world.ask(&lowest, |client| client.token(None).unwrap());
    world.comes_forward(&lowest, token);
    assert!(world.works_in(&front) && !world.works_in(&lowest));
    // Next behind: with the window in front gone, it has the keyboard.
    drop(front);
    world.settle();
    assert!(world.works_in(&lowest));
}

#[test]
fn a_token_with_an_event_of_long_ago_or_of_another_program_brings_nothing_forward() {
    let mut world = World::one_screen();
    let (back, front) = two(&mut world);
    // The key was sent to the program in front, and no other may name it.
    world.token_of_a_key(&front);
    let serial = world.ask(&front, |client| client.input_serial());
    let token = world.ask(&back, move |client| client.token(serial).unwrap());
    world.comes_forward(&back, token);
    assert!(world.works_in(&front));
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(50));
    let token = world.ask(&front, move |client| client.token(serial).unwrap());
    world.comes_forward(&back, token);
    assert!(world.works_in(&front) && !world.first_in_front(1));
}

#[test]
fn a_token_is_good_once() {
    let mut world = World::one_screen();
    let (back, front) = two(&mut world);
    let token = world.token_of_a_key(&front);
    world.comes_forward(&back, token.clone());
    let answer = world.token_of_a_key(&back);
    world.comes_forward(&front, answer);
    assert!(world.works_in(&front));
    world.comes_forward(&back, token);
    assert!(world.works_in(&front) && !world.first_in_front(1));
}

#[test]
fn a_token_made_before_the_person_went_to_a_third_program_leaves_the_keyboard_there() {
    let mut world = World::one_screen();
    let (back, front) = two(&mut world);
    let token = world.token_of_a_key(&front);
    let third = world.program();
    world.show(&third, SIZE, 3);
    world.types_into(&third);
    world.comes_forward(&back, token);
    assert!(world.works_in(&third) && !world.works_in(&back));
    // A key in the program that made the token is no reason: the person
    // works on while the other program starts.
    let token = world.token_of_a_key(&third);
    world.types_into(&third);
    world.comes_forward(&back, token);
    assert!(world.works_in(&back));
}

#[test]
fn a_window_that_comes_after_the_person_went_to_another_leaves_the_keyboard_there() {
    let mut world = World::one_screen();
    let (back, front) = two(&mut world);
    // A key in the front window has its program open one a moment later. The
    // person has gone to the other window meanwhile, with the list of windows.
    world.types_into(&front);
    let serial = world.ask(&front, |client| client.input_serial());
    world.chord(KEY_LEFTALT, KEY_TAB);
    assert!(world.works_in(&back));
    let token = world.ask(&front, move |client| client.token(serial).unwrap());
    world.opens_with(&front, token, 3);
    assert!(world.works_in(&back) && !world.works_in(&front));
}

#[test]
fn a_new_window_first_shows_where_the_token_it_names_brings_it() {
    let mut world = World::one_screen();
    let front = world.program();
    world.show(&front, SIZE, 1);
    let unasked = world.program();
    let token = world.ask(&unasked, |client| client.token(None).unwrap());
    world.opens_with(&unasked, token, 2);
    assert!(world.works_in(&front) && !world.works_in(&unasked));
    assert!(world.first_in_front(1));
    let asked = world.program();
    let token = world.token_of_a_key(&front);
    world.opens_with(&asked, token, 3);
    assert!(world.works_in(&asked) && !world.works_in(&front));
}

#[test]
fn a_quiet_app_the_person_asks_for_opens_its_first_window_in_front() {
    let mut world = World::one_screen();
    let front = world.program();
    world.show(&front, SIZE, 1);
    let quiet = world.program_as(quiet_app("org.example.notes"));
    let token = world.token_of_a_key(&front);
    world.opens_with(&quiet, token, 2);
    assert!(world.works_in(&quiet) && !world.works_in(&front));
}

#[test]
fn a_window_slow_to_show_comes_up_behind_the_program_the_person_went_to() {
    let mut world = World::one_screen();
    let front = world.program();
    world.show(&front, SIZE, 1);
    let slow = world.program();
    let token = world.token_of_a_key(&front);
    world.ask(&slow, move |client| {
        client.open(Open::default()).unwrap();
        client.come_forward(&token).unwrap();
    });
    let third = world.program();
    world.show(&third, SIZE, 3);
    world.types_into(&third);
    world.show(&slow, SIZE, 2);
    assert!(world.works_in(&third) && !world.works_in(&slow));
}

#[test]
fn a_minimized_window_shows_again_behind_the_active_one_when_nobody_asked() {
    let mut world = World::one_screen();
    let (back, front) = two(&mut world);
    world.ask(&back, |client| client.minimize().unwrap());
    world.settle();
    let token = world.ask(&back, |client| client.token(None).unwrap());
    world.comes_forward(&back, token);
    assert!(world.works_in(&front));
    let (left, top) = middle(SIZE);
    assert_eq!(world.colour(left + 2, top + 2), pattern::colour(1, 2, 2));
}

#[test]
fn a_token_answers_an_act_that_reaches_its_program_as_no_input() {
    let mut world = World::one_screen();
    let (back, front) = two(&mut world);
    let made_up = world.ask(&front, |client| client.token(Some(0)).unwrap());
    world.comes_forward(&back, made_up);
    assert!(world.works_in(&front));
    // The person closes the window: what the program asks them comes
    // forward, and what it opens of itself does not.
    world.chord(KEY_LEFTALT, KEY_F4);
    world.ask(&front, |client| {
        client.wait(PATIENCE, |heard| (*heard == Heard::Close).then_some(())).unwrap();
    });
    let unasked = world.ask(&front, |client| client.token(None).unwrap());
    world.comes_forward(&back, unasked);
    assert!(world.works_in(&front));
    let asked = world.ask(&front, |client| client.token(Some(0)).unwrap());
    world.comes_forward(&back, asked);
    assert!(world.works_in(&back));
}

#[test]
fn a_program_with_many_tokens_loses_its_oldest() {
    let mut world = World::one_screen();
    let (back, front) = two(&mut world);
    let first = world.token_of_a_key(&front);
    let last = world.ask(&front, |client| {
        let serial = client.input_serial();
        (0..16).map(|_| client.token(serial).unwrap()).last().unwrap()
    });
    world.comes_forward(&back, first);
    assert!(world.works_in(&front));
    world.comes_forward(&back, last);
    assert!(world.works_in(&back));
}

const DRAW: &str = "org.example.draw";
const NOTES: &str = "org.example.notes";

/// Draw at work, with another app's window behind its own, and a desktopd.
fn at_work() -> (World, Desktopd, [Program; 2]) {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let other = world.program_as(app("org.example.other"));
    let draw = world.program_as(app(DRAW));
    world.show(&other, SIZE, 1);
    world.show(&draw, SIZE, 2);
    desktopd.told(&mut world);
    (world, desktopd, [draw, other])
}

/// Whether Notes opens for a press, which desktopd is about to start for
/// Draw by `press`, and the token that Notes is given.
fn asked_for_draw(world: &mut World, desktopd: &Desktopd, press: &str) -> (bool, String) {
    desktopd.shell.open_for(7, "org.example.notes/main", DRAW, press).unwrap();
    let told = desktopd.told(world);
    match &told[..] {
        [ShellTold::OpensFor { token: 7, pressed, activation }] => (*pressed, activation.clone()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn what_an_app_has_opened_by_a_press_in_it_comes_in_front() {
    let (mut world, desktopd, [draw, _other]) = at_work();
    let press = world.token_of_a_key(&draw);
    let (pressed, token) = asked_for_draw(&mut world, &desktopd, &press);
    assert!(pressed && token != press);
    let notes = world.program_as(app(NOTES));
    world.opens_with(&notes, token, 3);
    assert!(world.works_in(&notes) && !world.works_in(&draw));
    world.types_into(&notes);
}

#[test]
fn a_quiet_app_whose_window_only_came_up_behind_still_opens_the_next_one_behind() {
    let (mut world, _desktopd, [draw, _other]) = at_work();
    let notes = world.program_as(quiet_app(NOTES));
    world.show(&notes, SIZE, 3);
    let of_nothing = world.ask(&notes, |client| client.token(None).unwrap());
    world.comes_forward(&notes, of_nothing);
    assert!(world.works_in(&draw) && !world.works_in(&notes));
    world.ask(&notes, |client| client.open(Open::default()).unwrap());
    world.show(&notes, SIZE, 4);
    assert!(world.works_in(&draw) && !world.works_in(&notes));
}

#[test]
fn what_an_app_has_opened_without_a_fresh_press_of_its_own_opens_behind() {
    let (mut world, desktopd, [draw, other]) = at_work();
    let used = world.token_of_a_key(&draw);
    assert!(asked_for_draw(&mut world, &desktopd, &used).0);
    let of_nothing = world.ask(&draw, |client| client.token(None).unwrap());
    // The other app may have been given it by a press in its own window.
    let of_another = {
        let answer = world.token_of_a_key(&draw);
        world.comes_forward(&other, answer);
        let token = world.token_of_a_key(&other);
        let answer = world.token_of_a_key(&other);
        world.comes_forward(&draw, answer);
        token
    };
    world.tap(KEY_LEFTSHIFT);
    let old = world.ask(&draw, |client| client.input_serial());
    std::thread::sleep(PASTE_WINDOW + Duration::from_millis(50));
    let old = world.ask(&draw, move |client| client.token(old).unwrap());
    let presses = [
        ("none", String::new()),
        ("made up", "press".to_owned()),
        ("of no press", of_nothing),
        ("used", used),
        ("of another app", of_another),
        ("old", old),
    ];
    let mut opened = Vec::new();
    for (index, (what, press)) in presses.into_iter().enumerate() {
        let (pressed, token) = asked_for_draw(&mut world, &desktopd, &press);
        assert!(!pressed, "{what}");
        let notes = world.program_as(app(NOTES));
        // It names the token it was given, or keeps that to itself.
        if index % 2 == 0 {
            world.opens_with(&notes, token, 3);
        } else {
            world.show(&notes, SIZE, 3);
        }
        assert!(world.works_in(&draw) && !world.works_in(&notes), "{what}");
        opened.push(notes);
    }
}

#[test]
fn a_program_outside_a_sandbox_brings_nothing_forward_by_the_press_of_an_app() {
    let (mut world, desktopd, [draw, _other]) = at_work();
    let press = world.token_of_a_key(&draw);
    desktopd.shell.open_for(8, "org.example.notes/main", "", &press).unwrap();
    let told = desktopd.told(&mut world);
    assert!(
        matches!(&told[..], [ShellTold::OpensFor { token: 8, pressed: false, .. }]),
        "{told:?}"
    );
}

#[test]
fn what_desktopd_starts_of_the_system_s_is_its_launcher_s_by_the_token_and_nobody_else_is() {
    let (mut world, desktopd, _programs) = at_work();
    // How many windows are Help's, and how many no launcher's.
    let whose = |world: &mut World| {
        let list = desktopd.list(world);
        let of = |id| list.windows.iter().filter(|window| window.launcher.as_deref() == id).count();
        (of(Some("help")), of(None))
    };
    desktopd.shell.open_for(8, "help", "", "").unwrap();
    let told = desktopd.told(&mut world);
    let [ShellTold::OpensFor { token: 8, activation, .. }] = &told[..] else { panic!("{told:?}") };
    // Whoever makes one up or comes late with it is a program as any.
    let [made_up, help, late] = [41, 42, 43].map(|process| program(&mut world, process, Kind::Own));
    world.opens_with(&made_up, "help".to_owned(), 3);
    assert_eq!(whose(&mut world), (0, 1));
    world.opens_with(&help, activation.clone(), 4);
    world.opens_with(&late, activation.clone(), 5);
    assert_eq!(whose(&mut world), (1, 2));
}
