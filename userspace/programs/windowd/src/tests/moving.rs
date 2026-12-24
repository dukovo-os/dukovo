// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the tests of moving windows look at: the pixels of one frame, held
//! against those of another, and how long something moves. The one rule
//! that holds for all of it is tested here: nothing of a motion is left.

use std::hash::{Hash, Hasher};

use display_pattern::pattern;
use input::abi::{BTN_LEFT, KEY_D, KEY_LEFT, KEY_LEFTMETA, KEY_RIGHT};
use window_frame::Rect;
use window_protocols::client::SceneTarget;
use window_protocols::shell::{SceneKind, WHOLE};

use super::desks::SUPER_CTRL;
use super::desktopd::Desktopd;
use super::screens::set;
use super::{Program, World, framed};
use crate::screens::BACKGROUND;

/// The size of the windows' own pixels in these tests.
pub(super) const SIZE: (u32, u32) = (320, 200);

/// The pixels of a screen at one moment.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Shot {
    width: u32,
    pixels: Vec<u8>,
}

/// A test that fails says that two pictures are not the same, and not each of
/// their millions of pixels.
impl std::fmt::Debug for Shot {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut sum = std::hash::DefaultHasher::new();
        self.pixels.hash(&mut sum);
        write!(out, "a picture {} pixels wide ({:x})", self.width, sum.finish())
    }
}

impl Shot {
    /// What the screen at place `screen` shows.
    pub(super) fn of(world: &mut World, screen: usize) -> Shot {
        let (width, pixels) = world.shows(screen);
        Shot { width, pixels }
    }

    /// The color at (`x`, `y`): red, green and blue.
    pub(super) fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let at = ((y as u32 * self.width + x as u32) * 4) as usize;
        [self.pixels[at + 2], self.pixels[at + 1], self.pixels[at]]
    }

    /// Whether the pixels of `there` are those of the pattern of `seed`, of
    /// a window whose own corner is at `corner`.
    pub(super) fn has_window(&self, corner: (i32, i32), there: Rect, seed: u32) -> bool {
        let own = |x: i32, y: i32| {
            pattern::colour(seed, (x - corner.0) as u32, (y - corner.1) as u32) == self.at(x, y)
        };
        let mut rows = there.y..there.y + there.h;
        rows.all(|y| (there.x..there.x + there.w).all(|x| own(x, y)))
    }

    /// Whether nothing but the desktop's own color shows in `there`.
    pub(super) fn is_bare(&self, there: Rect) -> bool {
        let mut rows = there.y..there.y + there.h;
        rows.all(|y| (there.x..there.x + there.w).all(|x| self.at(x, y) == BACKGROUND))
    }

    /// How many of its pixels have the color `color`.
    pub(super) fn count(&self, color: [u8; 3]) -> usize {
        let [red, green, blue] = color;
        let is = |pixel: &&[u8; 4]| pixel[..3] == [blue, green, red];
        self.pixels.as_chunks::<4>().0.iter().filter(is).count()
    }

    /// The first and the last column of the row `y` on which something other
    /// than the desktop's own color shows.
    pub(super) fn reaches(&self, y: i32) -> Option<(i32, i32)> {
        let shows = |x: &i32| self.at(*x, y) != BACKGROUND;
        let first = (0..self.width as i32).find(shows)?;
        Some((first, (0..self.width as i32).rev().find(shows)?))
    }
}

/// Presses `key` with the keys `held` down, and waits for nothing that comes
/// of it.
pub(super) fn press(world: &mut World, held: &[u16], key: u16) {
    held.iter().for_each(|code| world.key(*code, true));
    world.tap(key);
    held.iter().rev().for_each(|code| world.key(*code, false));
}

/// Turns for `milliseconds` of the kernel's clock.
pub(super) fn pass(world: &mut World, milliseconds: u64) {
    let until = world.now() + milliseconds * 1_000_000;
    while world.now() < until {
        world.turn();
    }
}

/// Turns until the desktop is at rest. Returns the first screen's pixels as
/// each frame had them, and how many milliseconds went by from the first of
/// them to the last.
pub(super) fn frames(world: &mut World) -> (Vec<Shot>, u64) {
    let (mut shots, mut first, mut last) = (Vec::new(), None, world.now());
    let mut quiet = 0;
    while quiet < 20 {
        let (before, now) = (world.showed(), world.now());
        // The frames of a motion that move nothing by a whole pixel are due
        // and not shown.
        let soon = world.desktop.due(now).is_some_and(|due| due < now + 50_000_000);
        world.turn();
        quiet = if soon { 0 } else { quiet + 1 };
        if world.showed() > before {
            quiet = 0;
            last = world.now();
            first.get_or_insert(last);
            shots.push(Shot::of(world, 0));
        }
    }
    (shots, (last - first.unwrap_or(last)) / 1_000_000)
}

/// Whether something that moves for `whole` milliseconds `took` as long as it
/// should from its first frame to its last. The first shows some of the way
/// already, and a busy machine may be two beats late with the last.
pub(super) fn is_about(took: u64, whole: u64) -> bool {
    (whole.saturating_sub(50)..=whole + 45).contains(&took)
}

/// Waits until nothing moves, and fails unless the desktop is not woken by
/// itself then.
pub(super) fn is_at_rest(world: &mut World) {
    world.all_pong();
    frames(world);
    let now = world.now();
    assert_eq!(world.desktop.due(now), None);
}

/// Shows a window of [`SIZE`] with the pattern of `seed`, and drags it by its
/// title bar so that the corner of its frame is at `corner`.
pub(super) fn window_at(world: &mut World, corner: (i32, i32), seed: u32) -> Program {
    let program = world.program();
    world.show(&program, SIZE, seed);
    let opened = world.desktop.shell().windows.opened().last().unwrap().frame();
    let (left, top) = (opened.loc.x, opened.loc.y);
    world.point(left + 100, top + 15);
    world.button(BTN_LEFT, true);
    world.point(left + 110, top + 25);
    world.point(corner.0 + 100, corner.1 + 15);
    world.button(BTN_LEFT, false);
    // The pointer is where it lights nothing.
    world.point(1000, 700);
    world.settle();
    program
}

/// The same, with the title `title`.
pub(super) fn titled_at(
    world: &mut World,
    corner: (i32, i32),
    seed: u32,
    title: &'static str,
) -> Program {
    let program = window_at(world, corner, seed);
    world.ask(&program, move |client| client.title(title).unwrap());
    world.settle();
    program
}

/// Where the own pixels of a window begin whose frame's corner is at
/// `corner`.
pub(super) fn own_corner(corner: (i32, i32)) -> (i32, i32) {
    let (layout, _) = framed(SIZE);
    (corner.0 + layout.surface.x, corner.1 + layout.surface.y)
}

/// Whether the desktop shows `before` again once `there` and then `back` have
/// been pressed, and another picture between the two.
fn comes_back(world: &mut World, before: &Shot, there: (&[u16], u16), back: (&[u16], u16)) {
    press(world, there.0, there.1);
    is_at_rest(world);
    assert_ne!(*before, Shot::of(world, 0), "{there:?}");
    press(world, back.0, back.1);
    is_at_rest(world);
    assert_eq!(*before, Shot::of(world, 0), "{there:?}");
}

/// Looks of which each moves the windows, or draws them, in its own way.
const LOOKS: [&str; 4] = [
    r#"{"look": {"motion": "full"}}"#,
    r#"{"look": {"motion": "reduced"}}"#,
    r#"{"look": {"motion": "full", "frame": "glass"}}"#,
    r#"{"look": {"frame": "glass"}, "screens": {"virtio0/0": {"scale": 1.5}}}"#,
];

#[test]
fn whatever_moved_the_windows_the_desktop_at_rest_is_pixel_for_pixel_as_it_was() {
    for look in LOOKS {
        let mut world = World::one_screen();
        let _one = window_at(&mut world, (60, 60), 7);
        let _two = window_at(&mut world, (200, 160), 8);
        press(&mut world, &SUPER_CTRL, KEY_D);
        press(&mut world, &SUPER_CTRL, KEY_LEFT);
        set(&mut world, look);
        is_at_rest(&mut world);
        let before = Shot::of(&mut world, 0);
        comes_back(&mut world, &before, (&[KEY_LEFTMETA], KEY_D), (&[KEY_LEFTMETA], KEY_D));
        comes_back(&mut world, &before, (&SUPER_CTRL, KEY_RIGHT), (&SUPER_CTRL, KEY_LEFT));

        let desktopd = Desktopd::on(&mut world);
        let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
        let window = desktopd.window(&mut world, 0).id;
        let is_as_before = |world: &mut World| {
            desktopd.catches_up(world);
            is_at_rest(world);
            before == Shot::of(world, 0)
        };
        let scene = desktopd.shell.scene(&output, SceneKind::Spread).unwrap();
        let target = SceneTarget { window, place: (100, 100, 200, 160), strength: WHOLE };
        scene.set_target(target, &desktopd.windows).unwrap();
        scene.set_ground(WHOLE / 2).unwrap();
        scene.commit(100).unwrap();
        assert!(!is_as_before(&mut world), "{look}");
        scene.leave(100).unwrap();
        assert!(is_as_before(&mut world), "{look}");
        for on in [true, false] {
            desktopd.windows.look_through(&output, on).unwrap();
            assert_eq!(is_as_before(&mut world), !on, "{look}");
        }
        for on in [true, false] {
            desktopd.windows.peek(window, on).unwrap();
            assert_eq!(is_as_before(&mut world), !on, "{look}");
        }
    }
}
