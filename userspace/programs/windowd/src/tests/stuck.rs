// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program that does not answer ([`crate::answers`]): how its windows
//! look, and the box in which the person waits or ends it
//! ([`crate::stuck`]).
//!
//! The test program hears nothing while it has no job, so one that is left
//! alone after a press is a program that is stuck; [`World::pongs`] has it
//! answer.

use std::os::unix::net::UnixStream;

use input::abi::{
    BTN_LEFT, KEY_A, KEY_ENTER, KEY_ESC, KEY_F4, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_RIGHT, KEY_SPACE, KEY_TAB,
};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::{Button, Look};
use window_protocols::shell::state;
use window_test::Heard;

use super::desktopd::{Desktopd, titled};
use super::managed::on;
use super::screens::to_second;
use super::shell_windows::told;
use super::snap::{RIGHT_HALF, arrow, shows_offer};
use super::{PERSON, Program, World, framed, look, middle};
use crate::answers::PATIENCE_NS;
use crate::clients::{Kind, Serves, Who};
use crate::stuck::Stuck;

const SIZE: (u32, u32) = (320, 200);

const SECOND: u64 = 1_000_000_000;

/// The number of the test program's process, as the kernel would say it.
const PROCESS: u64 = 4321;

/// A program that is `kind`, with a process of its own and a window that
/// shows, which has answered so far.
fn shows_as(world: &mut World, kind: Kind) -> Program {
    let (ours, theirs) = UnixStream::pair().unwrap();
    let user = if kind.elevated() { 0 } else { PERSON };
    world.desktop.take_in(ours, Who { user, process: PROCESS, kind }).unwrap();
    let program = Program::on(theirs);
    world.show(&program, SIZE, 7);
    world.pongs(&program);
    program
}

/// Has `ns` pass, a tenth of a second at a time, with the desktop awake.
fn passes(world: &mut World, ns: u64) {
    for _ in 0..ns / (SECOND / 10) {
        world.kernel.borrow_mut().pass(SECOND / 10);
        world.turn();
    }
    world.settle();
}

/// Presses the window's title bar, and waits until its program is stuck.
fn sticks(world: &mut World) {
    let (_, (left, top)) = framed(SIZE);
    world.click(left + 100, top + 15);
    passes(world, PATIENCE_NS + SECOND / 5);
}

/// A desktop whose one window's program does not answer.
fn stuck_as(kind: Kind) -> (World, Program) {
    let mut world = World::one_screen();
    let program = shows_as(&mut world, kind);
    sticks(&mut world);
    (world, program)
}

fn stuck() -> (World, Program) {
    stuck_as(Kind::Own)
}

/// The test program's look while it does not answer.
fn stuck_look() -> Look<'static> {
    Look { title: "window-test (not answering)", ..look(true) }
}

/// Where the box's button that says `words` lies.
fn button(world: &World, words: &str) -> Rectangle<i32, Logical> {
    let reads = world.desktop.stuck_box().expect("no box shows").reads();
    reads.buttons.iter().find(|button| button.words == words).expect("no such button").area
}

fn press(world: &mut World, area: Rectangle<i32, Logical>) {
    let at = area.loc + area.size.downscale(2).to_point();
    world.click(at.x, at.y);
    world.settle();
}

/// The words of the box's button that has the keys.
fn keyed(world: &World) -> String {
    let reads = world.desktop.stuck_box().expect("no box shows").reads();
    reads.buttons.iter().find(|button| button.keyed).unwrap().words.to_owned()
}

/// The programs the person chose to end.
fn ends(world: &mut World) -> Vec<u64> {
    world.desktop.take_ends().iter().map(|program| program.process).collect()
}

#[test]
fn a_window_says_that_its_program_does_not_answer_until_it_does() {
    let mut world = World::one_screen();
    let program = shows_as(&mut world, Kind::Own);
    let (layout, corner) = framed(SIZE);
    let own = middle(SIZE);
    let bright = world.colour(own.0 + 5, own.1 + 5);
    world.click(corner.0 + 100, corner.1 + 15);
    passes(&mut world, PATIENCE_NS - SECOND / 2);
    // For nearly five seconds it is a window like any other.
    world.shows_frame(&layout, corner, &look(true));
    assert_eq!(world.colour(own.0 + 5, own.1 + 5), bright);
    passes(&mut world, SECOND);
    world.shows_frame(&layout, corner, &stuck_look());
    // Its picture is darker by a quarter.
    let dim = world.colour(own.0 + 5, own.1 + 5);
    for (dim, bright) in dim.into_iter().zip(bright) {
        assert!(u32::from(dim).abs_diff(u32::from(bright) * 191 / 255) <= 1, "{dim} {bright}");
    }
    // The answer undoes it at once.
    world.pongs(&program);
    world.shows_frame(&layout, corner, &look(true));
    world.shows_own(&layout, corner, 7);
}

#[test]
fn the_tile_of_a_window_that_is_offered_after_a_snap_says_it_too() {
    let (mut world, program) = stuck();
    let other = world.program();
    world.show(&other, SIZE, 8);
    arrow(&mut world, &other, KEY_LEFT, 9);
    shows_offer(&mut world, RIGHT_HALF, &["window-test (not answering)"], Some(0));
    world.tap(KEY_ESC);
    world.pongs(&program);
    world.chord(KEY_LEFTMETA, KEY_RIGHT);
    world.settle();
    shows_offer(&mut world, ((0, 0), (512, 768)), &["window-test"], Some(0));
}

#[test]
fn a_program_is_asked_once_until_it_answers_and_a_desktop_at_rest_asks_nobody() {
    let mut world = World::one_screen();
    let program = shows_as(&mut world, Kind::Own);
    let now = world.now();
    assert_eq!(world.desktop.due(now), None);
    let (_, (left, top)) = framed(SIZE);
    world.click(left + 100, top + 15);
    world.settle();
    let first = world.desktop.due(world.now()).expect("nobody was asked");
    // Pressed again and again, its time is not put off.
    passes(&mut world, 2 * SECOND);
    world.click(left + 100, top + 15);
    world.settle();
    assert_eq!(world.desktop.due(world.now()), Some(first));
    world.pongs(&program);
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn programs_have_a_moment_more_when_the_window_server_itself_was_held_up() {
    let mut world = World::one_screen();
    let program = shows_as(&mut world, Kind::Own);
    let (layout, corner) = framed(SIZE);
    world.click(corner.0 + 100, corner.1 + 15);
    world.settle();
    // The machine slept for a minute with the question out.
    world.kernel.borrow_mut().pass(60 * SECOND);
    world.turn();
    world.pongs(&program);
    world.shows_frame(&layout, corner, &look(true));
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn every_window_of_the_program_and_no_other_is_told_to_desktopd_as_stuck() {
    let mut world = World::one_screen();
    let stuck = titled(&mut world, "Stuck");
    let fine = titled(&mut world, "Fine");
    let desktopd = Desktopd::on(&mut world);
    let bits = |world: &mut World| {
        let list = desktopd.list(world);
        list.windows.iter().map(|w| (w.title.clone(), w.state & state::STUCK)).collect::<Vec<_>>()
    };
    world.pongs(&stuck);
    world.pongs(&fine);
    // Alt+Tab gives the first window the keyboard, which asks its program.
    world.chord(KEY_LEFTALT, KEY_TAB);
    passes(&mut world, PATIENCE_NS + SECOND / 5);
    // Its title is told as the program gave it: the bit says the rest.
    let told = [("Stuck".to_owned(), state::STUCK), ("Fine".to_owned(), 0)];
    assert_eq!(bits(&mut world), told);
    world.pongs(&stuck);
    assert!(bits(&mut world).iter().all(|(_, bit)| *bit == 0));
}

#[test]
fn a_paused_program_is_said_to_be_paused_and_where_it_goes_on() {
    let mut world = World::one_screen();
    world.desktop.shell_mut().windows.stands_still = Some(|_| true);
    let program = shows_as(&mut world, Kind::Own);
    let desktopd = Desktopd::on(&mut world);
    sticks(&mut world);
    let (layout, (left, top)) = framed(SIZE);
    world.shows_frame(&layout, (left, top), &Look { title: "window-test (paused)", ..look(true) });
    let (x, y) = on(&layout, Button::Close);
    world.click(left + x, top + y);
    world.settle();
    let reads = world.desktop.stuck_box().expect("no box shows").reads();
    assert_eq!(reads.title, "window-test is paused");
    assert!(reads.what.starts_with("Go on has it run again."), "{}", reads.what);
    let words: Vec<_> = reads.buttons.iter().map(|button| button.words).collect();
    assert_eq!(words, ["Wait", "Go on", "End it"]);
    let paused = state::STUCK | state::PAUSED;
    assert_eq!(desktopd.list(&mut world).windows[0].state & paused, paused);
    world.pongs(&program);
    assert!(world.desktop.stuck_box().is_none());
}

#[test]
fn a_close_of_a_stuck_window_shows_the_box_over_its_middle_and_asks_the_program_nothing() {
    let (mut world, program) = stuck();
    let (layout, (left, top)) = framed(SIZE);
    let (x, y) = on(&layout, Button::Close);
    world.click(left + x, top + y);
    world.settle();
    let sheet = world.desktop.stuck_box().expect("no box shows");
    let reads = sheet.reads();
    assert_eq!(reads.title, "window-test is not answering");
    assert_eq!(reads.what, "You can wait, or end it. Unsaved work in it is lost.");
    let words: Vec<_> = reads.buttons.iter().map(|button| button.words).collect();
    assert_eq!(words, ["Wait", "End it"]);
    let area = sheet.area();
    assert_eq!(area.size.w, 418);
    let center = |area: Rectangle<i32, Logical>| area.loc + area.size.downscale(2).to_point();
    let frame = Rectangle::new((left, top).into(), (layout.frame.w, layout.frame.h).into());
    let apart: Point<i32, Logical> = center(area) - center(frame);
    assert!(apart.x.abs() <= 1 && apart.y.abs() <= 1, "{apart:?}");
    // It counts, once a second.
    let first = sheet.says_since().to_owned();
    assert_eq!(first, "It has not answered for 5 seconds.");
    passes(&mut world, 7 * SECOND);
    let since = world.desktop.stuck_box().unwrap().says_since();
    assert_eq!(since, "It has not answered for 12 seconds.");
    // Waiting takes the box away and leaves the window.
    let wait = button(&world, "Wait");
    press(&mut world, wait);
    assert!(world.desktop.stuck_box().is_none());
    assert!(ends(&mut world).is_empty());
    assert!(!told(&mut world, &program).contains(&Heard::Close));
}

#[test]
fn a_program_that_answers_while_the_box_shows_is_asked_to_close_as_any_other() {
    let (mut world, program) = stuck();
    world.chord(KEY_LEFTALT, KEY_F4);
    assert!(world.desktop.stuck_box().is_some());
    world.pongs(&program);
    assert!(world.desktop.stuck_box().is_none());
    assert!(told(&mut world, &program).contains(&Heard::Close));
    assert!(ends(&mut world).is_empty());
}

#[test]
fn the_keys_choose_in_the_box_and_wait_is_what_they_choose_first() {
    let (mut world, _program) = stuck();
    for code in [KEY_ENTER, KEY_ESC, KEY_SPACE] {
        world.chord(KEY_LEFTALT, KEY_F4);
        assert_eq!(keyed(&world), "Wait");
        world.tap(code);
        assert!(world.desktop.stuck_box().is_none(), "{code}");
        assert!(ends(&mut world).is_empty());
    }
    world.chord(KEY_LEFTALT, KEY_F4);
    for (code, on) in
        [(KEY_TAB, "End it"), (KEY_TAB, "Wait"), (KEY_RIGHT, "End it"), (KEY_LEFT, "Wait")]
    {
        world.tap(code);
        assert_eq!(keyed(&world), on);
    }
    world.chord(KEY_LEFTSHIFT, KEY_TAB);
    assert_eq!(keyed(&world), "End it");
    // A key that means nothing here does nothing.
    world.tap(KEY_A);
    assert_eq!(keyed(&world), "End it");
    // Esc is Wait, whatever has the keys.
    world.tap(KEY_ESC);
    assert!(ends(&mut world).is_empty());
    world.chord(KEY_LEFTALT, KEY_F4);
    world.tap(KEY_TAB);
    world.tap(KEY_ENTER);
    assert!(world.desktop.stuck_box().is_none());
    assert_eq!(ends(&mut world), [PROCESS]);
}

#[test]
fn a_press_beside_the_box_answers_nothing() {
    let (mut world, _program) = stuck();
    world.chord(KEY_LEFTALT, KEY_F4);
    for _ in 0..3 {
        world.click(20, 20);
    }
    assert!(world.desktop.stuck_box().is_some());
    assert!(ends(&mut world).is_empty());
    let end = button(&world, "End it");
    press(&mut world, end);
    assert_eq!(ends(&mut world), [PROCESS]);
}

#[test]
fn the_box_of_an_administrator_s_window_has_wait_alone() {
    let (mut world, _program) = stuck_as(Kind::Elevated);
    world.chord(KEY_LEFTALT, KEY_F4);
    let reads = world.desktop.stuck_box().unwrap().reads();
    assert_eq!(reads.what, "It runs as administrator. End it from a terminal.");
    assert_eq!(reads.buttons.len(), 1);
    // The one button keeps the keys, and nothing here ends the program.
    for code in [KEY_TAB, KEY_RIGHT, KEY_LEFT, KEY_ENTER] {
        world.tap(code);
    }
    assert!(world.desktop.stuck_box().is_none());
    assert!(ends(&mut world).is_empty());
}

#[test]
fn the_box_goes_with_its_window_and_when_the_screen_locks() {
    let (mut world, program) = stuck();
    world.chord(KEY_LEFTALT, KEY_F4);
    let now = world.now();
    world.desktop.lock(true, now);
    world.desktop.lock(false, now);
    world.settle();
    assert!(world.desktop.stuck_box().is_none());
    world.chord(KEY_LEFTALT, KEY_F4);
    assert!(world.desktop.stuck_box().is_some());
    program.ends(&mut world);
    assert!(world.desktop.stuck_box().is_none());
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn the_box_lies_over_its_window_wherever_other_screens_leave_that() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    to_second(&mut world);
    let program = shows_as(&mut world, Kind::Own);
    let window = world.desktop.shell_mut().windows.opened()[0].window.clone();
    let frame =
        |world: &mut World| world.desktop.shell_mut().windows.framed(&window).unwrap().frame();
    // It is asked to close, and answers nothing.
    world.chord(KEY_LEFTALT, KEY_F4);
    passes(&mut world, PATIENCE_NS + SECOND / 5);
    world.chord(KEY_LEFTALT, KEY_F4);
    assert!(world.desktop.stuck_box().unwrap().area().loc.x >= 1024);
    for (screen, on_first) in [(None, true), (Some((800, 600)), false)] {
        world.kernel.borrow_mut().found(1, screen);
        world.settle();
        let center = |area: Rectangle<i32, Logical>| area.loc + area.size.downscale(2).to_point();
        let lies = frame(&mut world);
        assert_eq!(center(lies).x < 1024, on_first);
        let apart = center(world.desktop.stuck_box().expect("no box shows").area()) - center(lies);
        assert!(apart.x.abs() <= 1 && apart.y.abs() <= 1, "{on_first} {apart:?}");
    }
    world.tap(KEY_ENTER);
    assert!(world.desktop.stuck_box().is_none());
    drop(program);
}

#[test]
fn a_program_of_the_desktop_s_own_is_known_by_who_it_serves() {
    let mut world = World::one_screen();
    let (ours, theirs) = UnixStream::pair().unwrap();
    let who = Who { user: PERSON, process: PROCESS, kind: Kind::Own };
    world.desktop.take_in_started(ours, who, Serves::Reader).unwrap();
    let reader = Program::on(theirs);
    world.show(&reader, SIZE, 7);
    world.pongs(&reader);
    sticks(&mut world);
    let (layout, corner) = framed(SIZE);
    world.shows_frame(&layout, corner, &stuck_look());
    world.chord(KEY_LEFTALT, KEY_F4);
    assert!(world.desktop.stuck_box().is_some());
    world.tap(KEY_TAB);
    world.tap(KEY_ENTER);
    let part = Stuck { process: PROCESS, user: PERSON, desktop: true };
    assert_eq!(world.desktop.take_ends(), [part]);
}

/// The programs the person chose to have go on.
fn go_ons(world: &mut World) -> Vec<u64> {
    world.desktop.take_go_ons().iter().map(|program| program.process).collect()
}

#[test]
fn go_on_is_chosen_by_a_press_or_by_the_keys_and_leaves_the_window() {
    let mut world = World::one_screen();
    world.desktop.shell_mut().windows.stands_still = Some(|_| true);
    let program = shows_as(&mut world, Kind::Own);
    sticks(&mut world);
    // Nothing but the person's own press has it go on.
    world.chord(KEY_LEFTALT, KEY_F4);
    assert!(go_ons(&mut world).is_empty());
    let button = button(&world, "Go on");
    press(&mut world, button);
    assert!(world.desktop.stuck_box().is_none());
    assert_eq!(go_ons(&mut world), [PROCESS]);
    assert!(ends(&mut world).is_empty());
    world.chord(KEY_LEFTALT, KEY_F4);
    world.tap(KEY_TAB);
    assert_eq!(keyed(&world), "Go on");
    world.tap(KEY_ENTER);
    assert_eq!(go_ons(&mut world), [PROCESS]);
    world.chord(KEY_LEFTALT, KEY_F4);
    world.tap(KEY_RIGHT);
    world.tap(KEY_RIGHT);
    assert_eq!(keyed(&world), "End it");
    world.tap(KEY_SPACE);
    assert_eq!(ends(&mut world), [PROCESS]);
    assert!(go_ons(&mut world).is_empty());
    // Go on was no close of the window.
    assert!(!told(&mut world, &program).contains(&Heard::Close));
}

#[test]
fn a_paused_administrator_s_window_is_not_offered_go_on() {
    let mut world = World::one_screen();
    world.desktop.shell_mut().windows.stands_still = Some(|_| true);
    let _program = shows_as(&mut world, Kind::Elevated);
    sticks(&mut world);
    world.chord(KEY_LEFTALT, KEY_F4);
    let reads = world.desktop.stuck_box().expect("no box shows").reads();
    assert_eq!(reads.buttons.len(), 1);
}

#[test]
fn a_program_that_was_not_ended_is_said_in_a_notice() {
    let (mut world, _program) = stuck();
    let before = world.colour(1000, 40);
    let now = world.now();
    world.desktop.not_ended(now, PROCESS, "it is not of this session");
    world.settle();
    assert_ne!(world.colour(1000, 40), before);
    world.button(BTN_LEFT, false);
}

/// A paused program reads nothing. The pointer over its window filled its
/// connection within seconds, and it was gone when it went on.
#[test]
fn a_program_that_stands_still_outlives_the_pointer_and_hears_where_it_is_at_last() {
    let mut world = World::one_screen();
    let program = shows_as(&mut world, Kind::Own);
    let (x, y) = middle(SIZE);
    let (x, y) = (x as i32, y as i32);
    for at in 0..6000 {
        world.point(x + 10 + at % 50, y + 10 + at / 50 % 50);
    }
    world.settle();
    let mut heard = told(&mut world, &program);
    world.settle();
    heard.extend(told(&mut world, &program));
    let moves = heard.iter().filter(|heard| matches!(heard, Heard::Motion(..))).count();
    assert!(moves < 1000, "{moves}");
    let last = |heard: &[Heard]| match heard.last() {
        Some(Heard::Motion(x, y)) => (x.floor(), y.floor()),
        other => panic!("{other:?}"),
    };
    // Once it answers it hears of the place where the pointer rests, and of
    // each move again.
    assert_eq!(last(&heard), (59.0, 29.0));
    world.point(x + 20, y + 20);
    assert_eq!(last(&told(&mut world, &program)), (20.0, 20.0));
}
