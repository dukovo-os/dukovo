// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What comes with windows that lie side by side, and that the person can
//! turn off (windowd.json(5)): the layouts under the maximize button, the
//! other windows offered after a snap, and the groups that snapped windows
//! are.

use input::abi::{
    BTN_LEFT, KEY_DOWN, KEY_ENTER, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHT, KEY_TAB, KEY_UP,
    KEY_Z,
};

use super::desks::{active, chord};
use super::kept::{closes, file, opens, world_on};
use super::screens::set;
use super::snap::{RIGHT_HALF, arrow, fills, picker_under, rest, shows_offer};
use super::{Program, World, framed};

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

const NO_PICKER: &str = r#"{"windows": {"picker": false}}"#;
const NO_ASSIST: &str = r#"{"windows": {"assist": false}}"#;
const NO_GROUPS: &str = r#"{"windows": {"groups": false, "assist": false}}"#;

/// Two windows, `One` and `Two`, of which the person works in the second.
fn two(world: &mut World) -> [Program; 2] {
    let programs = [world.program(), world.program()];
    for (program, (seed, title)) in programs.iter().zip([(7, "One"), (8, "Two")]) {
        world.show(program, SIZE, seed);
        world.ask(program, move |client| client.title(title).unwrap());
    }
    world.settle();
    programs
}

/// The group of each window, in the order they opened.
fn groups(world: &mut World) -> Vec<u32> {
    let windows = &world.desktop.shell().windows;
    windows.opened().iter().map(|framed| windows.group_of(&framed.window)).collect()
}

/// The left and the right side of the screen, with `One` and `Two` on them.
fn side_by_side(world: &mut World, [one, two]: &[Program; 2]) {
    arrow(world, two, KEY_RIGHT, 8);
    chord(world, &[KEY_LEFTALT], KEY_TAB);
    arrow(world, one, KEY_LEFT, 7);
}

#[test]
fn without_the_picker_a_rest_on_the_maximize_button_opens_nothing_and_super_z_still_does() {
    let mut world = World::one_screen();
    set(&mut world, NO_PICKER);
    let program = world.program();
    world.show(&program, SIZE, 5);
    let (layout, at) = framed(SIZE);
    let (on, _) = picker_under(at, (layout.frame.w, layout.frame.h));
    world.point(on.0, on.1);
    world.settle();
    let before = world.shows(0);
    rest(&mut world);
    assert!(!world.desktop.shows_a_panel());
    assert_eq!(before, world.shows(0), "something shows under the button");
    chord(&mut world, &[KEY_LEFTMETA], KEY_Z);
    assert!(world.desktop.shows_a_panel());
    // What a key opened is not the pointer's, and stays as the file changes.
    set(&mut world, NO_PICKER);
    assert!(world.desktop.shows_a_panel());
}

#[test]
fn a_picker_that_the_pointer_opened_goes_as_it_is_turned_off_and_the_button_works_on() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 5);
    let (layout, at) = framed(SIZE);
    let (on, _) = picker_under(at, (layout.frame.w, layout.frame.h));
    world.point(on.0, on.1);
    world.settle();
    let before = world.shows(0);
    rest(&mut world);
    assert_ne!(before, world.shows(0));
    set(&mut world, NO_PICKER);
    assert_eq!(before, world.shows(0), "the picker shows still");
    world.button(BTN_LEFT, true);
    world.button(BTN_LEFT, false);
    assert!(world.follow(&program, SIZE, 6).1, "a click maximizes no more");
}

#[test]
fn without_the_assist_a_snap_offers_no_window_and_the_keys_stay_with_the_one_that_snapped() {
    let mut world = World::one_screen();
    set(&mut world, NO_ASSIST);
    let programs = two(&mut world);
    let size = arrow(&mut world, &programs[1], KEY_LEFT, 9);
    fills(&mut world, ((0, 0), (512, 768)), size, 9);
    assert!(!world.desktop.shows_a_panel());
    world.tap(KEY_ENTER);
    assert!(active(&mut world, &programs[1]));
    // On again, the next snap offers them.
    set(&mut world, "{}");
    assert!(!world.desktop.shows_a_panel());
    arrow(&mut world, &programs[1], KEY_DOWN, 10);
    arrow(&mut world, &programs[1], KEY_DOWN, 10);
    arrow(&mut world, &programs[1], KEY_LEFT, 11);
    shows_offer(&mut world, RIGHT_HALF, &["One"], Some(0));
}

#[test]
fn windows_that_are_offered_go_as_that_is_turned_off_and_the_keyboard_is_the_window_s() {
    let mut world = World::one_screen();
    let programs = two(&mut world);
    arrow(&mut world, &programs[1], KEY_LEFT, 9);
    shows_offer(&mut world, RIGHT_HALF, &["One"], Some(0));
    set(&mut world, NO_ASSIST);
    assert!(!world.desktop.shows_a_panel());
    assert!(active(&mut world, &programs[1]));
    world.tap(KEY_ENTER);
    world.settle();
    assert!(active(&mut world, &programs[1]), "the choice was made all the same");
}

#[test]
fn turned_off_groups_are_none_at_once_and_each_window_is_by_itself() {
    let mut world = World::one_screen();
    set(&mut world, NO_ASSIST);
    let programs = two(&mut world);
    side_by_side(&mut world, &programs);
    let group = groups(&mut world);
    assert!(group[0] != 0 && group[0] == group[1], "{group:?}");
    set(&mut world, NO_GROUPS);
    assert_eq!(groups(&mut world), [0, 0]);
    // A window in front of both, and then one of them: the other stays
    // behind.
    let third = world.program();
    world.show(&third, SIZE, 9);
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert!(active(&mut world, &programs[0]));
    let windows = &world.desktop.shell().windows;
    let title = |framed: &crate::windows::Framed| framed.title().to_owned();
    let front: Vec<String> = windows.stacked().map(title).collect();
    let place = |of: &str| front.iter().position(|title| title == of).unwrap();
    assert!(place("One").abs_diff(place("Two")) == 2, "{front:?}");
}

#[test]
fn groups_turned_on_again_come_with_the_next_snap_and_not_by_themselves() {
    let mut world = World::one_screen();
    set(&mut world, NO_GROUPS);
    let programs = two(&mut world);
    side_by_side(&mut world, &programs);
    assert_eq!(groups(&mut world), [0, 0]);
    set(&mut world, NO_ASSIST);
    assert_eq!(groups(&mut world), [0, 0]);
    // To the upper quarter, and it is beside the other as one that snapped.
    chord(&mut world, &[KEY_LEFTMETA], KEY_UP);
    world.settle();
    let group = groups(&mut world);
    assert!(group[0] != 0 && group[0] == group[1], "{group:?}");
}

#[test]
fn windows_that_lay_side_by_side_without_groups_are_kept_as_none() {
    let file = file("no-groups");
    for (groups_stay, setting) in [(true, NO_ASSIST), (false, NO_GROUPS)] {
        let mut world = world_on(&file, &[Some((1024, 768))]);
        // The change of the file comes while they are a group.
        set(&mut world, NO_ASSIST);
        let programs = [world.program(), world.program()];
        opens(&mut world, &programs[0], "one", SIZE, 7);
        opens(&mut world, &programs[1], "two", SIZE, 8);
        side_by_side(&mut world, &programs);
        set(&mut world, setting);
        world.desktop.write_places();
        let mut world = world_on(&file, &[Some((1024, 768))]);
        set(&mut world, NO_ASSIST);
        let programs = [world.program(), world.program()];
        opens(&mut world, &programs[0], "one", SIZE, 7);
        opens(&mut world, &programs[1], "two", SIZE, 8);
        let group = groups(&mut world);
        assert_eq!(group[0] != 0 && group[0] == group[1], groups_stay, "{group:?}");
        programs.iter().for_each(|program| closes(&mut world, program));
        std::fs::remove_file(&file).unwrap();
    }
    std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap()).unwrap();
}
