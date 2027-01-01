// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop's panels have of windows that share a frame as tabs: each
//! is a window of its own to the taskbar and the overview, and a switch by
//! Alt+Tab goes from frame to frame.

use display_pattern::pattern;
use window_protocols::client::SceneTarget;
use window_protocols::shell::{SceneKind, state};

use super::scenes::number;
use crate::tests::World;
use crate::tests::desktopd::Desktopd;
use crate::tests::moving::Shot;

/// The titles of the windows the desktop is told of, each with whether
/// another tab shows in its place.
fn listed(world: &mut World, desktopd: &Desktopd) -> Vec<(String, bool)> {
    let list = desktopd.list(world);
    let of = list.windows.iter();
    of.map(|window| (window.title.clone(), window.state & state::BEHIND != 0)).collect()
}

/// `at` columns and rows from the corner of a tab's own pixels on `shot`,
/// for a frame that shows `title` at `corner`.
fn shows(world: &mut World, shot: &Shot, title: &str, corner: (i32, i32), seed: u32) -> bool {
    let framed = world.tab_frame(title);
    let own = framed.surface_at() - framed.frame().loc;
    let (x, y) = (corner.0 + own.x + 40, corner.1 + own.y + 60);
    shot.at(x, y) == pattern::colour(seed, 40, 60)
}

#[test]
fn each_tab_is_a_window_to_the_taskbar_and_a_press_of_its_button_turns_the_frame() {
    let mut world = World::one_screen();
    let program = world.tabbed(3);
    let desktopd = Desktopd::on(&mut world);
    let told = |list: &[(&str, bool)]| -> Vec<(String, bool)> {
        list.iter().map(|(title, behind)| ((*title).to_owned(), *behind)).collect()
    };
    let list = listed(&mut world, &desktopd);
    assert_eq!(list, told(&[("Tab 1", true), ("Tab 2", true), ("Tab 3", false)]));
    let first = number(&mut world, &desktopd, "Tab 1");
    let serial = desktopd.serial(&mut world);
    desktopd.windows.activate(first, serial).unwrap();
    desktopd.catches_up(&mut world);
    world.follow_tabs(&program);
    let list = listed(&mut world, &desktopd);
    assert_eq!(list, told(&[("Tab 1", false), ("Tab 2", true), ("Tab 3", true)]));
    assert_eq!(world.keys_on(&program), Some(0));
}

#[test]
fn a_view_shows_every_tab_of_a_frame_at_a_place_of_its_own() {
    let mut world = World::one_screen();
    let _program = world.tabbed(2);
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let before = Shot::of(&mut world, 0);
    let scene = desktopd.shell.scene(&output, SceneKind::Spread).unwrap();
    let size = world.tab_frame("Tab 2").frame().size;
    for (title, (x, y)) in [("Tab 1", (10, 10)), ("Tab 2", (300, 400))] {
        let window = number(&mut world, &desktopd, title);
        let place = (x, y, size.w as u32, size.h as u32);
        let strength = 1000;
        scene.set_target(SceneTarget { window, place, strength }, &desktopd.windows).unwrap();
    }
    scene.commit(0).unwrap();
    desktopd.catches_up(&mut world);
    let shot = Shot::of(&mut world, 0);
    assert!(shows(&mut world, &shot, "Tab 1", (10, 10), 1));
    assert!(shows(&mut world, &shot, "Tab 2", (300, 400), 2));
    scene.leave(0).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(before, Shot::of(&mut world, 0));
}

#[test]
fn a_tab_that_is_peeked_at_shows_in_its_frame_s_place_until_the_peek_ends() {
    let mut world = World::one_screen();
    let _program = world.tabbed(2);
    let desktopd = Desktopd::on(&mut world);
    let before = Shot::of(&mut world, 0);
    let first = number(&mut world, &desktopd, "Tab 1");
    let corner = world.tab_frame("Tab 2").frame().loc;
    desktopd.windows.peek(first, true).unwrap();
    desktopd.catches_up(&mut world);
    let shot = Shot::of(&mut world, 0);
    assert!(shows(&mut world, &shot, "Tab 1", (corner.x, corner.y), 1));
    desktopd.windows.peek(first, false).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(before, Shot::of(&mut world, 0));
    assert_eq!(world.frames(), [["Tab 1", "[Tab 2]"]]);
}

#[test]
fn a_switch_goes_from_frame_to_frame() {
    let mut world = World::one_screen();
    let _program = world.tabbed(2);
    let other = world.tabbed(3);
    let titles = |world: &mut World| {
        let shell = world.desktop.shell_mut();
        let titles = |windows: Vec<_>| -> Vec<String> {
            let title = |window| shell.windows.framed(window).unwrap().title().to_owned();
            windows.iter().map(title).collect()
        };
        titles(shell.switched_alone().0)
    };
    assert_eq!(titles(&mut world), ["Tab 3", "Tab 2"]);
    drop(other);
    let desktopd = Desktopd::on(&mut world);
    desktopd.catches_up(&mut world);
    assert_eq!(titles(&mut world), ["Tab 2"]);
    assert_eq!(world.desktop.shell_mut().switched(true).0.len(), 1);
}
