// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer in the corner of a screen does (windowd.json(5),
//! `windows.corner`): what a key does, with a desktopd, with one that hangs
//! and with none, and nothing where the pointer came there for something
//! else.

use input::abi::{BTN_LEFT, KEY_D, KEY_ESC, KEY_LEFTALT, KEY_LEFTMETA, KEY_SYSRQ, KEY_TAB, KEY_Z};
use window_protocols::shell::{Key, Phase, ScreenId};
use window_test::Heard;

use super::driven::Driven;
use crate::settings::{CornerDoes, Locale, Settings};
use crate::tests::full::asks;
use crate::tests::moving::{pass, press};
use crate::tests::{World, framed};

/// How long the pointer stays before anything comes of it, and a little
/// more, in milliseconds.
const RESTS_MS: u64 = 170;

/// Has the corner of a screen do `does`.
fn corner_does(world: &mut World, does: CornerDoes) {
    world.desktop.set(&Settings { corner: does, ..Settings::default() }).unwrap();
}

/// The pointer goes from the middle of the first screen to its corner, and
/// stays there long enough.
fn rests(world: &mut World) {
    world.point(500, 600);
    world.point(0, 0);
    pass(world, RESTS_MS);
}

/// A desktopd with two windows, and a corner that does `does`.
fn driven(does: CornerDoes) -> Driven {
    let mut driven = Driven::with(&["One", "Two"]);
    driven.world.point(500, 600);
    corner_does(&mut driven.world, does);
    driven.sent();
    driven
}

#[test]
fn the_corner_does_what_super_w_and_super_tab_do_after_150_ms_and_once_for_each_time() {
    let cases = [(CornerDoes::Spread, Key::Spread), (CornerDoes::Overview, Key::Overview)];
    for (does, key) in cases {
        let mut driven = driven(does);
        driven.world.point(0, 0);
        driven.pass(130);
        assert_eq!(driven.pressed().len(), 0, "{key:?}");
        driven.pass(40);
        assert_eq!(driven.sent(), [(key, Phase::Pressed, 0)]);
        // The hand that lies on the mouse does it no second time.
        for near in [(20, 10), (0, 0), (30, 0), (0, 0)] {
            driven.world.point(near.0, near.1);
            driven.pass(RESTS_MS);
        }
        assert_eq!(driven.sent(), []);
        rests(&mut driven.world);
        assert_eq!(driven.sent(), [(key, Phase::Pressed, 0)]);
        assert_eq!(driven.works_in(), Some(1), "it takes the keyboard itself");
    }
}

#[test]
fn the_corner_clears_the_desk_as_super_d_and_brings_it_back_the_next_time() {
    let mut driven = driven(CornerDoes::Clear);
    // desktopd is told that the desk was cleared, as after the key.
    press(&mut driven.world, &[KEY_LEFTMETA], KEY_D);
    let told = driven.sent();
    press(&mut driven.world, &[KEY_LEFTMETA], KEY_D);
    driven.sent();
    rests(&mut driven.world);
    assert!(driven.world.desktop.titles_shown().is_empty());
    assert_eq!(driven.sent(), told);
    rests(&mut driven.world);
    assert_eq!(driven.world.desktop.titles_shown().len(), 2);
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 5);
    corner_does(&mut world, CornerDoes::Clear);
    rests(&mut world);
    assert!(world.desktop.titles_shown().is_empty());
}

#[test]
fn a_desktopd_that_hangs_or_is_not_there_leaves_windowds_list_and_no_overview() {
    for (does, lists) in [(CornerDoes::Spread, true), (CornerDoes::Overview, false)] {
        let mut driven = driven(does);
        rests(&mut driven.world);
        assert!(!driven.lists(), "{does:?}: it has its time");
        driven.hangs();
        assert_eq!(driven.lists(), lists, "{does:?}");
        let mut world = World::one_screen();
        let program = world.program();
        world.show(&program, (320, 200), 5);
        corner_does(&mut world, does);
        rests(&mut world);
        assert_eq!(world.desktop.shows_a_panel(), lists, "{does:?}");
    }
}

#[test]
fn a_corner_that_is_turned_off_as_the_pointer_rests_in_it_does_nothing_and_nor_does_one_as_built() {
    let mut driven = driven(CornerDoes::Spread);
    driven.world.point(0, 0);
    driven.pass(100);
    corner_does(&mut driven.world, CornerDoes::Nothing);
    driven.pass(RESTS_MS);
    rests(&mut driven.world);
    assert_eq!(driven.sent(), []);
    // The other thing it is to do from now on is done, if it changes before.
    corner_does(&mut driven.world, CornerDoes::Spread);
    driven.world.point(500, 600);
    driven.world.point(0, 0);
    driven.pass(100);
    corner_does(&mut driven.world, CornerDoes::Overview);
    driven.pass(70);
    assert_eq!(driven.sent(), [(Key::Overview, Phase::Pressed, 0)]);
}

#[test]
fn the_corner_is_at_the_top_right_where_the_person_reads_from_the_right() {
    let mut driven = driven(CornerDoes::Spread);
    let locale = Locale { languages: vec!["ar".into()], ..Locale::default() };
    let settings = Settings { corner: CornerDoes::Spread, locale, ..Settings::default() };
    driven.world.desktop.set(&settings).unwrap();
    rests(&mut driven.world);
    assert_eq!(driven.sent(), []);
    driven.world.point(1023, 0);
    driven.pass(RESTS_MS);
    assert_eq!(driven.sent(), [(Key::Spread, Phase::Pressed, 0)]);
}

#[test]
fn a_pointer_on_its_way_to_the_screen_beside_does_nothing_and_one_that_rests_opens_there() {
    let world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let mut driven = Driven::on(world, &["One"]);
    corner_does(&mut driven.world, CornerDoes::Spread);
    driven.sent();
    // Along the top edge, through the corner of the second screen.
    driven.world.point(1010, 0);
    let moves = |driven: &mut Driven, by: i32| {
        driven.pass(20);
        let now = driven.world.now();
        driven.world.desktop.moved(now, by, 0);
    };
    let mut seen = false;
    while driven.world.desktop.pointer_at().0 < 1040.0 {
        moves(&mut driven, 1);
        seen |= driven.world.desktop.pointer_at().0 == 1024.0;
    }
    assert!(seen, "the pointer did not come through the corner");
    driven.pass(RESTS_MS);
    assert_eq!(driven.sent(), []);
    while driven.world.desktop.pointer_at().0 < 1100.0 {
        moves(&mut driven, 4);
    }
    while driven.world.desktop.pointer_at().0 > 1024.0 {
        moves(&mut driven, -1);
    }
    driven.pass(RESTS_MS);
    let outputs = driven.world.ask(&driven.desk.program, |client| client.outputs());
    let [pressed] = &driven.pressed()[..] else { panic!("not once") };
    assert_eq!((pressed.key, pressed.screen), (Key::Spread, ScreenId::from(&outputs[1])));
}

#[test]
fn a_button_that_is_down_keeps_the_corner_from_doing_anything() {
    let mut driven = driven(CornerDoes::Spread);
    driven.world.button(BTN_LEFT, true);
    driven.world.point(0, 0);
    driven.pass(RESTS_MS);
    // Nor does it once the button is let go there.
    driven.world.button(BTN_LEFT, false);
    driven.world.point(0, 0);
    driven.pass(RESTS_MS);
    assert_eq!(driven.sent(), []);
    // One that is pressed as the pointer rests stands in the way too.
    driven.world.point(500, 600);
    driven.world.point(0, 0);
    driven.pass(100);
    driven.world.button(BTN_LEFT, true);
    driven.pass(RESTS_MS);
    driven.world.button(BTN_LEFT, false);
    assert_eq!(driven.sent(), []);
    rests(&mut driven.world);
    assert_eq!(driven.sent(), [(Key::Spread, Phase::Pressed, 0)]);
}

#[test]
fn a_window_that_is_dragged_to_the_corner_snaps_there_and_opens_nothing() {
    let mut driven = driven(CornerDoes::Spread);
    let frame = driven.world.desktop.shell().windows.opened()[1].frame();
    driven.world.point(frame.loc.x + 100, frame.loc.y + 15);
    driven.world.button(BTN_LEFT, true);
    driven.world.point(200, 100);
    driven.world.point(0, 0);
    driven.pass(RESTS_MS);
    driven.world.button(BTN_LEFT, false);
    driven.pass(RESTS_MS);
    assert_eq!(driven.sent(), []);
}

#[test]
fn nothing_comes_of_the_corner_while_a_picture_is_marked_or_the_session_is_locked() {
    let mut driven = driven(CornerDoes::Spread);
    driven.world.tap(KEY_SYSRQ);
    driven.world.settle();
    assert!(driven.world.desktop.picturing().0.is_some());
    rests(&mut driven.world);
    assert_eq!(driven.sent(), []);
    driven.world.tap(KEY_ESC);
    driven.world.settle();
    let now = driven.world.now();
    driven.world.desktop.lock(true, now);
    rests(&mut driven.world);
    driven.world.desktop.lock(false, now);
    driven.pass(RESTS_MS);
    assert_eq!(driven.sent(), []);
    rests(&mut driven.world);
    assert_eq!(driven.sent(), [(Key::Spread, Phase::Pressed, 0)]);
}

#[test]
fn a_full_screen_window_has_the_corner_of_its_screen_to_itself() {
    let mut driven = driven(CornerDoes::Spread);
    asks(&mut driven.world, &driven.programs[1], true, None);
    driven.world.show(&driven.programs[1], (1024, 768), 9);
    driven.sent();
    rests(&mut driven.world);
    assert_eq!(driven.sent(), []);
    asks(&mut driven.world, &driven.programs[1], false, None);
    driven.world.show(&driven.programs[1], (320, 200), 9);
    rests(&mut driven.world);
    assert_eq!(driven.sent(), [(Key::Spread, Phase::Pressed, 0)]);
}

#[test]
fn a_program_that_holds_the_pointer_in_the_corner_keeps_it() {
    let mut driven = driven(CornerDoes::Spread);
    // Its window is where its own pixels are in the corner, and the pointer
    // is held there.
    let (layout, _) = framed((320, 200));
    let window = driven.world.desktop.shell().windows.opened()[1].window.clone();
    let shell = driven.world.desktop.shell_mut();
    shell.windows.move_to(&window, (-layout.surface.x, -layout.surface.y).into());
    shell.changed.windows = true;
    driven.world.settle();
    driven.world.point(0, 0);
    // A lock is for a mouse, which the person takes there.
    let now = driven.world.now();
    driven.world.desktop.moved(now, 0, 0);
    driven.pass(20);
    let program = &driven.programs[1];
    driven.world.ask(program, |client| client.lock(false)).unwrap();
    driven.world.heard(program, |heard| *heard == Heard::Locked(true));
    driven.pass(RESTS_MS);
    assert_eq!(driven.sent(), []);
}

#[test]
fn a_menu_of_windowds_or_a_switch_that_is_held_is_not_disturbed() {
    let mut driven = driven(CornerDoes::Overview);
    driven.world.key(KEY_LEFTALT, true);
    driven.world.tap(KEY_TAB);
    driven.pass(RESTS_MS);
    driven.sent();
    rests(&mut driven.world);
    assert_eq!(driven.sent(), []);
    driven.world.key(KEY_LEFTALT, false);
    driven.hangs();
    driven.answers();
    driven.sent();
    driven.world.chord(KEY_LEFTMETA, KEY_Z);
    driven.world.settle();
    assert!(driven.lists());
    rests(&mut driven.world);
    assert!(driven.lists());
    assert_eq!(driven.sent(), []);
}
