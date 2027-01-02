// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's menus, kept on the screen, and its dialogs: one stays in
//! front of its window and goes with it, and a modal one is fastened
//! under the window's title bar and holds the window's input while it
//! shows.

use display_pattern::pattern;
use input::abi::{
    BTN_LEFT, KEY_A, KEY_D, KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT,
    KEY_RIGHT, KEY_TAB, KEY_UP,
};
use window_frame::theme::{Scheme, Source};
use window_frame::{Bar, Layout, Shape, Theme};
use window_test::{Client, Heard, Surface};

use super::desks::{SUPER_CTRL, chord};
use super::glass::dress;
use super::screens::pixel;
use super::{Program, World, framed, look, middle};
use crate::screens::BACKGROUND;
use crate::settings::Looks;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// The size of a modal dialog's own pixels.
const DIALOG: (u32, u32) = (200, 100);

/// How much of a colour shows through the dim over a window that has a
/// modal dialog showing, of 255.
const SHOWS_THROUGH: u32 = 255 - 110;

/// `colour` under the dim, give or take one for rounding.
pub(super) fn dimmed(shows: [u8; 3], colour: [u8; 3]) -> bool {
    let under = colour.map(|part| u32::from(part) * SHOWS_THROUGH / 255);
    shows.iter().zip(under).all(|(shows, under)| u32::from(*shows).abs_diff(under) <= 1)
}

/// Where the corner of a modal dialog of `size` shows on a window of
/// [`SIZE`] whose frame's corner is at `corner`: under the title bar,
/// in the middle of the window's width.
fn dialog_at(corner: (i32, i32), size: (u32, u32)) -> (u32, u32) {
    let (layout, _) = framed(SIZE);
    let x = corner.0 + layout.content.x + (layout.content.w - size.0 as i32) / 2;
    ((x as u32), (corner.1 + layout.content.y) as u32)
}

/// Which of the program's surfaces has the keyboard.
fn keys(world: &mut World, program: &Program) -> Option<Surface> {
    world.ask(program, Client::keyboard_on).unwrap()
}

/// Whether `heard` is a press or a release of a button, or the pointer
/// coming onto a surface or moving over it.
fn pointed(heard: &Heard) -> bool {
    matches!(heard, Heard::Button { .. } | Heard::Enter(..) | Heard::Motion(..))
}

#[test]
fn a_menu_at_a_screen_s_edge_flips_and_slides_onto_it_and_is_placed_again_when_asked() {
    let mut world = World::one_screen();
    let program = world.program();
    // Moving a popup is xdg-shell's from version 3.
    world.ask(&program, |client| client.speak_xdg_shell_of(3)).unwrap();
    world.show(&program, SIZE, 7);
    let (left, top) = middle(SIZE);
    // Under a button near the window's bottom right corner, a menu
    // taller than the room below and wider than the room to the right
    // shows above the button, slid left to the screen's edge.
    let placed = world.ask(&program, |client| client.menu((450, 400), (300, 190, 20, 10), 21));
    assert_eq!(placed.unwrap(), (1024 - 450 - left as i32, 190 - 400, 450, 400));
    world.settle();
    let corner = (1024 - 450, top - 210);
    for (x, y) in [(0, 0), (449, 399), (225, 200)] {
        assert_eq!(world.colour(corner.0 + x, corner.1 + y), pattern::colour(21, x, y));
    }
    // Asked for under a button where it fits, it shows there.
    let placed = world.ask(&program, |client| client.move_menu((10, 10, 20, 10), 1));
    assert_eq!(placed.unwrap(), (10, 20, 450, 400));
    world.settle();
    assert_eq!(world.colour(left + 10, top + 20), pattern::colour(21, 0, 0));
    // And again near the edge: it flips and slides once more.
    let placed = world.ask(&program, |client| client.move_menu((300, 150, 20, 10), 2));
    assert_eq!(placed.unwrap(), (1024 - 450 - left as i32, 150 - 400, 450, 400));
    world.settle();
    assert_eq!(world.colour(corner.0, top - 250), pattern::colour(21, 0, 0));
}

#[test]
fn a_modal_dialog_shows_under_its_window_s_title_bar_and_dims_the_window() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let dialog = world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    world.settle();
    let (layout, corner) = framed(SIZE);
    let (x, y) = dialog_at(corner, DIALOG);
    // It has no frame: its own pixels are where they are, and around
    // them is the window's content, dimmed.
    for (dx, dy) in [(0, 0), (199, 99), (100, 50)] {
        assert_eq!(world.colour(x + dx, y + dy), pattern::colour(30, dx, dy));
    }
    let (left, top) = middle(SIZE);
    for (dx, dy) in [(0, 0), (8, 150), (319, 199), (100, 100)] {
        let shows = world.colour(left + dx, top + dy);
        assert!(dimmed(shows, pattern::colour(7, dx, dy)), "({dx}, {dy}): {shows:?}");
    }
    // The window's frame is not dimmed, and shows that the person
    // works in the dialog.
    world.shows_frame(&layout, corner, &look(false));
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(dialog)));
    assert!(world.ask(&program, move |client| client.dialog_active(dialog)).unwrap());
    // Once it goes, the window has the keyboard and is not dimmed.
    world.ask(&program, move |client| client.end_dialog(dialog)).unwrap();
    world.settle();
    assert_eq!(world.colour(left + 100, top + 50), pattern::colour(7, 100, 50));
    world.heard(&program, |heard| *heard == Heard::Active(true));
    assert_eq!(keys(&mut world, &program), Some(Surface::Window));
}

#[test]
fn in_high_contrast_a_window_with_a_modal_dialog_is_hatched() {
    let mut world = World::one_screen();
    dress(&mut world, Looks { scheme: Scheme::HighContrast, ..Looks::default() });
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    world.settle();
    let source = Source::built_in();
    let theme = source.theme(source.chosen(Scheme::HighContrast, None, None));
    let layout = Layout::of(&theme, (SIZE.0 as i32, SIZE.1 as i32), Shape::Normal, Bar::Full, None);
    let corner = ((1024 - layout.frame.w) / 2, (768 - layout.frame.h) / 2);
    // Stripes eight pixels apart run down to the left over the content
    // beside the dialog: two black, one white, and the content as it
    // is between them.
    let row = 150;
    for column in 0..16 {
        let (x, y) = (layout.surface.x + column, layout.surface.y + row);
        let shows = world.colour((corner.0 + x) as u32, (corner.1 + y) as u32);
        let wanted = match (x + y).rem_euclid(8) {
            0 | 1 => [0, 0, 0],
            2 => [255, 255, 255],
            _ => pattern::colour(7, column as u32, row as u32),
        };
        assert_eq!(shows, wanted, "({column}, {row})");
    }
}

#[test]
fn a_window_with_a_modal_dialog_hears_no_input_and_a_press_on_it_brings_the_dialog_forward() {
    let mut world = World::one_screen();
    let (program, other) = (world.program(), world.program());
    world.show(&program, SIZE, 7);
    let dialog = world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    // Another program's window shows over both, with the keyboard.
    world.show(&other, SIZE, 8);
    world.heard(&other, |heard| *heard == Heard::Keyboard(true));
    world.settle();
    let (_, corner) = framed(SIZE);
    let (x, y) = dialog_at(corner, DIALOG);
    let (left, top) = middle(SIZE);
    let under = (x + 100 - (left + 32), y + 50 - (top + 32));
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(8, under.0, under.1));
    world.told(&program);
    // A press on the window's content where the other does not cover
    // it: its program hears nothing of the pointer, and the dialog
    // comes forward with the window, with the keyboard.
    world.click(left as i32 + 8, top as i32 + 150);
    world.heard(&other, |heard| *heard == Heard::Keyboard(false));
    world.settle();
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(30, 100, 50));
    let shows = world.colour(left + 100, top + 150);
    assert!(dimmed(shows, pattern::colour(7, 100, 150)), "{shows:?}");
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(dialog)));
    // Keys reach the dialog, and the pointer over the window reaches
    // nothing.
    world.tap(KEY_A);
    world.point(left as i32 + 20, top as i32 + 180);
    world.point(left as i32 + 30, top as i32 + 170);
    world.click(left as i32 + 30, top as i32 + 170);
    let told = world.told(&program);
    assert!(told.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }), "{told:?}");
    assert!(!told.iter().any(pointed), "{told:?}");
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(dialog)));
    // Over the dialog, the pointer is its program's again.
    world.point(x as i32 + 10, y as i32 + 10);
    let told = world.told(&program);
    assert!(told.contains(&Heard::Enter(10.5, 10.5)), "{told:?}");
}

#[test]
fn a_window_moves_and_minimizes_with_its_modal_dialog_and_shows_again_with_it() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let dialog = world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    world.settle();
    // The window's title bar moves the two.
    let (_, (left, top)) = framed(SIZE);
    world.point(left + 100, top + 15);
    world.button(BTN_LEFT, true);
    world.point(left + 50, top);
    world.point(left, top - 35);
    world.button(BTN_LEFT, false);
    world.settle();
    let moved = (left - 100, top - 50);
    let (x, y) = dialog_at(moved, DIALOG);
    assert_eq!(world.colour(x, y), pattern::colour(30, 0, 0));
    assert_eq!(world.colour(x + 199, y + 99), pattern::colour(30, 199, 99));
    let (old_x, old_y) = dialog_at((left, top), DIALOG);
    assert_eq!(world.colour(old_x + 199, old_y + 99), BACKGROUND);
    // Minimized, both go; Alt+Tab shows both again, the dialog with the
    // keyboard.
    world.ask(&program, Client::minimize).unwrap();
    world.settle();
    assert_eq!(world.colour(x + 100, y + 50), BACKGROUND);
    assert_eq!(world.colour((moved.0 + 10) as u32, (moved.1 + 200) as u32), BACKGROUND);
    world.chord(KEY_LEFTALT, KEY_TAB);
    world.settle();
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(30, 100, 50));
    let shows = world.colour((moved.0 + 13) as u32, (moved.1 + 200) as u32);
    assert!(dimmed(shows, pattern::colour(7, 8, 164)), "{shows:?}");
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(dialog)));
}

#[test]
fn a_modal_dialog_of_a_dialog_holds_both_and_each_has_the_keyboard_again_in_turn() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let first = world.ask(&program, |client| client.dialog((240, 140), 30, None, true)).unwrap();
    let second =
        world.ask(&program, move |client| client.dialog((120, 60), 31, Some(first), true)).unwrap();
    world.settle();
    let (_, corner) = framed(SIZE);
    let (x, y) = dialog_at(corner, (240, 140));
    // The second is fastened to the top of the first, in its middle,
    // and the first is dimmed around it.
    assert_eq!(world.colour(x + 60, y), pattern::colour(31, 0, 0));
    assert_eq!(world.colour(x + 179, y + 59), pattern::colour(31, 119, 59));
    let shows = world.colour(x + 10, y + 100);
    assert!(dimmed(shows, pattern::colour(30, 10, 100)), "{shows:?}");
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(second)));
    // A press on the first leaves the keyboard with the second, and
    // reaches no surface.
    world.told(&program);
    world.click(x as i32 + 10, y as i32 + 100);
    let told = world.told(&program);
    assert!(!told.iter().any(pointed), "{told:?}");
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(second)));
    // Each has the keyboard back as the one fastened to it goes.
    world.ask(&program, move |client| client.end_dialog(second)).unwrap();
    world.settle();
    assert_eq!(world.colour(x + 10, y + 100), pattern::colour(30, 10, 100));
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(first)));
    world.ask(&program, move |client| client.end_dialog(first)).unwrap();
    world.settle();
    assert_eq!(keys(&mut world, &program), Some(Surface::Window));
}

#[test]
fn a_modal_dialog_leaves_windowd_s_keys_and_other_programs_windows_working() {
    let mut world = World::one_screen();
    let (other, program) = (world.program(), world.program());
    world.show(&other, SIZE, 8);
    world.show(&program, SIZE, 7);
    let dialog = world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    world.settle();
    // The other program's window, where the dialog's window does not
    // cover it, takes the press and the keyboard.
    let (left, top) = middle(SIZE);
    world.told(&other);
    world.click(left as i32 + 8, top as i32 + 150);
    let heard = world.heard(&other, |heard| matches!(heard, Heard::Button { pressed: true, .. }));
    assert!(heard.contains(&Heard::Keyboard(true)), "{heard:?}");
    world.tap(KEY_A);
    let told = world.told(&other);
    assert!(told.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }), "{told:?}");
    // windowd's own keys work: Alt+Tab goes back to the dialog.
    world.chord(KEY_LEFTALT, KEY_TAB);
    world.heard(&other, |heard| *heard == Heard::Keyboard(false));
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(dialog)));
}

/// Opens a desktop after the first and goes back to the first, as a
/// person does who then carries the window along.
fn second_desktop(world: &mut World) {
    chord(world, &SUPER_CTRL, KEY_D);
    chord(world, &SUPER_CTRL, KEY_LEFT);
}

#[test]
fn a_window_goes_to_another_desktop_with_its_modal_dialog_and_the_dialog_has_the_keyboard() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let dialog = world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    world.settle();
    second_desktop(&mut world);
    // The dialog has the keyboard, so Shift carries the two.
    chord(&mut world, &[KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT], KEY_RIGHT);
    let (_, corner) = framed(SIZE);
    let (x, y) = dialog_at(corner, DIALOG);
    let (left, top) = middle(SIZE);
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(30, 100, 50));
    let shows = world.colour(left + 8, top + 150);
    assert!(dimmed(shows, pattern::colour(7, 8, 150)), "{shows:?}");
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(dialog)));
    // The press on the window's content reaches nothing of it.
    world.told(&program);
    world.click(left as i32 + 8, top as i32 + 150);
    let told = world.told(&program);
    assert!(!told.iter().any(pointed), "{told:?}");
    // Neither is left on the desktop they came from.
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(world.colour(x + 100, y + 50), BACKGROUND);
    assert_eq!(world.colour(left + 8, top + 150), BACKGROUND);
    chord(&mut world, &SUPER_CTRL, KEY_RIGHT);
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(30, 100, 50));
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(dialog)));
}

#[test]
fn super_and_the_arrows_maximize_and_snap_the_window_a_modal_dialog_is_attached_to() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    world.settle();
    // The dialog has the keyboard: the shortcut is the window's.
    world.chord(KEY_LEFTMETA, KEY_UP);
    let heard = world.heard(&program, |heard| matches!(heard, Heard::Size { .. }));
    assert_eq!(heard.last(), Some(&Heard::Size { width: 1024, height: 732, maximized: true }));
    world.chord(KEY_LEFTMETA, KEY_LEFT);
    let heard = world.heard(&program, |heard| *heard == Heard::Snapped(true));
    assert!(heard.contains(&Heard::Snapped(true)), "{heard:?}");
}

#[test]
fn a_shortcut_carries_the_window_a_modal_dialog_is_attached_to_to_the_next_screen() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = world.program();
    world.show(&program, SIZE, 7);
    world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    world.settle();
    let (_, corner) = framed(SIZE);
    let (x, y) = dialog_at(corner, DIALOG);
    let (left, top) = middle(SIZE);
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(30, 100, 50));
    chord(&mut world, &[KEY_LEFTMETA, KEY_LEFTSHIFT], KEY_RIGHT);
    // Neither is on the first screen, and both are on the second.
    assert_eq!(world.colour(x + 100, y + 50), BACKGROUND);
    assert_eq!(world.colour(left + 8, top + 150), BACKGROUND);
    // The dialog is as far across and down the second screen as its
    // window is, under its title bar.
    let carried = (corner.0 * 800 / 1024, corner.1 * 600 / 768);
    let (x, y) = dialog_at(carried, DIALOG);
    assert_eq!(pixel(&mut world, 1, (x as i32, y as i32)), pattern::colour(30, 0, 0));
    assert_eq!(pixel(&mut world, 1, (x as i32 + 199, y as i32 + 99)), pattern::colour(30, 199, 99));
}

#[test]
fn a_dialog_that_is_not_modal_is_in_front_of_its_window_and_comes_forward_with_it() {
    let mut world = World::one_screen();
    let (program, other) = (world.program(), world.program());
    world.show(&program, SIZE, 7);
    world.ask(&program, |client| client.dialog(DIALOG, 30, None, false)).unwrap();
    world.show(&other, SIZE, 8);
    world.settle();
    // The dialog has a frame of its own, over the middle of the window.
    let (window, corner) = framed(SIZE);
    let (own, _) = framed(DIALOG);
    let at = (
        corner.0 + (window.frame.w - own.frame.w) / 2 + own.surface.x,
        corner.1 + (window.frame.h - own.frame.h) / 2 + own.surface.y,
    );
    let (at_x, at_y) = (at.0 as u32, at.1 as u32);
    let (left, top) = middle(SIZE);
    // The other program's window, shown last, is over both.
    let under = (at_x + 100 - (left + 32), at_y + 50 - (top + 32));
    assert_eq!(world.colour(at_x + 100, at_y + 50), pattern::colour(8, under.0, under.1));
    // A press on the window where the other does not cover it brings
    // the window forward, and the dialog in front of it; and neither
    // dims nor holds the other.
    world.click(left as i32 + 8, top as i32 + 150);
    world.settle();
    assert_eq!(world.colour(at_x + 100, at_y + 50), pattern::colour(30, 100, 50));
    assert_eq!(world.colour(left + 8, top + 150), pattern::colour(7, 8, 150));
    // Over the other program's window, the window is behind it again
    // when that is pressed, and the dialog with it.
    world.click(left as i32 + 300, top as i32 + 220);
    world.settle();
    assert_eq!(world.colour(at_x + 100, at_y + 50), pattern::colour(8, under.0, under.1));
}

#[test]
fn a_dialog_of_a_window_at_a_screen_s_edge_is_all_on_the_screen() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let (window, corner) = framed(SIZE);
    let (own, _) = framed(DIALOG);
    // By its title bar, until little of the window is on the screen.
    world.point(corner.0 + 20, corner.1 + 15);
    world.button(BTN_LEFT, true);
    world.point(corner.0 + 100, corner.1 + 15);
    world.point(1000, corner.1 + 15);
    world.button(BTN_LEFT, false);
    world.ask(&program, |client| client.dialog(DIALOG, 30, None, false)).unwrap();
    world.settle();
    let x = (1024 - own.frame.w + own.surface.x) as u32;
    let y = (corner.1 + (window.frame.h - own.frame.h) / 2 + own.surface.y) as u32;
    assert_eq!(world.colour(x, y), pattern::colour(30, 0, 0));
    assert_eq!(world.colour(x + 199, y + 99), pattern::colour(30, 199, 99));
}

#[test]
fn a_dialog_whose_parent_goes_is_a_dialog_of_the_window_the_parent_was_a_dialog_of() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let first = world.ask(&program, |client| client.dialog((240, 140), 30, None, false)).unwrap();
    let second =
        world.ask(&program, move |client| client.dialog(DIALOG, 31, Some(first), true)).unwrap();
    world.settle();
    // The modal dialog is under the title bar of the first.
    world.ask(&program, move |client| client.end_dialog(first)).unwrap();
    world.settle();
    // It is attached to the window now, which it dims.
    let (_, corner) = framed(SIZE);
    let (x, y) = dialog_at(corner, DIALOG);
    let (left, top) = middle(SIZE);
    assert_eq!(world.colour(x + 100, y + 50), pattern::colour(31, 100, 50));
    let shows = world.colour(left + 8, top + 150);
    assert!(dimmed(shows, pattern::colour(7, 8, 150)), "{shows:?}");
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(second)));
}

#[test]
fn a_modal_dialog_whose_parent_goes_with_none_to_take_it_is_a_window_with_a_frame() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 7);
    let dialog = world.ask(&program, |client| client.dialog(DIALOG, 30, None, true)).unwrap();
    world.settle();
    let (_, corner) = framed(SIZE);
    let (x, y) = dialog_at(corner, DIALOG);
    world.ask(&program, Client::close_window).unwrap();
    world.settle();
    // It has a frame of windowd's round its own pixels, which are no
    // longer under the title bar of a window, and nothing dims.
    let layout = Layout::of(&Theme::basic(), (200, 100), Shape::Normal, Bar::Full, None);
    world.shows_own(&layout, (x as i32, y as i32), 30);
    assert!(layout.surface.y > 0);
    assert_eq!(keys(&mut world, &program), Some(Surface::Dialog(dialog)));
}

#[test]
fn a_menu_takes_the_keyboard_from_its_own_program_alone() {
    let mut world = World::one_screen();
    let (program, other) = (world.program(), world.program());
    world.show(&program, SIZE, 7);
    let (left, top) = middle(SIZE);
    world.click(left as i32 + 5, top as i32 + 5);
    world.told(&program);
    world.show(&other, SIZE, 8);
    world.settle();
    assert_eq!(keys(&mut world, &other), Some(Surface::Window));
    // The press it was told of is long over, and the person types elsewhere.
    world.ask(&program, |client| client.popup((100, 80), (0, 0), 21, true)).unwrap_err();
    let done = world.heard(&program, |heard| *heard == Heard::PopupDone);
    assert!(!done.contains(&Heard::Keyboard(true)), "{done:?}");
    assert_eq!(keys(&mut world, &program), None);
    assert_eq!(keys(&mut world, &other), Some(Surface::Window));
}
