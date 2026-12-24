// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The on-screen level (section 4.22 of the 22a design): the
//! brightness and the battery as sessiond says them, and the touchpad
//! key's.

use window_frame::letters::Fixed;
use window_frame::level::{self, Icon, Level, Shows};
use window_frame::{Canvas, Rect, Theme};

use super::World;
use crate::osd::SHOWS_FOR;
use crate::screen_link::LevelKind;
use crate::screens::BACKGROUND;

/// Where the corner of a level's box is on a screen of 1024 by 768.
fn corner() -> (i32, i32) {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    level::place(&theme, level::size(&theme, &letters), Rect::new(0, 0, 1024, 768))
}

/// Fails unless the first screen shows `level` over the bare desktop,
/// pixel for pixel as the frame library draws it.
fn shows_level(world: &mut World, level: &Level) {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let bounds = level::bounds(&theme, &letters);
    let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
    level::draw(&theme, &letters, level, &mut Canvas::over(bounds, &mut drawn));
    world.shows_drawn((bounds, &drawn), corner(), &[], true);
}

#[test]
fn the_brightness_shows_near_the_bottom_pixel_for_pixel_for_a_moment() {
    let mut world = World::one_screen();
    let came = world.now();
    world.desktop.level_said(came, LevelKind::Brightness, 60);
    world.settle();
    shows_level(&mut world, &Level { icon: Icon::Brightness, shows: Shows::Percent(60) });
    // Nothing is due but its end.
    assert_eq!(world.desktop.due(world.now()), Some(came + SHOWS_FOR));
    world.kernel.borrow_mut().pass(SHOWS_FOR);
    world.settle();
    assert_eq!(world.desktop.level(), None);
    let (left, top) = corner();
    assert_eq!(world.colour(left as u32 + 20, top as u32 + 10), BACKGROUND);
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn the_touchpad_key_and_the_charger_show_their_levels_one_in_place_of_another() {
    let mut world = World::one_screen();
    let now = world.now();
    world.desktop.pads_turned(now, false);
    world.settle();
    let off = Level { icon: Icon::Touchpad { on: false }, shows: Shows::Word("Off") };
    assert_eq!(world.desktop.level(), Some(off));
    world.desktop.battery("Charging, 72%".to_owned());
    world.desktop.level_said(now, LevelKind::Charging, 72);
    world.settle();
    shows_level(
        &mut world,
        &Level { icon: Icon::Battery { charging: true }, shows: Shows::Percent(72) },
    );
    world.desktop.level_said(now, LevelKind::OnBattery, 71);
    let on_battery = Level { icon: Icon::Battery { charging: false }, shows: Shows::Percent(71) };
    assert_eq!(world.desktop.level(), Some(on_battery));
}

#[test]
fn a_volume_shows_as_said_and_a_muted_one_under_the_muted_sign() {
    let mut world = World::one_screen();
    // A battery's words are not said for the sound.
    world.desktop.battery("Charging, 72%".to_owned());
    let now = world.now();
    world.desktop.level_said(now, LevelKind::Volume, 40);
    world.settle();
    shows_level(
        &mut world,
        &Level { icon: Icon::Speaker { muted: false }, shows: Shows::Percent(40) },
    );
    world.desktop.level_said(now, LevelKind::Muted, 0);
    world.settle();
    shows_level(
        &mut world,
        &Level { icon: Icon::Speaker { muted: true }, shows: Shows::Percent(0) },
    );
}
