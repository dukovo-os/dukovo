// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures of the screen (ADR 1211): what a Print key, desktopd and a
//! window's menu take, which windows are left out, and when nothing is
//! taken.

use std::sync::Arc;

use display_pattern::pattern;
use input::abi::{
    BTN_LEFT, KEY_A, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFTALT, KEY_LEFTMETA, KEY_SPACE, KEY_SYSRQ,
    KEY_TAB, KEY_UP,
};
use smithay::utils::Rectangle;
use window_protocols::client::SceneTarget;
use window_protocols::shell::edge::{LEFT, TOP};
use window_protocols::shell::{SceneKind, Shot, WHOLE};
use window_test::panels::{Ink, Layer, Lies};
use window_test::{Client, Heard};

use super::desktopd::Desktopd;
use super::glass::dress;
use super::moving::{own_corner, window_at};
use super::{Program, World, framed, middle};
use crate::clients::Kind;
use crate::screen_picture::marking::{Marking, Thing, Way};
use crate::screen_picture::taking::Pixels;
use crate::screen_picture::{Taken, WAITING_MOST};
use crate::screens::BACKGROUND;
use crate::settings::Looks;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// A second, in the clock's nanoseconds.
const SECOND_NS: u64 = 1_000_000_000;

/// The colour of `pixels` at (`x`, `y`), and how much it covers.
pub(super) fn at(pixels: &Pixels, (x, y): (u32, u32)) -> ([u8; 3], u8) {
    let at = ((y * pixels.size.0 + x) * 4) as usize;
    let pixel = &pixels.bytes[at..at + 4];
    ([pixel[2], pixel[1], pixel[0]], pixel[3])
}

impl World {
    /// A desktop of one screen with a window of [`SIZE`] in its middle.
    fn with_window(kind: Kind) -> (World, Program) {
        let mut world = World::one_screen();
        let program = world.program_as(kind);
        world.show(&program, SIZE, 7);
        world.settle();
        (world, program)
    }

    /// The one picture that was taken since this was last asked.
    pub(super) fn picture(&mut self) -> Taken {
        self.settle();
        let mut taken = self.desktop.take_pictures();
        assert_eq!(taken.len(), 1);
        taken.remove(0)
    }

    /// Fails if any picture was taken.
    pub(super) fn takes_none_yet(&mut self) {
        self.settle();
        assert!(self.desktop.take_pictures().is_empty());
    }

    /// Fails if any picture was taken or the person marks one.
    pub(super) fn takes_nothing(&mut self) {
        self.takes_none_yet();
        assert!(self.desktop.picturing().0.is_none());
    }

    fn marks(&self) -> bool {
        self.desktop.picturing().0.is_some()
    }
}

/// Has `program` say that its window's contents are private.
pub(super) fn hide(world: &mut World, program: &Program) {
    world.ask(program, |client| {
        let private = window_protocols::title_bar::bar::PRIVATE;
        let kind = window_protocols::title_bar::Kind::Normal;
        client.hint(|object| object.hints(private, kind)).unwrap();
    });
    world.settle();
}

#[test]
fn print_dims_the_screen_and_enter_takes_all_of_it_as_it_was() {
    let (mut world, _program) = World::with_window(Kind::Own);
    let (left, top) = middle(SIZE);
    world.tap(KEY_SYSRQ);
    world.settle();
    assert!(world.marks());
    let dimmed = world.colour(5, 700);
    assert!(dimmed.iter().zip(BACKGROUND).all(|(now, was)| *now < was), "{dimmed:?}");
    // The window under the pointer, which a press takes, is lit.
    assert_eq!(world.colour(left + 9, top + 9), pattern::colour(7, 9, 9));
    world.point(5, 700);
    world.settle();
    assert_ne!(world.colour(left + 9, top + 9), pattern::colour(7, 9, 9));

    world.tap(KEY_ENTER);
    let taken = world.picture();
    assert_eq!((taken.pixels.size, taken.left_out), ((1024, 768), 0));
    assert_eq!(at(&taken.pixels, (5, 700)), (BACKGROUND, 255));
    assert_eq!(at(&taken.pixels, (left + 9, top + 9)), (pattern::colour(7, 9, 9), 255));
    assert!(!world.marks());
    assert_eq!(world.colour(5, 700), BACKGROUND);
}

/// Where a place of the window in front is, from the corner of its own pixels.
const IN_FRONT: (u32, u32) = (OVER.0 as u32, 90);

/// How far the window in front lies from the one it covers a part of.
const OVER: (i32, i32) = (100, 30);

/// Two windows, the one in front over a part of the other.
struct Overlapping {
    behind: Program,
    _front: Program,
    /// A place of the one behind that shows, and the one [`IN_FRONT`] names.
    places: [(u32, u32); 2],
    /// Where that is from the corner of the one behind.
    under: (u32, u32),
}

fn overlapping(world: &mut World) -> Overlapping {
    let (behind, front) = ((40, 40), (40 + OVER.0, 40 + OVER.1));
    let (program, other) = (window_at(world, behind, 7), window_at(world, front, 8));
    let [own, over] = [behind, front].map(own_corner).map(|at| (at.0 as u32, at.1 as u32));
    let place = (over.0 + IN_FRONT.0, over.1 + IN_FRONT.1);
    Overlapping {
        behind: program,
        _front: other,
        places: [(own.0 + 9, own.1 + 9), place],
        under: (place.0 - own.0, place.1 - own.1),
    }
}

#[test]
fn a_window_that_another_covers_is_lit_whole_and_its_picture_is_what_the_person_saw() {
    let mut world = World::one_screen();
    let Overlapping { behind, places: [first, second], under, .. } = &overlapping(&mut world);
    let (first, second, under) = (*first, *second, *under);
    world.tap(KEY_SYSRQ);
    let (raised, in_front) =
        (pattern::colour(7, under.0, under.1), pattern::colour(8, IN_FRONT.0, IN_FRONT.1));
    for ((x, y), shows) in [(first, raised), (second, in_front)] {
        world.point(x as i32, y as i32);
        world.settle();
        assert_eq!(world.colour(second.0, second.1), shows);
    }
    // Its program draws on while the person looks at what they take.
    world.point(first.0 as i32, first.1 as i32);
    world.settle();
    world.ask(behind, |client| client.show(SIZE, 9).unwrap());
    world.click(first.0 as i32, first.1 as i32);
    let taken = world.picture();
    let (layout, _) = framed(SIZE);
    let own = (layout.surface.x - layout.frame.x, layout.surface.y - layout.frame.y);
    let place = (own.0 as u32 + under.0, own.1 as u32 + under.1);
    assert_eq!(at(&taken.pixels, place), (pattern::colour(7, under.0, under.1), 255));
}

#[test]
fn a_private_window_that_another_covers_is_not_raised_over_it() {
    let mut world = World::one_screen();
    let Overlapping { behind, places: [first, second], under, .. } = &overlapping(&mut world);
    let (first, second, under) = (*first, *second, *under);
    hide(&mut world, behind);
    world.tap(KEY_SYSRQ);
    world.point(first.0 as i32, first.1 as i32);
    world.settle();
    let shows = world.colour(second.0, second.1);
    assert_ne!(shows, pattern::colour(7, under.0, under.1));
    assert!(
        shows.iter().zip(pattern::colour(8, IN_FRONT.0, IN_FRONT.1)).all(|(now, was)| *now <= was),
        "{shows:?}"
    );
}

#[test]
fn a_drag_takes_the_part_it_went_over() {
    let (mut world, _program) = World::with_window(Kind::Own);
    let (left, top) = middle(SIZE);
    world.tap(KEY_SYSRQ);
    world.point(left as i32 + 10, top as i32 + 10);
    world.button(BTN_LEFT, true);
    world.point(left as i32 + 110, top as i32 + 60);
    world.button(BTN_LEFT, false);
    let Pixels { size, .. } = world.picture().pixels;
    assert_eq!(size, (100, 50));
}

#[test]
fn no_program_hears_a_key_or_the_pointer_while_the_person_marks() {
    let (mut world, program) = World::with_window(Kind::Own);
    let (left, top) = middle(SIZE);
    world.point(left as i32 + 5, top as i32 + 5);
    world.told(&program);
    world.tap(KEY_SYSRQ);
    world.tap(KEY_A);
    world.point(left as i32 + 50, top as i32 + 50);
    world.settle();
    world.tap(KEY_ESC);
    world.takes_nothing();
    let heard = world.told(&program);
    assert!(!heard.iter().any(|heard| matches!(heard, Heard::Key { .. })), "{heard:?}");
    world.tap(KEY_A);
    let heard = world.told(&program);
    assert!(heard.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }), "{heard:?}");
}

#[test]
fn super_print_takes_the_screen_at_once() {
    let (mut world, _program) = World::with_window(Kind::Own);
    world.chord(KEY_LEFTMETA, KEY_SYSRQ);
    assert!(!world.marks());
    assert_eq!(world.picture().pixels.size, (1024, 768));
}

#[test]
fn alt_print_takes_the_window_worked_in_with_its_frame_and_clear_corners() {
    let (mut world, _program) = World::with_window(Kind::Own);
    world.chord(KEY_LEFTALT, KEY_SYSRQ);
    let taken = world.picture();
    let (layout, _) = framed(SIZE);
    assert_eq!(taken.pixels.size, (layout.frame.w as u32, layout.frame.h as u32));
    assert_eq!(at(&taken.pixels, (0, 0)).1, 0);
    let own = (layout.surface.x - layout.frame.x, layout.surface.y - layout.frame.y);
    let place = (own.0 as u32 + 9, own.1 as u32 + 9);
    assert_eq!(at(&taken.pixels, place), (pattern::colour(7, 9, 9), 255));
}

#[test]
fn a_private_window_and_an_elevated_one_are_a_plate_in_a_picture_and_none_of_their_own() {
    for (kind, private) in [(Kind::Own, true), (Kind::Elevated, false)] {
        let (mut world, program) = World::with_window(kind);
        if private {
            hide(&mut world, &program);
        }
        let (left, top) = middle(SIZE);
        world.chord(KEY_LEFTMETA, KEY_SYSRQ);
        let taken = world.picture();
        assert_eq!(taken.left_out, 1);
        let plate = at(&taken.pixels, (left + 9, top + 9));
        assert_eq!(plate.1, 255);
        for (x, y) in [(9, 9), (300, 20), (20, 180)] {
            assert_eq!(at(&taken.pixels, (left + x, top + y)), plate, "({x}, {y})");
        }
        // The screen itself shows it as ever.
        assert_eq!(world.colour(left + 9, top + 9), pattern::colour(7, 9, 9));

        world.chord(KEY_LEFTALT, KEY_SYSRQ);
        world.takes_nothing();
        world.tap(KEY_SYSRQ);
        world.tap(KEY_TAB);
        world.tap(KEY_DOWN);
        world.tap(KEY_ENTER);
        world.takes_nothing();
    }
}

#[test]
fn a_view_of_the_desktop_s_is_taken_as_it_shows_with_the_plates_where_the_windows_are() {
    let (mut world, _elevated) = World::with_window(Kind::Elevated);
    // One in front of the other: in its own place that is covered whole.
    let front = world.program();
    world.show(&front, (600, 400), 9);
    world.settle();
    let desktopd = Desktopd::on(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let scene = desktopd.shell.scene(&output, SceneKind::Spread).unwrap();
    let frame = framed(SIZE).0.frame;
    let place = (40, 60, frame.w as u32, frame.h as u32);
    let list = desktopd.list(&mut world);
    let window = list.windows.iter().find(|window| window.elevated).unwrap().id;
    scene.set_target(SceneTarget { window, place, strength: WHOLE }, &desktopd.windows).unwrap();
    scene.commit(0).unwrap();
    desktopd.catches_up(&mut world);
    world.settle();
    let own = {
        let surface = framed(SIZE).0.surface;
        (40 + (surface.x - frame.x) as u32, 60 + (surface.y - frame.y) as u32)
    };
    assert_eq!(world.colour(own.0 + 9, own.1 + 9), pattern::colour(7, 9, 9));

    world.chord(KEY_LEFTMETA, KEY_SYSRQ);
    let taken = world.picture();
    assert_eq!(taken.left_out, 1);
    let plate = at(&taken.pixels, (own.0 + 9, own.1 + 9));
    for (x, y) in [(300, 20), (20, 180)] {
        assert_eq!(at(&taken.pixels, (own.0 + x, own.1 + y)), plate, "({x}, {y})");
    }
    // The other has no place in the view.
    assert_eq!(at(&taken.pixels, (512, 384)), (BACKGROUND, 255));

    // The person marks a window where the view has it.
    world.point(own.0 as i32 + 50, own.1 as i32 + 50);
    world.tap(KEY_SYSRQ);
    world.tap(KEY_TAB);
    let (marking, _) = world.desktop.picturing();
    let marking = marking.unwrap();
    let frames: Vec<_> = marking.windows().iter().map(|seen| seen.frame).collect();
    assert_eq!(frames, [Rectangle::new((40, 60).into(), (frame.w, frame.h).into())]);
    assert_eq!(marking.lit(), Some(Thing::Window(0)));
}

#[test]
fn the_glass_of_a_frame_over_a_window_that_is_left_out_shows_nothing_of_it() {
    // The same but for what the window behind shows, which is private.
    let pictures = [7, 9].map(|seed| {
        let mut world = World::one_screen();
        dress(&mut world, Looks { glass: true, ..Looks::default() });
        let behind = world.program();
        world.show(&behind, SIZE, seed);
        hide(&mut world, &behind);
        let front = world.program();
        world.show(&front, SIZE, 5);
        world.settle();
        world.chord(KEY_LEFTMETA, KEY_SYSRQ);
        let screen = world.picture();
        assert_eq!(screen.left_out, 1);
        world.chord(KEY_LEFTALT, KEY_SYSRQ);
        [screen.pixels.bytes, world.picture().pixels.bytes]
    });
    // Compared apart, as a failure would print every pixel of four.
    let same = pictures[0] == pictures[1];
    assert!(same, "the pictures tell what the private window shows");
}

#[test]
fn a_panel_over_a_window_is_neither_in_front_as_the_person_marks_it_nor_in_its_picture() {
    let (mut world, _program) = World::with_window(Kind::Own);
    let (left, top) = middle(SIZE);
    let desktopd = Desktopd::on(&mut world);
    let margin = [top as i32, 0, 0, left as i32];
    let over = Lies { size: (40, 40), edges: TOP | LEFT, margin, reserve: 0 };
    let show = move |client: &mut Client| client.show_panel(0, Layer::Top, over, Ink::Pattern(3));
    world.ask(&desktopd.program, show).unwrap();
    world.settle();
    assert_eq!(world.colour(left + 9, top + 9), pattern::colour(3, 9, 9));

    world.point(left as i32 + 200, top as i32 + 150);
    world.tap(KEY_SYSRQ);
    world.tap(KEY_TAB);
    world.settle();
    assert_eq!(world.colour(left + 9, top + 9), pattern::colour(7, 9, 9));
    world.tap(KEY_ENTER);
    let taken = world.picture();
    let (layout, _) = framed(SIZE);
    let own = (layout.surface.x - layout.frame.x, layout.surface.y - layout.frame.y);
    let place = (own.0 as u32 + 9, own.1 as u32 + 9);
    assert_eq!(at(&taken.pixels, place), (pattern::colour(7, 9, 9), 255));
}

#[test]
fn a_private_window_s_own_menu_takes_it_with_its_contents() {
    let (mut world, program) = World::with_window(Kind::Own);
    hide(&mut world, &program);
    world.chord(KEY_LEFTALT, KEY_SPACE);
    world.tap(KEY_UP);
    world.tap(KEY_UP);
    world.tap(KEY_ENTER);
    let taken = world.picture();
    let (layout, _) = framed(SIZE);
    let own = (layout.surface.x - layout.frame.x, layout.surface.y - layout.frame.y);
    let place = (own.0 as u32 + 9, own.1 as u32 + 9);
    assert_eq!(at(&taken.pixels, place), (pattern::colour(7, 9, 9), 255));
}

#[test]
fn a_locked_session_has_no_picture_taken_and_one_that_locks_ends_the_marking() {
    let (mut world, _program) = World::with_window(Kind::Own);
    world.tap(KEY_SYSRQ);
    assert!(world.marks());
    let now = world.now();
    world.desktop.lock(true, now);
    world.takes_nothing();
    world.tap(KEY_SYSRQ);
    world.chord(KEY_LEFTMETA, KEY_SYSRQ);
    world.chord(KEY_LEFTALT, KEY_SYSRQ);
    world.takes_nothing();
}

#[test]
fn a_second_print_while_the_person_marks_is_passed_over() {
    let (mut world, _program) = World::with_window(Kind::Own);
    world.tap(KEY_SYSRQ);
    world.tap(KEY_TAB);
    world.tap(KEY_SYSRQ);
    world.chord(KEY_LEFTMETA, KEY_SYSRQ);
    assert_eq!(world.desktop.picturing().0.map(Marking::way), Some(Way::Window));
    assert!(world.desktop.take_pictures().is_empty());
}

#[test]
fn in_five_seconds_the_desktop_goes_on_and_then_the_person_marks_again() {
    let (mut world, program) = World::with_window(Kind::Own);
    world.tap(KEY_SYSRQ);
    for _ in 0..3 {
        world.tap(KEY_TAB);
    }
    world.tap(KEY_ENTER);
    assert!(!world.marks());
    assert_eq!(world.desktop.picturing().1, Some(5));
    world.tap(KEY_A);
    let heard = world.told(&program);
    assert!(heard.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }), "{heard:?}");
    world.kernel.borrow_mut().pass(2 * SECOND_NS);
    world.settle();
    assert_eq!(world.desktop.picturing().1, Some(3));
    world.kernel.borrow_mut().pass(3 * SECOND_NS);
    world.settle();
    assert!(world.marks());
    assert!(world.desktop.take_pictures().is_empty());
}

#[test]
fn desktopd_takes_a_picture_with_the_serial_of_a_press_and_with_no_other() {
    let (mut world, _program) = World::with_window(Kind::Own);
    let desktopd = Desktopd::on(&mut world);
    let serial = desktopd.serial(&mut world);
    desktopd.shell.take_picture(Shot::Screen, serial.wrapping_add(1000)).unwrap();
    desktopd.catches_up(&mut world);
    world.takes_nothing();
    desktopd.shell.take_picture(Shot::Part, serial).unwrap();
    desktopd.catches_up(&mut world);
    assert!(world.marks());
}

#[test]
fn a_program_that_pastes_is_offered_the_picture_that_was_taken() {
    let (mut world, _program) = World::with_window(Kind::Own);
    let program = world.window_of(Kind::Own, 5);
    assert_eq!(world.clipboard_told(&program), None);
    world.desktop.copy_picture(Arc::new(vec![1, 2, 3]));
    assert_eq!(world.clipboard_told(&program), Some(vec!["image/png".to_owned()]));
}

#[test]
fn no_more_pictures_wait_to_be_saved_than_may() {
    let (mut world, _program) = World::with_window(Kind::Own);
    for _ in 0..WAITING_MOST + 2 {
        world.chord(KEY_LEFTMETA, KEY_SYSRQ);
    }
    assert_eq!(world.desktop.take_pictures().len(), WAITING_MOST);
}

/// Has a program that drives the desktop press each of `keys`, and let go.
#[cfg(feature = "test-input")]
pub(super) fn drives_keys(
    world: &mut World,
    tester: &super::test_input::Tester,
    keys: &'static [u16],
) {
    let done = super::test_input::send(world, tester, move |driver| {
        for key in keys {
            driver.input().key(u32::from(*key), true).unwrap();
            driver.input().key(u32::from(*key), false).unwrap();
        }
    });
    done.unwrap();
    world.settle();
}

#[cfg(feature = "test-input")]
#[test]
fn what_the_person_marks_no_program_that_drives_the_desktop_takes_or_ends() {
    use input::abi::KEY_RIGHT;

    let (mut world, _program, tester) = super::test_input::with_window();
    world.tap(KEY_SYSRQ);
    world.settle();
    let says = world.desktop.picturing().0.unwrap().says();
    drives_keys(&mut world, &tester, &[KEY_RIGHT, KEY_TAB, KEY_ENTER, KEY_ESC]);
    let done = super::test_input::send(&mut world, &tester, |driver| {
        for (x, down) in [(100.0, true), (300.0, false)] {
            driver.input().pointer_to(x, x).unwrap();
            driver.input().button(BTN_LEFT.into(), down).unwrap();
        }
    });
    done.unwrap();
    world.settle();
    assert!(world.desktop.take_pictures().is_empty());
    assert_eq!(world.desktop.picturing().0.unwrap().says(), says);
    world.tap(KEY_ENTER);
    assert_eq!(world.picture().pixels.size, (1024, 768));
}

#[cfg(feature = "test-input")]
#[test]
fn desktopd_has_no_picture_taken_with_the_serial_of_a_key_that_a_program_pressed() {
    use input::abi::KEY_X;

    let (mut world, _program, tester) = super::test_input::with_window();
    let desktopd = Desktopd::on(&mut world);
    desktopd.pressed(&mut world);
    let done = super::test_input::send(&mut world, &tester, |driver| {
        for (key, down) in
            [(KEY_LEFTMETA, true), (KEY_X, true), (KEY_X, false), (KEY_LEFTMETA, false)]
        {
            driver.input().key(u32::from(key), down).unwrap();
        }
    });
    done.unwrap();
    let serial = desktopd.pressed(&mut world)[0].serial;
    desktopd.shell.take_picture(Shot::Screen, serial).unwrap();
    desktopd.catches_up(&mut world);
    world.takes_nothing();
    let serial = desktopd.serial(&mut world);
    desktopd.shell.take_picture(Shot::Screen, serial).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(world.picture().pixels.size, (1024, 768));
}

#[cfg(feature = "test-input")]
#[test]
fn a_print_key_of_the_test_input_takes_nothing() {
    let (mut world, _program, tester) = super::test_input::with_window();
    super::test_input::send(&mut world, &tester, |driver| {
        for down in [true, false] {
            driver.input().key(u32::from(KEY_SYSRQ), down).unwrap();
        }
    })
    .unwrap();
    world.takes_nothing();
}
