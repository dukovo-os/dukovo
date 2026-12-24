// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures behind the windows that desktopd gives: which one a
//! desktop shows and since when, which files are refused, and when
//! desktopd shows a whole desktop.

use display_pattern::pattern;
use input::abi::{KEY_D, KEY_F4, KEY_LEFT, KEY_RIGHT};
use window_protocols::shell::EVERY_DESKTOP;
use window_test::Client;
use window_test::panels::{Ink, Layer, Paper, PictureFile};

use super::{Desk, MANAGER, TASKBAR, corner, is_error, wrong};
use crate::screens::BACKGROUND;
use crate::settings::Looks;
use crate::tests::desks::{SUPER_CTRL, chord};
use crate::tests::screens::{pixel, set};
use crate::tests::{World, middle};

/// The size of the first screen.
const SCREEN: (u32, u32) = (1024, 768);

/// Gives the first screen the picture of `seed` for every desktop.
fn papers(desk: &Desk, world: &mut World, seed: u32) {
    desk.does(world, move |client| client.paper(0, EVERY_DESKTOP, Paper::of(SCREEN, seed)));
}

/// Fails unless the first screen shows the pattern of `seed` as its
/// picture.
fn shows_paper(world: &mut World, seed: u32) {
    for (x, y) in [(0, 0), (1023, 0), (511, 700), (1023, 767)] {
        assert_eq!(world.colour(x, y), pattern::colour(seed, x, y), "({x}, {y})");
    }
}

#[test]
fn a_picture_is_under_everything_pixel_for_pixel_and_stays_when_desktopd_ends() {
    let mut world = World::one_screen();
    let window = world.program();
    world.show(&window, (320, 200), 5);
    let desk = Desk::on(&mut world);
    papers(&desk, &mut world, 1);
    shows_paper(&mut world, 1);
    let (left, top) = middle((320, 200));
    assert_eq!(world.colour(left, top), pattern::colour(5, 0, 0));
    desk.shows(&mut world, Layer::Background, corner((40, 40)), Ink::Pattern(2));
    assert_eq!(world.colour(1, 0), pattern::colour(2, 1, 0));
    // The same picture again changes nothing.
    let before = world.showed();
    papers(&desk, &mut world, 1);
    assert_eq!(world.showed(), before);
    desk.ends(&mut world);
    shows_paper(&mut world, 1);
    world.all_pong();
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn a_picture_whose_rows_are_apart_is_read_row_by_row() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let apart = Paper { stride: 4160, ..Paper::of(SCREEN, 1) };
    desk.does(&mut world, move |client| client.paper(0, EVERY_DESKTOP, apart));
    shows_paper(&mut world, 1);
}

#[test]
fn a_file_that_is_not_sealed_or_too_short_and_sizes_that_overflow_end_the_connection() {
    let mut world = World::one_screen();
    let gives = |paper: Paper| move |client: &mut Client| client.paper(0, 0, paper);
    let good = Paper::of(SCREEN, 1);
    for file in [PictureFile::Open, PictureFile::Short] {
        is_error(&wrong(&mut world, gives(Paper { file, ..good })), MANAGER, 4);
    }
    // Rows that are longer than the bytes from one to the next.
    is_error(&wrong(&mut world, gives(Paper { stride: 4092, ..good })), MANAGER, 4);
    let says = |size: (u32, u32), stride: u32| {
        move |client: &mut Client| client.paper_that_says(size, stride)
    };
    let most = u32::MAX;
    for (size, stride) in [((most, most), most), ((1 << 30, 1 << 30), 0), (SCREEN, most)] {
        is_error(&wrong(&mut world, says(size, stride)), MANAGER, 4);
    }
    assert_eq!(world.colour(500, 500), BACKGROUND);
}

#[test]
fn a_picture_of_another_size_than_the_screen_s_is_passed_over() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    desk.does(&mut world, |client| client.paper_that_says((0, 0), 0));
    for size in [(800, 600), (1024, 767)] {
        desk.does(&mut world, move |client| client.paper(0, 0, Paper::of(size, 1)));
        assert_eq!(world.colour(500, 500), BACKGROUND);
    }
    papers(&desk, &mut world, 2);
    shows_paper(&mut world, 2);
}

#[test]
fn a_picture_is_in_the_pixels_of_a_screen_that_is_zoomed_or_turned() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1.5}}}"#);
    let desk = Desk::on(&mut world);
    papers(&desk, &mut world, 1);
    shows_paper(&mut world, 1);
    set(&mut world, r#"{"screens": {"virtio0/0": {"turn": 90}}}"#);
    let turned = Paper::of((768, 1024), 2);
    desk.does(&mut world, move |client| client.paper(0, EVERY_DESKTOP, turned));
    // The corners of the picture are the corners of the screen.
    let corners = [(0, 0), (1023, 0), (0, 767), (1023, 767)].map(|(x, y)| world.colour(x, y));
    for at in [(0, 0), (767, 0), (0, 1023), (767, 1023)] {
        assert!(corners.contains(&pattern::colour(2, at.0, at.1)), "{at:?} {corners:?}");
    }
}

#[test]
fn a_desktop_shows_its_own_picture_and_the_others_the_one_of_every_desktop() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    papers(&desk, &mut world, 1);
    desk.does(&mut world, |client| client.paper(0, 1, Paper::of(SCREEN, 2)));
    // There is no desktop of that number.
    desk.does(&mut world, |client| client.paper(0, 500, Paper::of(SCREEN, 3)));
    shows_paper(&mut world, 1);
    chord(&mut world, &SUPER_CTRL, KEY_D);
    shows_paper(&mut world, 2);
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    shows_paper(&mut world, 1);
    // One that is given for every desktop takes the place of all.
    papers(&desk, &mut world, 4);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    shows_paper(&mut world, 4);
}

#[test]
fn a_desktop_s_own_picture_goes_with_it_in_the_row() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    papers(&desk, &mut world, 1);
    chord(&mut world, &SUPER_CTRL, KEY_D);
    desk.does(&mut world, |client| client.paper(0, 1, Paper::of(SCREEN, 2)));
    shows_paper(&mut world, 2);
    // Another between the first and that one.
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    chord(&mut world, &SUPER_CTRL, KEY_D);
    shows_paper(&mut world, 1);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    shows_paper(&mut world, 2);
    // It closes, and its picture goes with it.
    chord(&mut world, &SUPER_CTRL, KEY_F4);
    shows_paper(&mut world, 1);
    chord(&mut world, &SUPER_CTRL, KEY_D);
    shows_paper(&mut world, 1);
}

#[test]
fn a_picture_comes_over_the_one_before_in_the_time_it_is_given() {
    let mut world = World::one_screen();
    world.motion(true);
    let desk = Desk::on(&mut world);
    papers(&desk, &mut world, 1);
    let slow = Paper { fade_ms: 400, ..Paper::of(SCREEN, 2) };
    world.ask(&desk.program, move |client| client.paper(0, EVERY_DESKTOP, slow)).unwrap();
    let (from, to) = (pattern::colour(1, 500, 500), pattern::colour(2, 500, 500));
    let (start, mut between) = (world.now(), 0);
    while world.now() < start + 600_000_000 {
        world.turn();
        let shows = world.colour(500, 500);
        between += usize::from(shows != from && shows != to);
        if world.now() < start + 300_000_000 {
            assert_ne!(shows, to);
        }
    }
    assert!(between > 50, "{between}");
    world.settle();
    shows_paper(&mut world, 2);
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn a_picture_is_there_at_once_where_nothing_moves() {
    let mut world = World::one_screen();
    let desk = Desk::on(&mut world);
    let before = world.showed();
    let slow = Paper { fade_ms: 1000, ..Paper::of(SCREEN, 2) };
    desk.does(&mut world, move |client| client.paper(0, EVERY_DESKTOP, slow));
    shows_paper(&mut world, 2);
    assert_eq!(world.showed_since(before).len(), 1);
    assert!(Looks::default().still || world.desktop.due(world.now()).is_none());
}

#[test]
fn each_screen_has_its_own_picture_and_has_it_again_when_it_comes_back() {
    let mut world = World::new(&[Some(SCREEN), Some((800, 600))], false);
    let desk = Desk::on(&mut world);
    desk.does(&mut world, |client| client.paper(1, EVERY_DESKTOP, Paper::of((800, 600), 3)));
    assert_eq!(pixel(&mut world, 1, (700, 500)), pattern::colour(3, 700, 500));
    assert_eq!(world.colour(700, 500), BACKGROUND);
    world.kernel.borrow_mut().found(1, None);
    world.settle();
    world.kernel.borrow_mut().found(1, Some((800, 600)));
    world.settle();
    assert_eq!(pixel(&mut world, 1, (700, 500)), pattern::colour(3, 700, 500));
}

#[test]
fn the_picture_under_a_prompt_has_the_wallpaper() {
    let mut world = World::one_screen();
    let bare = world.desktop.picture(4, 2).expect("a frame was composed");
    let desk = Desk::on(&mut world);
    papers(&desk, &mut world, 1);
    let picture = world.desktop.picture(4, 2).expect("a frame was composed");
    let first = pattern::colour(1, 0, 0);
    assert_ne!(picture, bare);
    let sum = |at: usize| u32::from(picture[at]);
    assert!(sum(0) + sum(1) + sum(2) > 100, "{picture:?} {first:?}");
}

#[test]
fn a_desktop_is_ready_once_each_screen_has_a_taskbar_and_a_picture() {
    let mut world = World::new(&[Some(SCREEN), Some((800, 600))], false);
    assert!(!world.desktop.desktopd_is_ready());
    let desk = Desk::on(&mut world);
    papers(&desk, &mut world, 1);
    let bar = desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Pattern(2));
    assert!(!world.desktop.desktopd_is_ready());
    desk.does(&mut world, |client| client.paper(1, 0, Paper::of((800, 600), 3)));
    let other = desk.does(&mut world, |client| client.make_panel(1, Layer::Panel, TASKBAR));
    // One that shows nothing yet does not do.
    assert!(!world.desktop.desktopd_is_ready());
    desk.does(&mut world, move |client| {
        client.commit_panel(other)?;
        client.draw_panel(other, Ink::Pattern(2))
    });
    assert!(world.desktop.desktopd_is_ready());
    desk.does(&mut world, move |client| client.unmap_panel(bar));
    assert!(!world.desktop.desktopd_is_ready());
}
