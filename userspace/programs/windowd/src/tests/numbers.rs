// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens' numbers (`dukovo_screens_v1`): where they show, for how
//! long, and what takes them away.

use window_frame::letters::Fixed;
use window_frame::number;
use window_frame::{Canvas, Rect, Theme};

use super::screens::set;
use super::who::app;
use super::{Program, World};
use crate::numbers::SHOWS_FOR;
use crate::screens::BACKGROUND;
use crate::settings::{Locale, Settings};

/// A desktop on two screens, and a program that numbers them.
fn two() -> (World, Program) {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = world.program();
    (world, program)
}

/// Has `program` ask for `number` on the screen named `screen`, and runs
/// the desktop until it shows what it is to.
fn ask(world: &mut World, program: &Program, screen: &'static str, number: u32) {
    world.ask(program, move |client| client.show_number(screen, number).unwrap());
    world.settle();
}

/// Where the corner of the plate of `number` is on a screen of `size`.
fn corner((width, height): (i32, i32), number: u32) -> (i32, i32) {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let size = number::size(&theme, &letters, number);
    number::place(&theme, size, Rect::new(0, 0, width, height), false)
}

/// Fails unless the screen at place `screen`, of `size`, shows the plate
/// of `number` over the bare desktop, pixel for pixel as the frame
/// library draws it.
fn shows_number(world: &mut World, screen: usize, size: (i32, i32), number: u32) {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let bounds = number::bounds(&theme, &letters, number);
    let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
    number::draw(&theme, &letters, number, &mut Canvas::over(bounds, &mut drawn));
    world.shows_drawn_on(screen, (bounds, &drawn), corner(size, number), &[], true);
}

/// Whether the screen at place `screen`, of `size`, shows the bare
/// desktop where a plate would be.
fn bare(world: &mut World, screen: usize, size: (i32, i32)) -> bool {
    let (x, y) = corner(size, 1);
    let (width, pixels) = world.shows(screen);
    let at = (((y + 8) as u32 * width + (x + 8) as u32) * 4) as usize;
    [pixels[at + 2], pixels[at + 1], pixels[at]] == BACKGROUND
}

const FIRST: (i32, i32) = (1024, 768);
const SECOND: (i32, i32) = (800, 600);

#[test]
fn a_number_shows_on_its_screen_alone_pixel_for_pixel_for_three_seconds() {
    let (mut world, program) = two();
    let asked = world.now();
    ask(&mut world, &program, "virtio0/1", 2);
    shows_number(&mut world, 1, SECOND, 2);
    assert!(bare(&mut world, 0, FIRST));
    // Nothing is due but its end.
    let ends = world.desktop.due(world.now()).unwrap();
    assert!((asked + SHOWS_FOR..=world.now() + SHOWS_FOR).contains(&ends), "{ends}");
    let left = ends - world.now();
    world.kernel.borrow_mut().pass(left - 100_000_000);
    world.settle();
    shows_number(&mut world, 1, SECOND, 2);
    world.kernel.borrow_mut().pass(100_000_000);
    world.settle();
    assert!(bare(&mut world, 1, SECOND));
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn each_screen_shows_one_number_and_a_later_one_takes_its_place() {
    let (mut world, program) = two();
    ask(&mut world, &program, "virtio0/0", 1);
    ask(&mut world, &program, "virtio0/1", 2);
    shows_number(&mut world, 0, FIRST, 1);
    shows_number(&mut world, 1, SECOND, 2);
    ask(&mut world, &program, "virtio0/0", 99);
    shows_number(&mut world, 0, FIRST, 99);
    shows_number(&mut world, 1, SECOND, 2);
}

#[test]
fn a_name_that_no_screen_has_or_a_number_outside_is_passed_over() {
    let (mut world, program) = two();
    ask(&mut world, &program, "virtio0/7", 1);
    ask(&mut world, &program, "virtio0/0", 0);
    ask(&mut world, &program, "virtio0/0", 100);
    assert!(bare(&mut world, 0, FIRST) && bare(&mut world, 1, SECOND));
    assert_eq!(world.desktop.due(world.now()), None);
    // The program is still there.
    ask(&mut world, &program, "virtio0/0", 1);
    shows_number(&mut world, 0, FIRST, 1);
}

#[test]
fn no_number_shows_while_the_session_is_locked() {
    let (mut world, program) = two();
    ask(&mut world, &program, "virtio0/0", 1);
    let now = world.now();
    world.desktop.lock(true, now);
    world.settle();
    assert_eq!(world.desktop.due(world.now()), None);
    ask(&mut world, &program, "virtio0/1", 2);
    assert_eq!(world.desktop.due(world.now()), None);
    let now = world.now();
    world.desktop.lock(false, now);
    world.settle();
    assert!(bare(&mut world, 0, FIRST) && bare(&mut world, 1, SECOND));
}

#[test]
fn the_numbers_go_when_the_screens_are_arranged_anew() {
    let (mut world, program) = two();
    ask(&mut world, &program, "virtio0/0", 1);
    set(&mut world, r#"{"screens": {"virtio0/1": {"use": false}}}"#);
    assert!(bare(&mut world, 0, FIRST));
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn on_a_desktop_read_from_the_right_the_number_shows_at_the_bottom_right() {
    let (mut world, program) = two();
    let locale = Locale { languages: vec!["ar-EG".into()], ..Locale::default() };
    world.desktop.set(&Settings { locale, ..Settings::default() }).unwrap();
    world.settle();
    ask(&mut world, &program, "virtio0/0", 1);
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let bounds = number::bounds(&theme, &letters, 1);
    let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
    number::draw(&theme, &letters, 1, &mut Canvas::over(bounds, &mut drawn));
    let (x, y) = corner(FIRST, 1);
    let mirrored = FIRST.0 - x - number::size(&theme, &letters, 1).0;
    world.shows_drawn_on(0, (bounds, &drawn), (mirrored, y), &[], true);
}

#[test]
fn a_program_in_a_sandbox_has_no_way_to_number_the_screens() {
    let (mut world, _) = two();
    let notes = world.program_as(app("org.example.notes"));
    let asked = world.ask(&notes, |client| client.show_number("virtio0/0", 1));
    assert!(asked.is_err(), "{asked:?}");
    assert_eq!(world.desktop.due(world.now()), None);
}
