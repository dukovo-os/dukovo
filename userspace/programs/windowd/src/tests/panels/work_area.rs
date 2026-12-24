// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What panels keep free of windows: the windows, and what windowd shows
//! itself, keep to the rest of the screen, and a full-screen window has
//! all of it.

mod aside;

use display_pattern::pattern;
use input::abi::{BTN_LEFT, KEY_LEFT, KEY_LEFTALT, KEY_RIGHT, KEY_SPACE, KEY_TAB, KEY_UP};
use window_protocols::shell::edge::{BOTTOM, LEFT, RIGHT, TOP};
use window_test::panels::{Ink, Layer, Lies};

use super::{Desk, TASKBAR};
use crate::screen_link::LevelKind;
use crate::screens::BACKGROUND;
use crate::tests::full::asks;
use crate::tests::notices::{notice, notify};
use crate::tests::screens::{pixel, set, to_second};
use crate::tests::snap::{arrow, fills, inside};
use crate::tests::{Program, World, framed, middle};

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// The same rows at the top of the screen.
const AT_TOP: Lies = Lies { edges: TOP | LEFT | RIGHT, ..TASKBAR };

/// A taskbar as high as `rows`.
const fn taskbar(rows: u32) -> Lies {
    Lies { size: (0, rows), reserve: rows, ..TASKBAR }
}

/// Has the panel `number` lie as `lies` says and drawn so.
fn becomes(desk: &Desk, world: &mut World, number: usize, lies: Lies) {
    desk.does(world, move |client| {
        client.lay_panel(number, lies)?;
        client.commit_panel(number)?;
        client.draw_panel(number, Ink::Pattern(2))
    });
}

/// The row of the first screen where the own pixels of the window drawn
/// with the pattern of `seed` begin in the column `x`, where they show
/// their column `own`.
fn first_row(world: &mut World, (x, own): (u32, u32), seed: u32) -> Option<u32> {
    let (width, pixels) = world.shows(0);
    let shown = |y: u32| {
        let at = ((y * width + x) * 4) as usize;
        [pixels[at + 2], pixels[at + 1], pixels[at]]
    };
    let rows = pixels.len() as u32 / 4 / width;
    (0..rows - 4).find(|top| (0..4).all(|row| shown(top + row) == pattern::colour(seed, own, row)))
}

/// Drags what is at `from` of the first screen to `to`.
fn drags(world: &mut World, from: (i32, i32), to: (i32, i32)) {
    world.point(from.0, from.1);
    world.button(BTN_LEFT, true);
    for step in 1..=8 {
        let on = |from: i32, to: i32| from + (to - from) * step / 8;
        world.point(on(from.0, to.0), on(from.1, to.1));
        world.settle();
    }
    world.button(BTN_LEFT, false);
    world.settle();
}

/// Fails unless a screen of which a panel keeps 48 rows, at the bottom
/// and then at the top, shows in the rest what a screen without those
/// rows shows, once a window was shown and `does` was done.
fn is_as_without_the_rows(does: impl Fn(&mut World, &Program)) {
    let mut without = World::new(&[Some((1024, 720))], false);
    let window = without.program();
    without.show(&window, SIZE, 5);
    does(&mut without, &window);
    without.settle();
    let (_, expected) = without.shows(0);
    for (lies, first) in [(TASKBAR, 0), (AT_TOP, 48)] {
        let mut world = World::one_screen();
        let desk = Desk::on(&mut world);
        desk.shows(&mut world, Layer::Panel, lies, Ink::Pattern(2));
        let window = world.program();
        world.show(&window, SIZE, 5);
        does(&mut world, &window);
        world.settle();
        let (_, shows) = world.shows(0);
        let row = 1024 * 4;
        let rest = &shows[first * row..(first + 720) * row];
        let other = rest.chunks(row).zip(expected.chunks(row)).position(|(one, two)| one != two);
        assert_eq!(other, None, "the first row that is another, with the panel at {first}");
    }
}

#[test]
fn a_window_that_comes_is_in_the_middle_of_what_the_panels_leave() {
    is_as_without_the_rows(|_, _| ());
}

#[test]
fn maximized_and_snapped_windows_fill_what_the_panels_leave() {
    is_as_without_the_rows(|world, window| {
        arrow(world, window, KEY_UP, 6);
    });
    is_as_without_the_rows(|world, window| {
        arrow(world, window, KEY_LEFT, 6);
    });
    is_as_without_the_rows(|world, window| {
        arrow(world, window, KEY_RIGHT, 6);
        arrow(world, window, KEY_UP, 7);
    });
}

#[test]
fn what_windowd_shows_itself_keeps_to_what_the_panels_leave() {
    is_as_without_the_rows(|world, _| world.chord(KEY_LEFTALT, KEY_SPACE));
    is_as_without_the_rows(|world, _| {
        world.key(KEY_LEFTALT, true);
        world.tap(KEY_TAB);
    });
    is_as_without_the_rows(|world, _| notify(world, notice("Backup finished")));
    is_as_without_the_rows(|world, _| {
        let now = world.now();
        world.desktop.level_said(now, LevelKind::Brightness, 60);
    });
}

#[test]
fn a_dialog_and_a_window_s_menu_keep_to_what_the_panels_leave() {
    is_as_without_the_rows(|world, window| {
        world.ask(window, |client| client.dialog((200, 680), 8, None, false)).unwrap();
    });
    // As high as fits in the screen under the button, and not in the rest.
    is_as_without_the_rows(|world, window| {
        world.ask(window, |client| client.menu((100, 420), (10, 10, 40, 20), 8)).unwrap();
    });
}

#[test]
fn a_notice_that_shows_goes_with_what_the_panels_leave() {
    let mut world = World::one_screen();
    notify(&mut world, notice("Backup finished"));
    let (_, before) = world.shows(0);
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, AT_TOP, Ink::Pattern(2));
    let (_, shows) = world.shows(0);
    let row = 1024 * 4;
    // As far as its shadow is over the panel, it is not compared.
    assert!(shows[88 * row..300 * row] == before[40 * row..252 * row]);
}

#[test]
fn windows_that_fill_a_part_of_the_screen_follow_a_change_in_the_same_frame() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let bar = desk.shows(&mut world, Layer::Panel, AT_TOP, Ink::Pattern(2));
    let window = world.program();
    world.show(&window, SIZE, 5);
    let size = arrow(&mut world, &window, KEY_LEFT, 6);
    fills(&mut world, ((0, 48), (512, 720)), size, 6);
    let before = world.showed();
    desk.does(&mut world, move |client| {
        client.lay_panel(bar, Lies { size: (0, 100), reserve: 100, ..AT_TOP })?;
        client.commit_panel(bar)
    });
    // The window is where it is to be in the one frame that comes, with
    // what its program drew last.
    assert_eq!(world.showed_since(before).len(), 1);
    let (_, (left, top)) = inside((512, 720));
    let own = world.colour(left as u32, 100 + top as u32);
    assert_eq!(own, pattern::colour(6, 0, 0));
    let (size, _) = world.follow(&window, SIZE, 7);
    world.settle();
    fills(&mut world, ((0, 100), (512, 668)), size, 7);
    // The panel goes, and the whole height is the window's.
    desk.does(&mut world, move |client| client.end_panel(bar));
    let (size, _) = world.follow(&window, SIZE, 8);
    world.settle();
    fills(&mut world, ((0, 0), (512, 768)), size, 8);
}

#[test]
fn a_window_moves_only_if_its_title_bar_is_out_of_reach_in_what_is_left() {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, SIZE, 5);
    let desk = Desk::on(&mut world);
    let bar = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let (left, top) = middle(SIZE);
    assert_eq!(world.colour(left, top), pattern::colour(5, 0, 0));
    desk.does(&mut world, move |client| client.unmap_panel(bar));
    // Down until little more than its title bar shows.
    let (_, (_, frame)) = framed(SIZE);
    drags(&mut world, (512, frame + 8), (512, 735));
    let low = first_row(&mut world, (left + 5, 5), 5).expect("the window shows no more");
    assert!(low > 735, "{low}");
    desk.does(&mut world, move |client| client.draw_panel(bar, Ink::Pattern(2)));
    let row = first_row(&mut world, (left + 5, 5), 5);
    // Its title bar shows whole over the taskbar.
    assert!(row.is_none_or(|row| row <= 720), "{row:?}");
    let title = world.colour(left + 40, 710);
    assert_ne!(title, BACKGROUND);
    assert_eq!(world.colour(left + 40, 725), pattern::colour(2, left + 40, 5));
}

#[test]
fn a_window_dragged_to_the_edge_of_the_screen_snaps_beside_the_panel_there() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let at_left = Lies { size: (60, 0), edges: LEFT | TOP | BOTTOM, margin: [0; 4], reserve: 60 };
    desk.shows(&mut world, Layer::Panel, at_left, Ink::Pattern(2));
    let window = world.program();
    world.show(&window, SIZE, 5);
    let (_, (_, frame)) = framed(SIZE);
    drags(&mut world, (542, frame + 8), (0, 400));
    let (size, _) = world.follow(&window, SIZE, 6);
    world.settle();
    fills(&mut world, ((60, 0), (482, 768)), size, 6);
}

#[test]
fn a_full_screen_window_has_the_whole_screen_and_is_in_its_place_after() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let bar = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let window = world.program();
    world.show(&window, SIZE, 5);
    let size = arrow(&mut world, &window, KEY_LEFT, 6);
    assert_eq!(asks(&mut world, &window, true, None), (1024, 768));
    world.show(&window, (1024, 768), 7);
    // What the panels keep changes under it.
    becomes(&desk, &mut world, bar, taskbar(100));
    assert_eq!(world.colour(500, 700), pattern::colour(7, 500, 700));
    let back = asks(&mut world, &window, false, None);
    let (expected, _) = inside((512, 668));
    assert_eq!((back.0 as u32, back.1 as u32), expected);
    assert_eq!(size.1, expected.1 + 52);
}

#[test]
fn each_screen_has_what_its_own_panels_leave() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let desk = Desk::on(&mut world);
    desk.does(&mut world, |client| client.show_panel(1, Layer::Panel, TASKBAR, Ink::Pattern(2)));
    let first = world.program();
    world.show(&first, SIZE, 5);
    let size = arrow(&mut world, &first, KEY_LEFT, 6);
    fills(&mut world, ((0, 0), (512, 768)), size, 6);
    // A window comes to the screen the pointer is on.
    to_second(&mut world);
    let second = world.program();
    world.show(&second, SIZE, 7);
    let size = arrow(&mut world, &second, KEY_LEFT, 8);
    let (asked, (x, y)) = inside((400, 552));
    assert_eq!(size, asked);
    assert_eq!(pixel(&mut world, 1, (x, y)), pattern::colour(8, 0, 0));
}

#[test]
fn at_one_and_a_half_the_rows_of_a_panel_are_points() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.5}}}"#);
    let desk = Desk::on(&mut world);
    let bar = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let window = world.program();
    world.show(&window, SIZE, 5);
    let (_, height) = arrow(&mut world, &window, KEY_LEFT, 6);
    assert_eq!(height, inside((341, 512 - 48)).0.1);
    assert_ne!(world.colour(100, 695), BACKGROUND);
    desk.does(&mut world, move |client| client.end_panel(bar));
    let ((_, height), _) = world.follow(&window, SIZE, 7);
    assert_eq!(height, inside((341, 512)).0.1);
}

#[test]
fn what_a_desktopd_that_ended_kept_is_kept_until_the_next_one_has_a_panel_there() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let window = world.program();
    world.show(&window, SIZE, 5);
    let size = arrow(&mut world, &window, KEY_LEFT, 6);
    world.told(&window);
    desk.ends(&mut world);
    assert_eq!(world.colour(700, 740), BACKGROUND);
    fills(&mut world, ((0, 0), (512, 720)), size, 6);
    assert_eq!(world.told(&window), []);
    // A menu is no taskbar, and one of the same height moves nothing.
    let next = Desk::on(&mut world);
    next.shows(&mut world, Layer::Background, super::corner((10, 10)), Ink::Pattern(1));
    let bar = next.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    assert_eq!(world.colour(700, 740), pattern::colour(2, 700, 20));
    assert_eq!(world.told(&window), []);
    becomes(&next, &mut world, bar, taskbar(100));
    let (size, _) = world.follow(&window, SIZE, 7);
    world.settle();
    fills(&mut world, ((0, 0), (512, 668)), size, 7);
}

#[test]
fn a_person_who_wants_no_desktopd_any_more_has_the_whole_screen_for_windows() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    let window = world.program();
    world.show(&window, SIZE, 5);
    arrow(&mut world, &window, KEY_LEFT, 6);
    // It reads the end of its connection, and ends.
    world.desktop.end_desktopd();
    desk.ends(&mut world);
    let (size, _) = world.follow(&window, SIZE, 7);
    world.settle();
    fills(&mut world, ((0, 0), (512, 768)), size, 7);
}

#[test]
fn the_help_line_shows_only_while_there_is_no_taskbar() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    // A menu alone is no taskbar.
    desk.shows(&mut world, Layer::Top, super::corner((10, 10)), Ink::Pattern(1));
    assert!(world.desktop.help_words().is_some());
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    assert_eq!(world.desktop.help_words(), None);
    desk.ends(&mut world);
    assert!(world.desktop.help_words().is_some());
}

#[test]
fn no_panel_keeps_more_than_a_third_of_the_screen() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.shows(&mut world, Layer::Panel, taskbar(700), Ink::Pattern(2));
    let window = world.program();
    world.show(&window, SIZE, 5);
    let (_, height) = arrow(&mut world, &window, KEY_LEFT, 6);
    assert_eq!(height, inside((512, 512)).0.1);
}
