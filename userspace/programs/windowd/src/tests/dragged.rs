// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drags between one program's windows (ADR 0844): a drag goes over the
//! windows of the program that started it from a press, is dropped on
//! the one that takes it, and ends with nothing dropped when let go
//! elsewhere, at Escape or when its window goes. One that is for the
//! program's own windows is heard of by no other. Those that go from one
//! program to another are in [`super::across`].

use input::abi::{BTN_LEFT, KEY_ESC};
use window_pointers::Shape;
use window_protocols::drag::OWN_KIND;
use window_test::{Client, Heard, Picture, Surface, Takes};

use super::clipboard::text;
use super::{PATIENCE, Program, World, framed, middle};
use crate::clients::Kind;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// The size of a dialog's own pixels.
const DIALOG: (u32, u32) = (200, 100);

/// Where the middle of the own pixels of a dialog of [`DIALOG`] shows,
/// over the middle of its window of [`SIZE`].
fn dialog_middle() -> (u32, u32) {
    let (window, corner) = framed(SIZE);
    let (own, _) = framed(DIALOG);
    let x = corner.0 + (window.frame.w - own.frame.w) / 2 + own.surface.x;
    let y = corner.1 + (window.frame.h - own.frame.h) / 2 + own.surface.y;
    (x as u32 + DIALOG.0 / 2, y as u32 + DIALOG.1 / 2)
}

/// Whether `heard` is of a drag: the drag's coming, moving, leaving and
/// being dropped on a surface, and what its source hears.
pub(super) fn of_drag(heard: &Heard) -> bool {
    matches!(
        heard,
        Heard::DragEnter(..)
            | Heard::DragMotion(..)
            | Heard::DragLeave
            | Heard::Dropped
            | Heard::DropPerformed
            | Heard::DragFinished
            | Heard::CopyOver
    )
}

/// Whether `heard` is the pointer's or a drag's over a surface.
fn pointed(heard: &Heard) -> bool {
    of_drag(heard) || matches!(heard, Heard::Enter(..) | Heard::Motion(..) | Heard::Button { .. })
}

/// `heard` with the place it names cut to whole points: a place is told
/// in 256ths, from the middle of a pixel.
fn whole(heard: Heard) -> Heard {
    match heard {
        Heard::DragEnter(x, y) => Heard::DragEnter(x.floor(), y.floor()),
        Heard::DragMotion(x, y) => Heard::DragMotion(x.floor(), y.floor()),
        other => other,
    }
}

impl World {
    /// Presses the left button at (`x`, `y`), over a surface of
    /// `program`'s, and has the program start a drag of `text` from
    /// `dialog`, or from its window, with that press.
    fn drags_from(
        &mut self,
        program: &Program,
        (x, y): (u32, u32),
        dialog: Option<usize>,
        text: &'static str,
    ) {
        self.holds_button(program, (x, y));
        self.ask(program, move |client| match dialog {
            Some(dialog) => client.drag_from_dialog(dialog, text).unwrap(),
            None => client.drag(text).unwrap(),
        });
    }

    /// Presses the left button at (`x`, `y`), over a surface of
    /// `program`'s, which hears of it.
    fn holds_button(&mut self, program: &Program, (x, y): (u32, u32)) {
        self.point(x as i32, y as i32);
        self.button(BTN_LEFT, true);
        self.ask(program, move |client| {
            let press = |heard: &Heard| matches!(heard, Heard::Button { pressed: true, .. });
            client.wait(PATIENCE, |heard| press(heard).then_some(())).unwrap();
        });
    }

    /// As [`World::drags_from`], from the program's window and with data of
    /// each of `kinds`, which is the text "carried", and with `picture`
    /// under the pointer.
    pub(super) fn drags_as(
        &mut self,
        program: &Program,
        at: (u32, u32),
        (kinds, picture): (&'static [&'static str], Option<Picture>),
    ) {
        self.holds_button(program, at);
        // The desktop has read it with the answer: the pointer that moves on
        // before that carries nothing.
        self.ask(program, move |client| {
            client.drag_as(kinds, "carried", picture).unwrap();
            client.caught_up().unwrap();
        });
    }

    /// The next thing of a drag `program` hears, with its place in
    /// whole points, once the desktop has read what the program answered
    /// to it: a drop before it has the answer finds a window that takes
    /// nothing.
    pub(super) fn next_of_drag(&mut self, program: &Program) -> Heard {
        let heard = self.ask(program, |client| {
            let heard = client.wait(PATIENCE, |heard| of_drag(heard).then(|| heard.clone()));
            client.caught_up().unwrap();
            heard.unwrap()
        });
        whole(heard)
    }

    /// Which of `program`'s surfaces its drag last came onto.
    fn drag_came_onto(&mut self, program: &Program) -> Option<Surface> {
        self.ask(program, Client::drag_came_onto).unwrap()
    }
}

#[test]
fn a_drag_goes_over_the_program_s_own_windows_and_is_dropped_on_the_one_that_takes_it() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    world.ask(&program, |client| client.dialog(DIALOG, 30, None, false)).unwrap();
    world.settle();
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "carried");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    assert_eq!(world.drag_came_onto(&program), Some(Surface::Window));
    // Onto the dialog, another window of the program's.
    let (x, y) = dialog_middle();
    world.point(x as i32, y as i32);
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(100.0, 50.0));
    assert_eq!(world.drag_came_onto(&program), Some(Surface::Dialog(0)));
    world.point(x as i32 + 1, y as i32);
    assert_eq!(world.next_of_drag(&program), Heard::DragMotion(101.0, 50.0));
    // The keyboard stays with the window pressed on.
    assert_eq!(world.ask(&program, Client::keyboard_on).unwrap(), Some(Surface::Window));
    world.button(BTN_LEFT, false);
    assert_eq!(world.next_of_drag(&program), Heard::Dropped);
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    assert_eq!(world.next_of_drag(&program), Heard::DropPerformed);
    assert_eq!(world.next_of_drag(&program), Heard::DragFinished);
    // It goes to the one dropped on, for what that may ask.
    assert_eq!(world.ask(&program, Client::keyboard_on).unwrap(), Some(Surface::Dialog(0)));
    // The clipboard holds nothing of it.
    assert_eq!(world.clipboard_told(&program), None);
}

#[test]
fn another_program_s_window_hears_nothing_of_a_drag_for_the_program_s_own() {
    let mut world = World::one_screen();
    let dragging = world.window_of(Kind::Own, 7);
    let other = world.window_of(Kind::Own, 8);
    // The other's window shows 32 points further right and down, over
    // the first; the first comes in front as it is pressed on.
    let (left, top) = middle(SIZE);
    world.drags_as(&dragging, (left + 4, top + 100), (&[OWN_KIND], None));
    assert_eq!(world.next_of_drag(&dragging), Heard::DragEnter(4.0, 100.0));
    world.told(&other);
    world.point(left as i32 + 348, top as i32 + 228);
    assert_eq!(world.next_of_drag(&dragging), Heard::DragLeave);
    let heard = world.told(&other);
    assert!(!heard.iter().any(pointed), "{heard:?}");
    // Let go there, the drag is dropped nowhere, and the pointer is the
    // other's window's again: the release is no window's.
    world.button(BTN_LEFT, false);
    assert_eq!(world.next_of_drag(&dragging), Heard::DropPerformed);
    world.copy_is_over(&dragging);
    let heard = world.told(&other);
    assert!(heard.iter().any(|heard| matches!(heard, Heard::Enter(..))), "{heard:?}");
    let no_button = |heard: &Heard| of_drag(heard) || matches!(heard, Heard::Button { .. });
    assert!(!heard.iter().any(no_button), "{heard:?}");
}

#[test]
fn a_drag_let_go_over_no_window_is_said_to_be_let_go_and_canceled() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "carried");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    world.point(5, 5);
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    world.button(BTN_LEFT, false);
    assert_eq!(world.next_of_drag(&program), Heard::DropPerformed);
    assert_eq!(world.next_of_drag(&program), Heard::CopyOver);
}

#[test]
fn escape_cancels_a_drag_and_reaches_no_window() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "carried");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    world.tap(KEY_ESC);
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    assert_eq!(world.next_of_drag(&program), Heard::CopyOver);
    world.button(BTN_LEFT, false);
    let heard = world.told(&program);
    let escape =
        |heard: &Heard| matches!(heard, Heard::Key { code, .. } if *code == u32::from(KEY_ESC));
    assert!(!heard.iter().any(|heard| escape(heard) || of_drag(heard)), "{heard:?}");
}

#[test]
fn a_drag_ends_when_the_window_it_started_from_goes() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    world.ask(&program, |client| client.dialog(DIALOG, 30, None, false)).unwrap();
    world.settle();
    world.drags_from(&program, dialog_middle(), Some(0), "carried");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(100.0, 50.0));
    let (left, top) = middle(SIZE);
    world.point(left as i32 + 4, top as i32 + 10);
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    world.ask(&program, |client| client.end_dialog(0)).unwrap();
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    assert_eq!(world.next_of_drag(&program), Heard::CopyOver);
    // The button's release is the window's, as the pointer is again.
    world.button(BTN_LEFT, false);
    world.heard(&program, |heard| matches!(heard, Heard::Button { pressed: false, .. }));
}

#[test]
fn a_drag_with_no_button_held_for_the_program_is_refused() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    assert_eq!(world.clipboard_told(&program), None);
    world.ask(&program, |client| client.drag("carried off").unwrap());
    world.copy_is_over(&program);
    // Nor with the serial of a press whose button went up.
    let (left, top) = middle(SIZE);
    world.click(left as i32 + 4, top as i32 + 10);
    world.ask(&program, |client| {
        let release = |heard: &Heard| matches!(heard, Heard::Button { pressed: false, .. });
        client.wait(PATIENCE, |heard| release(heard).then_some(())).unwrap();
        client.drag("too late").unwrap();
    });
    world.copy_is_over(&program);
    // The clipboard holds nothing of either, and the program goes on.
    world.copies(&program, "copied instead");
    assert_eq!(world.clipboard_told(&program), text());
    assert_eq!(world.pastes_own(&program).as_deref(), Some("copied instead"));
}

#[test]
fn a_second_drag_while_one_runs_is_refused_and_the_first_goes_on() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "first");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    world.ask(&program, |client| client.drag("second").unwrap());
    assert_eq!(world.next_of_drag(&program), Heard::CopyOver);
    world.point(left as i32 + 20, top as i32 + 10);
    assert_eq!(world.next_of_drag(&program), Heard::DragMotion(20.0, 10.0));
    world.button(BTN_LEFT, false);
    assert_eq!(world.next_of_drag(&program), Heard::Dropped);
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    assert_eq!(world.next_of_drag(&program), Heard::DropPerformed);
    assert_eq!(world.next_of_drag(&program), Heard::DragFinished);
}

#[test]
fn a_drag_let_go_over_a_window_that_takes_no_kind_of_it_is_canceled() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    world.ask(&program, |client| client.answer_drags(Takes::Nothing)).unwrap();
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "carried");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    world.button(BTN_LEFT, false);
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    assert_eq!(world.next_of_drag(&program), Heard::CopyOver);
}

#[test]
fn a_drop_stays_taken_when_the_window_s_word_that_it_takes_nothing_comes_after() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    world.ask(&program, |client| client.answer_drags(Takes::NothingTooLate)).unwrap();
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "carried");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    world.button(BTN_LEFT, false);
    assert_eq!(world.next_of_drag(&program), Heard::Dropped);
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    assert_eq!(world.next_of_drag(&program), Heard::DropPerformed);
    assert_eq!(world.next_of_drag(&program), Heard::DragFinished);
}

#[test]
fn a_drag_whose_source_is_destroyed_ends_and_the_pointer_is_the_window_s_again() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "carried");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    world.ask(&program, Client::destroy_drag).unwrap();
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    world.heard(&program, |heard| matches!(heard, Heard::Enter(..)));
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::Default));
    // The release is the window's, and so is a press after it.
    world.button(BTN_LEFT, false);
    world.heard(&program, |heard| matches!(heard, Heard::Button { pressed: false, .. }));
    world.click(left as i32 + 4, top as i32 + 10);
    world.heard(&program, |heard| matches!(heard, Heard::Button { pressed: true, .. }));
}

#[test]
fn a_drag_ends_when_its_program_disconnects() {
    let mut world = World::one_screen();
    let under = world.window_of(Kind::Own, 8);
    let dragging = world.window_of(Kind::Own, 7);
    // The dragging program's window is in front, 32 points further
    // right and down than the other's.
    let (left, top) = middle(SIZE);
    world.drags_from(&dragging, (left + 36, top + 42), None, "carried");
    assert_eq!(world.next_of_drag(&dragging), Heard::DragEnter(4.0, 10.0));
    world.told(&under);
    drop(dragging);
    world.heard(&under, |heard| matches!(heard, Heard::Enter(..)));
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::Default));
    world.button(BTN_LEFT, false);
    world.click(left as i32 + 36, top as i32 + 42);
    world.heard(&under, |heard| matches!(heard, Heard::Button { pressed: true, .. }));
}

#[test]
fn a_drag_by_the_serial_of_another_program_s_press_is_refused() {
    let mut world = World::one_screen();
    let pressed = world.window_of(Kind::Own, 7);
    let other = world.window_of(Kind::Own, 8);
    // The other's window shows further right and down; the pressed one
    // comes in front as it is pressed on.
    let (left, top) = middle(SIZE);
    world.point(left as i32 + 4, top as i32 + 100);
    world.button(BTN_LEFT, true);
    let serial = world.ask(&pressed, |client| {
        let press = |heard: &Heard| matches!(heard, Heard::Button { pressed: true, .. });
        client.wait(PATIENCE, |heard| press(heard).then_some(())).unwrap();
        client.input_serial().unwrap()
    });
    world.ask(&other, move |client| client.drag_answering("taken", serial)).unwrap();
    world.copy_is_over(&other);
    // The press is still the pressed program's, and so is its release.
    world.button(BTN_LEFT, false);
    let heard =
        world.heard(&pressed, |heard| matches!(heard, Heard::Button { pressed: false, .. }));
    assert!(!heard.iter().any(of_drag), "{heard:?}");
}

#[test]
fn the_pointer_shows_what_a_drop_would_do_while_a_drag_runs() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "carried");
    assert_eq!(world.next_of_drag(&program), Heard::DragEnter(4.0, 10.0));
    world.settle();
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::Move));
    // Each answer changes the shape with no motion. A copy has no
    // drawing of its own and shows as the arrow.
    for (takes, shape) in [
        (Takes::Copy, Shape::Default),
        (Takes::Nothing, Shape::NotAllowed),
        (Takes::Move, Shape::Move),
        (Takes::Ask, Shape::Default),
    ] {
        world.ask(&program, move |client| client.answer_drags(takes)).unwrap();
        world.settle();
        assert_eq!(world.desktop.pointer_shape(), Some(shape), "{takes:?}");
    }
    world.point(5, 5);
    world.settle();
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::NotAllowed));
    world.button(BTN_LEFT, false);
    world.settle();
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::Default));
}

#[test]
fn the_pointer_is_as_before_when_escape_ends_a_drag() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    world.ask(&program, |client| client.answer_drags(Takes::Nothing)).unwrap();
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 10), None, "carried");
    world.settle();
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::NotAllowed));
    world.tap(KEY_ESC);
    world.settle();
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::Default));
    world.button(BTN_LEFT, false);
}

#[test]
fn a_window_that_goes_from_under_a_still_drag_leaves_it_over_nothing() {
    let mut world = World::one_screen();
    let program = world.window_of(Kind::Own, 7);
    // A dialog wider than its window, so that it shows beside it.
    world.ask(&program, |client| client.dialog((420, 100), 30, None, false)).unwrap();
    world.settle();
    let (left, top) = middle(SIZE);
    world.drags_from(&program, (left + 4, top + 180), None, "carried");
    let (x, y) = (left - 30, dialog_middle().1);
    world.point(x as i32, y as i32);
    world.settle();
    // The program takes the drag as it reads that it came.
    assert_eq!(world.drag_came_onto(&program), Some(Surface::Dialog(0)));
    world.settle();
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::Move));
    world.told(&program);
    world.ask(&program, |client| client.end_dialog(0)).unwrap();
    assert_eq!(world.next_of_drag(&program), Heard::DragLeave);
    world.settle();
    assert_eq!(world.desktop.pointer_shape(), Some(Shape::NotAllowed));
    world.button(BTN_LEFT, false);
}
