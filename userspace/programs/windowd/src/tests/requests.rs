// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program says of its window through the title bar's protocol
//! (ADR 1055): keeping above, an aspect ratio and the hints.

use input::abi::{BTN_LEFT, KEY_ENTER, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_SPACE, KEY_UP};
use window_frame::{Look, Shape};
use window_protocols::title_bar::{Kind as WindowKind, bar};
use window_test::{Open, Surface};

use super::managed::{MENU_WIDTH, frame_of, menu};
use super::*;

const SIZE: (u32, u32) = (320, 160);

/// A window of `seed` that says what `say` does through its title bar
/// object.
fn said(
    world: &mut World,
    seed: u32,
    say: impl FnOnce(
        &window_protocols::client::TitleBar,
    ) -> Result<(), window_protocols::client::NotSent>
    + Send
    + 'static,
) -> Program {
    let program = world.program();
    world.show(&program, SIZE, seed);
    world.ask(&program, |client| client.hint(say).unwrap());
    world.settle();
    program
}

/// Which of the windows of `seed` 7 and 8 shows where both are, the
/// second a step down and to the right of the first.
fn in_front(world: &mut World) -> u32 {
    let (left, top) = middle(SIZE);
    let shows = world.colour(left + 100, top + 100);
    if shows == pattern::colour(7, 100, 100) { 7 } else { 8 }
}

#[test]
fn a_window_kept_above_stays_over_a_newer_one_which_has_the_keyboard() {
    let mut world = World::one_screen();
    let above = said(&mut world, 7, |object| object.set_above(true));
    assert_eq!(world.ask(&above, |client| client.above().unwrap()), Some(true));
    let newer = world.program();
    world.show(&newer, SIZE, 8);
    world.settle();
    assert_eq!(in_front(&mut world), 7);
    world.types_into(&newer);
    // Taken off, it is as any window.
    world.ask(&above, |client| client.hint(|object| object.set_above(false)).unwrap());
    world.types_into(&newer);
    world.click_window(newer_corner(), 8);
}

/// Where the newer window's own pixels are and the older's are not.
fn newer_corner() -> (i32, i32) {
    let (left, top) = middle(SIZE);
    (left as i32 + 340, top as i32 + 170)
}

impl World {
    /// Clicks at `at`, and fails unless the window of `seed` is in front
    /// after it.
    fn click_window(&mut self, at: (i32, i32), seed: u32) {
        self.click(at.0, at.1);
        self.settle();
        assert_eq!(in_front(self), seed);
    }
}

/// A window of `seed` that asks to be kept above before it first
/// shows.
fn kept_from_the_start(world: &mut World, seed: u32) -> Program {
    let program = world.program();
    world.ask(&program, |client| {
        client.open(Open::default()).unwrap();
        client.hint(|object| object.set_above(true)).unwrap();
    });
    world.show(&program, SIZE, seed);
    world.settle();
    program
}

#[test]
fn a_window_kept_above_from_the_start_does_not_take_the_keyboard_from_another() {
    let mut world = World::one_screen();
    let ordinary = world.program();
    world.show(&ordinary, SIZE, 8);
    let _above = kept_from_the_start(&mut world, 7);
    // It shows in front, a step down and to the right of the other.
    let (left, top) = middle(SIZE);
    assert_ne!(world.colour(left + 100, top + 100), pattern::colour(8, 100, 100));
    world.types_into(&ordinary);
}

#[test]
fn a_window_kept_above_that_is_alone_has_the_keyboard() {
    let mut world = World::one_screen();
    let above = kept_from_the_start(&mut world, 7);
    world.types_into(&above);
}

#[test]
fn a_dialog_of_the_window_with_the_keyboard_takes_it_though_kept_above() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.ask(&program, |client| {
        client.keep_dialogs_above();
        client.dialog((200, 100), 30, None, false).unwrap();
    });
    world.settle();
    let on = world.ask(&program, window_test::Client::keyboard_on).unwrap();
    assert_eq!(on, Some(Surface::Dialog(0)));
}

/// The keyboard goes to the ordinary window behind, not the one kept
/// above in front, when the window that has it goes as `how` says.
fn passes_the_keyboard_by_the_window_kept_above(how: fn(&mut window_test::Client)) {
    let mut world = World::one_screen();
    let _above = kept_from_the_start(&mut world, 7);
    let behind = world.program();
    world.show(&behind, SIZE, 8);
    let active = world.program();
    world.show(&active, SIZE, 9);
    world.types_into(&active);
    world.ask(&active, how);
    world.settle();
    world.types_into(&behind);
}

#[test]
fn the_keyboard_passes_by_a_window_kept_above_when_the_active_window_closes() {
    passes_the_keyboard_by_the_window_kept_above(|client| client.close_window().unwrap());
}

#[test]
fn the_keyboard_passes_by_a_window_kept_above_when_the_active_window_is_minimized() {
    passes_the_keyboard_by_the_window_kept_above(|client| client.minimize().unwrap());
}

/// Has the program of a window that shows say what `say` does, and
/// whether the window server ended the connection.
fn refused(
    say: fn(&window_protocols::client::TitleBar) -> Result<(), window_protocols::client::NotSent>,
) -> bool {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.ask(&program, move |client| client.hint(say).is_err())
}

#[test]
fn a_hint_of_a_flag_or_a_kind_that_is_not_named_ends_the_connection() {
    assert!(refused(|object| object.hints(1 << 10, WindowKind::Normal)));
    assert!(refused(|object| object.hints_numbered(0, 99)));
}

/// Keeps the window of `seed` above by the window menu.
fn keep_above_by_the_menu(world: &mut World) {
    world.chord(KEY_LEFTALT, KEY_SPACE);
    for _ in 0..3 {
        world.tap(KEY_UP);
    }
    world.tap(KEY_ENTER);
    world.settle();
}

#[test]
fn what_a_program_kept_above_goes_with_its_object_and_the_person_s_choice_stays() {
    for persons in [false, true] {
        let mut world = World::one_screen();
        let kept = if persons {
            said(&mut world, 7, window_protocols::client::TitleBar::keep_full)
        } else {
            said(&mut world, 7, |object| object.set_above(true))
        };
        if persons {
            keep_above_by_the_menu(&mut world);
        }
        world.ask(&kept, |client| client.give_bar_back().unwrap());
        world.settle();
        let newer = world.program();
        world.show(&newer, SIZE, 8);
        world.settle();
        assert_eq!(in_front(&mut world), if persons { 7 } else { 8 }, "person: {persons}");
    }
}

#[test]
fn what_is_selected_in_a_dialog_of_a_private_window_is_not_the_primary_selection() {
    let mut world = World::one_screen();
    world.middle_click_paste(true);
    let program = world.selecting_window(Kind::Own, 7);
    world.ask(&program, |client| {
        client.hint(|object| object.hints(bar::PRIVATE, WindowKind::Normal)).unwrap();
        client.dialog((200, 100), 30, None, false).unwrap();
    });
    world.settle();
    let on = world.ask(&program, window_test::Client::keyboard_on).unwrap();
    assert_eq!(on, Some(Surface::Dialog(0)));
    world.types_into(&program);
    world.ask(&program, |client| client.select_primary("secret").unwrap());
    world.ask(&program, |client| {
        client.wait(PATIENCE, |heard| (*heard == Heard::PrimaryOver).then_some(())).unwrap();
    });
}

#[test]
fn the_window_menu_lies_over_a_window_kept_above() {
    let mut world = World::one_screen();
    let _above = said(&mut world, 7, |object| object.set_above(true));
    let newer = world.program();
    world.show(&newer, SIZE, 8);
    world.settle();
    let (layout, (left, top)) = framed(SIZE);
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.settle();
    let under_bar = (left + 32, top + 32 + layout.bar_rows());
    world.shows_panel(MENU_WIDTH, &menu(false), None, under_bar);
}

#[test]
fn keep_above_from_the_window_menu_is_told_to_the_program_and_lasts_through_minimizing() {
    let mut world = World::one_screen();
    let kept = said(&mut world, 7, window_protocols::client::TitleBar::keep_full);
    assert_eq!(world.ask(&kept, |client| client.above().unwrap()), Some(false));
    // Keep Above is the line before the picture's, which is before Close.
    world.chord(KEY_LEFTALT, KEY_SPACE);
    for _ in 0..3 {
        world.tap(KEY_UP);
    }
    world.tap(KEY_ENTER);
    world.settle();
    assert_eq!(world.ask(&kept, |client| client.above().unwrap()), Some(true));
    let newer = world.program();
    world.show(&newer, SIZE, 8);
    world.settle();
    assert_eq!(in_front(&mut world), 7);
    // Minimized from the menu and brought back from the list, it is
    // still above.
    world.click_title(framed(SIZE).1);
    world.chord(KEY_LEFTALT, KEY_SPACE);
    for _ in 0..5 {
        world.tap(KEY_UP);
    }
    world.tap(KEY_ENTER);
    world.settle();
    assert_eq!(in_front(&mut world), 8);
    world.chord(KEY_LEFTALT, input::abi::KEY_TAB);
    world.settle();
    assert_eq!(in_front(&mut world), 7);
    world.switch();
    assert_eq!(in_front(&mut world), 7);
}

impl World {
    /// Clicks the title bar of the window whose frame's corner is
    /// `corner`.
    fn click_title(&mut self, corner: (i32, i32)) {
        self.click(corner.0 + 100, corner.1 + 10);
        self.settle();
    }
}

/// Drags the point `from` of the frame by `by` and returns the size the
/// program is asked for.
fn drags_edge(from: (i32, i32), by: (i32, i32)) -> (u32, u32) {
    let mut world = World::one_screen();
    let program = said(&mut world, 7, |object| object.aspect(2.0));
    world.point(from.0, from.1);
    world.button(BTN_LEFT, true);
    world.point(from.0 + by.0, from.1 + by.1);
    let (size, _) = world.follow(&program, SIZE, 8);
    world.button(BTN_LEFT, false);
    size
}

#[test]
fn a_window_keeps_its_ratio_while_any_edge_or_corner_is_dragged() {
    let (layout, (left, top)) = framed(SIZE);
    let (right, bottom) = (left + layout.frame.w - 2, top + layout.frame.h - 2);
    let (x, y) = (left + layout.frame.w / 2, top + layout.frame.h / 2);
    assert_eq!(drags_edge((right, y), (64, 0)), (384, 192));
    assert_eq!(drags_edge((left + 2, y), (-64, 0)), (384, 192));
    assert_eq!(drags_edge((x, bottom), (0, 32)), (384, 192));
    assert_eq!(drags_edge((x, top + 1), (0, -32)), (384, 192));
    assert_eq!(drags_edge((right, bottom), (64, 0)), (384, 192));
    assert_eq!(drags_edge((left + 2, bottom), (0, 32)), (384, 192));
    assert_eq!(drags_edge((right, top + 1), (64, 0)), (384, 192));
    assert_eq!(drags_edge((left + 2, top + 1), (0, -32)), (384, 192));
}

#[test]
fn a_maximized_window_of_a_shape_is_the_largest_that_fits_in_the_middle() {
    let mut world = World::one_screen();
    let program = said(&mut world, 7, |object| object.aspect(2.0));
    world.ask(&program, |client| client.maximize(true).unwrap());
    let (size, maximized) = world.follow(&program, SIZE, 8);
    assert_eq!((size, maximized), ((1024, 512), true));
    world.settle();
    let layout = frame_of(size, Shape::Maximized);
    let corner = (0, (768 - layout.frame.h) / 2);
    world.shows_frame(&layout, corner, &look(true));
}

#[test]
fn a_half_tile_that_is_too_tall_holds_the_window_in_its_middle() {
    let mut world = World::one_screen();
    let program = said(&mut world, 7, |object| object.aspect(2.0));
    world.chord(KEY_LEFTMETA, KEY_LEFT);
    let (size, _) = world.follow(&program, SIZE, 8);
    assert_eq!(size, (502, 251));
    world.settle();
    let layout = frame_of(size, Shape::Normal);
    let corner = ((512 - layout.frame.w) / 2, (768 - layout.frame.h) / 2);
    world.shows_frame(&layout, corner, &look(true));
}

#[test]
fn an_edited_window_shows_the_dot_from_its_commit() {
    let mut world = World::one_screen();
    let _edited = said(&mut world, 7, |object| object.hints(bar::EDITED, WindowKind::Normal));
    let (layout, corner) = framed(SIZE);
    world.shows_frame(&layout, corner, &Look { edited: true, ..look(true) });
}

#[test]
fn what_is_selected_in_a_private_window_is_not_the_primary_selection() {
    let mut world = World::one_screen();
    world.middle_click_paste(true);
    let program = world.selecting_window(Kind::Own, 7);
    world.ask(&program, |client| {
        client.hint(|object| object.hints(bar::PRIVATE, WindowKind::Normal)).unwrap();
    });
    world.settle();
    world.types_into(&program);
    world.ask(&program, |client| client.select_primary("secret").unwrap());
    world.ask(&program, |client| {
        client.wait(PATIENCE, |heard| (*heard == Heard::PrimaryOver).then_some(())).unwrap();
    });
}

#[test]
fn a_ratio_outside_what_a_window_keeps_ends_the_connection() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let refused = world.ask(&program, |client| client.hint(|object| object.aspect(100.0)).is_err());
    assert!(refused);
}
