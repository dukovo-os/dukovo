// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window nobody can see is told so (xdg-shell's suspended state):
//! when it is minimized, on a desktop no screen shows, covered by the
//! windows in front of it, or the desktop is not in front; and a
//! window of one color that a viewport shows at any size
//! (`wp_single_pixel_buffer_v1`).

use input::abi::{KEY_D, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHT, KEY_TAB, KEY_UP};
use window_frame::theme::Scheme;
use window_test::Heard;

use super::desks::{SUPER_CTRL, chord};
use super::glass::dress;
use super::moving::press;
use super::snap::arrow;
use super::{PATIENCE, Program, World, framed, look};
use crate::settings::Looks;

/// The size of the windows' own pixels, unless a test says another.
const SIZE: (u32, u32) = (320, 200);

impl World {
    /// A program that speaks version 6 of xdg-shell, with its window
    /// shown `size` large with the pattern of `seed`.
    fn watching(&mut self, size: (u32, u32), seed: u32) -> Program {
        let program = self.program();
        self.ask(&program, |client| client.speak_xdg_shell_of(6).unwrap());
        self.show(&program, size, seed);
        program
    }

    /// What `program` was told since it was last asked of whether
    /// nobody can see its window, in order.
    fn suspensions(&mut self, program: &Program) -> Vec<bool> {
        self.ask(program, |client| {
            client.caught_up().unwrap();
            let told = |heard| match heard {
                Heard::Suspended(suspended) => Some(suspended),
                _ => None,
            };
            client.take_heard().into_iter().filter_map(told).collect()
        })
    }

    /// How many configures the window of `program` was sent.
    fn configures(&mut self, program: &Program) -> u32 {
        self.ask(program, |client| {
            client.caught_up().unwrap();
            client.configures()
        })
    }

    /// Has `program` draw its window `size` large as one color, which
    /// `color` gives as red, green, blue and how much it covers, or as
    /// pixels of one shade for `None`, and waits for the frame that
    /// shows it.
    fn draws(&mut self, program: &Program, size: (u32, u32), color: Option<[u8; 4]>) {
        self.ask(program, move |client| {
            match color {
                Some(color) => client.show_color(size, color).unwrap(),
                None => client.show_plain(size, 0).unwrap(),
            }
            let frame = |heard: &Heard| matches!(heard, Heard::Frame(_)).then_some(());
            client.wait(PATIENCE, frame).unwrap();
        });
    }

    /// Maximizes the window `program` has the keyboard for, and has it
    /// draw so. Returns the size it drew.
    fn maximizes(&mut self, program: &Program) -> (u32, u32) {
        self.ask(program, |client| client.maximize(true).unwrap());
        let (size, maximized) = self.follow(program, SIZE, 3);
        assert!(maximized);
        self.settle();
        size
    }
}

#[test]
fn a_window_nobody_hides_is_not_suspended() {
    let mut world = World::one_screen();
    let program = world.watching(SIZE, 5);
    world.settle();
    assert!(world.suspensions(&program).is_empty());
}

#[test]
fn a_minimized_window_is_suspended_and_a_restored_one_is_not() {
    let mut world = World::one_screen();
    let program = world.watching(SIZE, 5);
    world.ask(&program, |client| client.minimize().unwrap());
    world.settle();
    assert_eq!(world.suspensions(&program), [true]);
    world.chord(KEY_LEFTALT, KEY_TAB);
    world.settle();
    assert_eq!(world.suspensions(&program), [false]);
}

#[test]
fn the_edge_of_a_cleared_window_is_drawn_once_more_in_another_look() {
    let mut world = World::one_screen();
    let program = world.watching(SIZE, 5);
    press(&mut world, &[KEY_LEFTMETA], KEY_D);
    world.settle();
    assert_eq!(world.suspensions(&program), [true]);
    dress(&mut world, Looks { scheme: Scheme::HighContrast, ..Looks::default() });
    assert_eq!(world.suspensions(&program), [false]);
    world.ask(&program, |client| client.show_plain(SIZE, 0).unwrap());
    world.settle();
    assert_eq!(world.suspensions(&program), [true]);
    // One that is minimized leaves nothing to be seen.
    press(&mut world, &[KEY_LEFTMETA], KEY_D);
    world.settle();
    world.ask(&program, |client| client.minimize().unwrap());
    world.settle();
    world.suspensions(&program);
    dress(&mut world, Looks::default());
    assert!(world.suspensions(&program).is_empty());
}

#[test]
fn a_window_two_others_cover_is_suspended() {
    let mut world = World::one_screen();
    let covered = world.watching(SIZE, 5);
    let left = world.program();
    world.show(&left, SIZE, 6);
    arrow(&mut world, &left, KEY_LEFT, 7);
    // The half of it that is under the other side shows still.
    assert!(world.suspensions(&covered).is_empty());
    let right = world.program();
    world.show(&right, SIZE, 8);
    arrow(&mut world, &right, KEY_RIGHT, 9);
    assert_eq!(world.suspensions(&covered), [true]);
    // The window on the right goes to the upper part of its side: the
    // part of the covered window below that shows.
    arrow(&mut world, &right, KEY_UP, 10);
    assert_eq!(world.suspensions(&covered), [false]);
}

#[test]
fn a_window_a_translucent_one_lies_over_is_not_suspended() {
    let mut world = World::one_screen();
    let behind = world.watching(SIZE, 5);
    let front = world.program();
    world.show(&front, SIZE, 6);
    let size = world.maximizes(&front);
    assert_eq!(world.suspensions(&behind), [true]);
    // Pixels that cover part of what is under them, and say nothing of
    // what they hide, hide nothing.
    world.ask(&front, |client| client.cover(false));
    world.draws(&front, size, None);
    world.settle();
    assert_eq!(world.suspensions(&behind), [false]);
    // The region the program names is what it hides.
    world.ask(&front, |client| client.cover(true));
    world.draws(&front, size, None);
    world.settle();
    assert_eq!(world.suspensions(&behind), [true]);
}

#[test]
fn a_buffer_of_one_color_hides_what_its_alpha_leaves_of_it() {
    let mut world = World::one_screen();
    let behind = world.watching(SIZE, 5);
    let front = world.program();
    world.show(&front, SIZE, 6);
    let size = world.maximizes(&front);
    assert_eq!(world.suspensions(&behind), [true]);
    world.draws(&front, size, Some([0x20, 0x80, 0xe0, 0x80]));
    world.settle();
    assert_eq!(world.suspensions(&behind), [false]);
    world.draws(&front, size, Some([0x20, 0x80, 0xe0, 0xff]));
    world.settle();
    assert_eq!(world.suspensions(&behind), [true]);
}

#[test]
fn a_window_on_another_desktop_is_suspended_until_that_desktop_shows() {
    let mut world = World::one_screen();
    let program = world.watching(SIZE, 5);
    chord(&mut world, &SUPER_CTRL, KEY_D);
    assert_eq!(world.suspensions(&program), [true]);
    chord(&mut world, &SUPER_CTRL, KEY_LEFT);
    assert_eq!(world.suspensions(&program), [false]);
}

#[test]
fn a_window_is_suspended_while_the_desktop_is_not_in_front() {
    let mut world = World::one_screen();
    let program = world.watching(SIZE, 5);
    let before = world.configures(&program);
    world.kernel.borrow_mut().lend(false);
    world.settle();
    assert_eq!(world.suspensions(&program), [true]);
    assert_eq!(world.configures(&program), before + 1);
    world.kernel.borrow_mut().lend(true);
    world.settle();
    assert_eq!(world.suspensions(&program), [false]);
}

#[test]
fn a_program_of_an_older_xdg_shell_is_sent_no_configure_for_it() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 5);
    let before = world.configures(&program);
    world.kernel.borrow_mut().lend(false);
    world.settle();
    world.kernel.borrow_mut().lend(true);
    world.settle();
    assert_eq!(world.configures(&program), before);
    assert!(world.suspensions(&program).is_empty());
}

#[test]
fn a_commit_that_changes_nothing_of_who_sees_the_window_sends_no_configure() {
    let mut world = World::one_screen();
    let covered = world.watching(SIZE, 5);
    let front = world.program();
    world.show(&front, SIZE, 6);
    let size = world.maximizes(&front);
    assert_eq!(world.suspensions(&covered), [true]);
    let sent = world.configures(&covered);
    // The covered program draws anew, and so does the one in front.
    for seed in 7..10 {
        world.show(&covered, SIZE, seed);
        world.draws(&front, size, None);
        world.settle();
    }
    assert_eq!(world.configures(&covered), sent);
    assert!(world.suspensions(&covered).is_empty());
}

/// Fails unless the first screen shows the frame of a window whose own
/// pixels are `size`, the corner of its box at `corner`, and in every
/// pixel of its content the one `color`, and not in the one beyond.
fn shows_color(world: &mut World, size: (u32, u32), corner: (i32, i32), color: [u8; 3]) {
    let (layout, _) = framed(size);
    world.shows_frame(&layout, corner, &look(true));
    let (width, pixels) = world.shows(0);
    let content = layout.content;
    let at = |x: i32, y: i32| (((corner.1 + y) * width as i32 + corner.0 + x) * 4) as usize;
    let seen = |at: usize| [pixels[at + 2], pixels[at + 1], pixels[at]];
    for y in content.y..content.bottom() {
        for x in content.x..content.right() {
            assert_eq!(seen(at(x, y)), color, "({x}, {y})");
        }
    }
    assert_ne!(seen(at(content.right(), content.y)), color);
    assert_ne!(seen(at(content.x, content.bottom())), color);
}

#[test]
fn a_single_pixel_buffer_shows_its_color_over_the_size_a_viewport_gives() {
    let mut world = World::one_screen();
    let program = world.program();
    let (_, corner) = framed((200, 100));
    world.draws(&program, (200, 100), Some([0x20, 0x80, 0xe0, 0xff]));
    world.settle();
    shows_color(&mut world, (200, 100), corner, [0x20, 0x80, 0xe0]);
    // Another color at another size takes its place, in the same
    // corner.
    world.draws(&program, (120, 60), Some([0xe0, 0x30, 0x10, 0xff]));
    world.settle();
    shows_color(&mut world, (120, 60), corner, [0xe0, 0x30, 0x10]);
}
