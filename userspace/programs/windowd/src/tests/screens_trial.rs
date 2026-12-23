// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The trial of a change of the screens (windowd.json(5), SCREENS): what is
//! tried, how it is kept and how it goes back.

use input::abi::{
    BTN_LEFT, KEY_A, KEY_ENTER, KEY_ESC, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
    KEY_R, KEY_TAB,
};
use window_frame::consent::Spot;
use window_test::Screen;

use super::laid::settings;
use super::screens::set;
use super::{Program, World};
use crate::settings::OwnScreens;

const SECOND: u64 = 1_000_000_000;

/// How programs are told a turn of 90 degrees.
const QUARTER: u32 = 3;

const TURNED: &str = r#"{"screens": {"virtio0/0": {"turn": 90}}}"#;

/// Two screens, with a program that hears of them.
fn two() -> (World, Program) {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = world.program();
    world.settle();
    (world, program)
}

/// The watched file comes to say `text`.
fn changes(world: &mut World, text: &str) {
    let now = world.now();
    world.desktop.set_changed(&settings(text), OwnScreens::default(), now).unwrap();
    world.settle();
}

fn pass(world: &mut World, ns: u64) {
    world.kernel.borrow_mut().pass(ns);
    world.settle();
}

/// The screens, by their names.
fn screens(world: &mut World, program: &Program) -> Vec<Screen> {
    let mut screens = world.ask(program, |client| {
        client.caught_up().unwrap();
        client.screens()
    });
    screens.sort_by(|one, other| one.name.cmp(&other.name));
    screens
}

/// How far the first screen is turned.
fn turned(world: &mut World, program: &Program) -> u32 {
    screens(world, program)[0].turned
}

/// The words of the card that shows, if one does.
fn card(world: &mut World) -> Vec<String> {
    let reads = world.desktop.cards().reads();
    reads.into_iter().flat_map(|reads| reads.pieces).map(|piece| piece.words).collect()
}

fn says(seconds: u32) -> [String; 4] {
    [
        "Keep these screens?".to_owned(),
        format!("They go back in {seconds} seconds."),
        "Keep them".to_owned(),
        "Put them back".to_owned(),
    ]
}

/// Holds `modifiers` and taps `code`.
fn taps(world: &mut World, modifiers: &[u16], code: u16) {
    for &modifier in modifiers {
        world.key(modifier, true);
    }
    world.key(code, true);
    world.key(code, false);
    for &modifier in modifiers {
        world.key(modifier, false);
    }
    world.settle();
}

#[test]
fn what_the_files_hold_at_the_start_is_not_tried() {
    let (mut world, program) = two();
    set(&mut world, TURNED);
    assert_eq!(card(&mut world), Vec::<String>::new());
    pass(&mut world, 20 * SECOND);
    assert_eq!(turned(&mut world, &program), QUARTER);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn a_change_that_nobody_keeps_goes_back_after_fifteen_seconds() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    assert_eq!(card(&mut world), says(15));
    assert_eq!(turned(&mut world, &program), QUARTER);
    pass(&mut world, 9 * SECOND);
    assert_eq!(card(&mut world), says(6));
    pass(&mut world, 7 * SECOND);
    assert_eq!(card(&mut world), Vec::<String>::new());
    assert_eq!(turned(&mut world, &program), 0);
    assert_eq!(world.desktop.screens_put_back(), Some(OwnScreens::default()));
    assert_eq!(world.desktop.screens_put_back(), None, "once");
}

#[test]
fn a_change_of_a_scale_or_of_a_layout_is_not_tried() {
    let (mut world, _program) = two();
    changes(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    assert_eq!(card(&mut world), Vec::<String>::new());
    let layout = r#"{"screens": {"virtio0/0": {"scale": 2}},
        "layouts": [{"screens": {"virtio0/0": [800, 0], "virtio0/1": [0, 0]}}]}"#;
    changes(&mut world, layout);
    assert_eq!(card(&mut world), Vec::<String>::new());
    pass(&mut world, 20 * SECOND);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn the_card_shows_on_every_screen_that_is_in_use() {
    let (mut world, _program) = two();
    changes(&mut world, TURNED);
    assert_eq!(world.desktop.cards().over_elsewhere().count(), 1);
}

#[test]
fn one_press_of_keep_them_keeps_the_change_and_the_countdown_does_not_hold_the_card_again() {
    let mut world = World::one_screen();
    let program = world.program();
    changes(&mut world, TURNED);
    // The turned screen is 768 across: the pointer's device spans it.
    let at = world.desktop.cards().middle_of(Spot::Button(0)).to_i32_floor();
    let go = |world: &mut World, x: i32, y: i32| {
        let now = world.now();
        let (x, y) = ((f64::from(x) + 0.5) / 767.0, (f64::from(y) + 0.5) / 1023.0);
        world.desktop.pointed(now, Some(x), Some(y));
    };
    go(&mut world, 0, 0);
    go(&mut world, at.x, at.y);
    pass(&mut world, SECOND);
    pass(&mut world, SECOND);
    assert_eq!(card(&mut world), says(13));
    world.button(BTN_LEFT, true);
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(card(&mut world), Vec::<String>::new());
    pass(&mut world, 20 * SECOND);
    assert_eq!(turned(&mut world, &program), QUARTER);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn the_keyboard_keeps_it_only_once_it_was_sent_to_the_card() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    pass(&mut world, SECOND);
    // A key pressed by chance is a window's.
    taps(&mut world, &[], KEY_ENTER);
    assert_eq!(card(&mut world)[0], "Keep these screens?");
    taps(&mut world, &[KEY_LEFTMETA], KEY_A);
    // The keyboard starts on the button that says no.
    taps(&mut world, &[KEY_LEFTSHIFT], KEY_TAB);
    pass(&mut world, SECOND);
    taps(&mut world, &[], KEY_ENTER);
    assert_eq!(card(&mut world), Vec::<String>::new());
    assert_eq!(turned(&mut world, &program), QUARTER);
}

#[test]
fn escape_and_put_them_back_undo_at_once() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    taps(&mut world, &[], KEY_ESC);
    assert_eq!(card(&mut world), Vec::<String>::new());
    assert_eq!(turned(&mut world, &program), 0);
    changes(&mut world, TURNED);
    taps(&mut world, &[KEY_LEFTMETA], KEY_A);
    pass(&mut world, SECOND);
    // The keyboard is on the button that puts them back.
    taps(&mut world, &[], KEY_ENTER);
    assert_eq!(turned(&mut world, &program), 0);
}

#[test]
fn a_second_change_starts_the_time_again_and_the_first_state_is_what_comes_back() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    pass(&mut world, 10 * SECOND);
    changes(&mut world, r#"{"screens": {"virtio0/0": {"turn": 180, "scale": 2}}}"#);
    assert_eq!(card(&mut world), says(15));
    pass(&mut world, 10 * SECOND);
    assert_eq!(turned(&mut world, &program), 2);
    pass(&mut world, 6 * SECOND);
    let first = &screens(&mut world, &program)[0];
    assert_eq!((first.turned, first.scale), (0, 1));
}

#[test]
fn going_back_to_the_first_state_by_hand_ends_the_trial() {
    let (mut world, _program) = two();
    changes(&mut world, TURNED);
    changes(&mut world, "{}");
    assert_eq!(card(&mut world), Vec::<String>::new());
    pass(&mut world, 20 * SECOND);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn a_screen_unplugged_while_the_trial_runs_leaves_the_rest_to_go_back() {
    let (mut world, program) = two();
    changes(&mut world, TURNED);
    world.kernel.borrow_mut().found(1, None);
    world.settle();
    assert_eq!(world.desktop.cards().over_elsewhere().count(), 0);
    assert_eq!(card(&mut world)[0], "Keep these screens?");
    pass(&mut world, 16 * SECOND);
    assert_eq!(turned(&mut world, &program), 0);
}

#[test]
fn the_key_puts_the_screens_back_as_they_were_before_the_last_change_without_a_trial_too() {
    let (mut world, program) = two();
    changes(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    assert_eq!(screens(&mut world, &program)[0].scale, 2);
    let aid = [KEY_LEFTCTRL, KEY_LEFTALT, KEY_LEFTSHIFT];
    taps(&mut world, &aid, KEY_R);
    assert_eq!(screens(&mut world, &program)[0].scale, 1);
    assert_eq!(world.desktop.screens_put_back(), Some(OwnScreens::default()));
    // There is nothing further back, so it does not turn the change on again.
    taps(&mut world, &aid, KEY_R);
    assert_eq!(screens(&mut world, &program)[0].scale, 1);
    assert_eq!(world.desktop.screens_put_back(), None);
}

#[test]
fn the_reader_hears_the_card_as_it_appears_and_at_five_seconds() {
    let (mut world, _program) = two();
    changes(&mut world, TURNED);
    let heard = |world: &mut World| world.desktop.cards().reads().unwrap().sheet;
    let first = heard(&mut world);
    pass(&mut world, 2 * SECOND);
    assert_eq!(heard(&mut world), first, "the numbers in between are not said");
    pass(&mut world, 8 * SECOND);
    assert_eq!(card(&mut world), says(5));
    let at_five = heard(&mut world);
    assert_ne!(at_five, first);
    pass(&mut world, SECOND);
    assert_eq!(heard(&mut world), at_five);
}
