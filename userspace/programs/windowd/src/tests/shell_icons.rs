// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps' own icons in the title bars of their windows, which desktopd
//! is asked for and gives (`dukovo_shell_windows_v1.icon_wanted`,
//! ADR 1260).

use std::os::fd::AsFd;

use input::abi::{KEY_DOWN, KEY_LEFT, KEY_LEFTMETA, KEY_UP};
use window_frame::tiles::Face;
use window_frame::{AppIcon, Look, Theme};
use window_protocols::client::IconWanted;
use window_protocols::shell::ICON_SIDE_MOST;
use window_test::Open;
use window_test::panels::{PictureFile, picture_file};

use super::desks::chord;
use super::desktopd::Desktopd;
use super::screens::set;
use super::snap::{RIGHT_HALF, shows_tiles};
use super::who::app;
use super::{Program, World, framed, look};
use crate::clients::Kind;

/// An app, and the launcher its windows are of.
const NOTES: &str = "org.example.notes";
const MAIN: &str = "org.example.notes/main";

/// How large an icon is on a screen that shows a point as a pixel.
fn side() -> i32 {
    Theme::basic().icon_side
}

/// Starts the app and shows its window of 320 by 200.
fn notes(world: &mut World) -> Program {
    let program = world.program_as(app(NOTES));
    world.show(&program, (320, 200), 7);
    world.settle();
    program
}

/// The pixels of an icon `side` wide that is one color all over, as light as
/// `level`, which nothing else on the screen has.
fn pixels(side: i32, level: u8) -> Vec<u8> {
    [level, 0, level, 255].repeat((side * side) as usize)
}

/// Has `desktopd` give such an icon for the windows of [`MAIN`].
fn gives(world: &mut World, desktopd: &Desktopd, side: i32, level: u8) {
    let file = picture_file(PictureFile::Sealed, &pixels(side, level)).unwrap();
    desktopd.windows.set_icon(MAIN, side as u32, file.as_fd()).unwrap();
    desktopd.catches_up(world);
}

/// What `desktopd` was asked for since this was last asked.
fn wanted(world: &mut World, desktopd: &Desktopd) -> Vec<(String, i32)> {
    desktopd.catches_up(world);
    let wanted = desktopd.windows.icons_wanted().into_iter();
    wanted.map(|IconWanted { app, side }| (app, side as i32)).collect()
}

/// Fails unless the only window, of 320 by 200, shows the icon of `level`
/// in its title bar, or the general one for `None`.
fn shows(world: &mut World, level: Option<u8>) {
    let (layout, corner) = framed((320, 200));
    let icon = level.map(|level| AppIcon::new(side(), pixels(side(), level)).unwrap());
    world.shows_frame(&layout, corner, &Look { icon: icon.as_ref(), ..look(true) });
}

/// How many pixels of the screen have the color of the icon of `level`.
fn icons_there(world: &mut World, level: u8) -> i32 {
    let (_, shows) = world.shows(0);
    let has = |pixel: &&[u8; 4]| pixel[..3] == [level, 0, level];
    shows.as_chunks::<4>().0.iter().filter(has).count() as i32
}

#[test]
fn an_app_s_icon_is_asked_for_before_its_first_window_shows_and_is_there_with_it() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let program = world.program_as(app(NOTES));
    world.ask(&program, |client| client.open(Open::default()).unwrap());
    assert_eq!(wanted(&mut world, &desktopd), [(MAIN.to_owned(), side())]);
    gives(&mut world, &desktopd, side(), 80);
    world.show(&program, (320, 200), 7);
    shows(&mut world, Some(80));
    // Another window of the app has it too, and asks for nothing.
    let _second = notes(&mut world);
    assert_eq!(wanted(&mut world, &desktopd), []);
}

#[test]
fn the_general_icon_shows_until_the_app_s_is_there_and_again_once_it_has_none() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let _program = notes(&mut world);
    shows(&mut world, None);
    gives(&mut world, &desktopd, side(), 80);
    shows(&mut world, Some(80));
    gives(&mut world, &desktopd, side(), 120);
    shows(&mut world, Some(120));
    desktopd.windows.no_icon(MAIN).unwrap();
    desktopd.catches_up(&mut world);
    shows(&mut world, None);
}

#[test]
fn an_icon_that_changes_nothing_draws_nothing() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let _program = notes(&mut world);
    gives(&mut world, &desktopd, side(), 80);
    let frames = world.showed();
    // One of another size, one of an app with no window, and one that is
    // not there to be taken away.
    gives(&mut world, &desktopd, side() + 1, 120);
    let file = picture_file(PictureFile::Sealed, &pixels(side(), 120)).unwrap();
    desktopd.windows.set_icon("terminal", side() as u32, file.as_fd()).unwrap();
    desktopd.windows.no_icon("terminal").unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(world.showed(), frames);
    shows(&mut world, Some(80));
}

#[test]
fn an_icon_goes_with_its_app_s_last_window_and_is_asked_for_again() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let [first, second] = [(); 2].map(|()| notes(&mut world));
    assert_eq!(wanted(&mut world, &desktopd).len(), 1);
    gives(&mut world, &desktopd, side(), 80);
    world.ask(&first, |client| client.close_window().unwrap());
    let third = notes(&mut world);
    assert_eq!(wanted(&mut world, &desktopd), []);
    for program in [second, third] {
        program.ends(&mut world);
    }
    let _last = notes(&mut world);
    assert_eq!(wanted(&mut world, &desktopd), [(MAIN.to_owned(), side())]);
    assert_eq!(icons_there(&mut world, 80), 0);
}

#[test]
fn no_icon_is_asked_for_that_a_program_has_only_by_its_word_or_an_elevated_one() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    for kind in [Kind::Own, Kind::Elevated] {
        let program = world.program_as(kind);
        world.show(&program, (320, 200), 7);
        world.ask(&program, |client| client.call_itself(NOTES).unwrap());
    }
    world.settle();
    assert_eq!(wanted(&mut world, &desktopd), []);
}

#[test]
fn a_window_has_the_icon_of_the_launcher_it_turns_out_to_be_of() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let program = notes(&mut world);
    gives(&mut world, &desktopd, side(), 80);
    let named = |id: &str| launchers::Launcher { id: id.to_owned(), ..Default::default() };
    world.desktop.set_bundles([MAIN, "org.example.notes/quick"].map(named).into());
    desktopd.windows.icons_wanted();
    world.ask(&program, |client| client.call_itself("org.example.notes.quick").unwrap());
    let quick = ("org.example.notes/quick".to_owned(), side());
    assert_eq!(wanted(&mut world, &desktopd), [quick]);
    shows(&mut world, None);
}

#[test]
fn a_file_that_does_not_hold_its_icon_ends_the_desktop_s_connection() {
    let short = |file| (picture_file(file, &pixels(side(), 80)).unwrap(), side() as u32);
    let long = picture_file(PictureFile::Sealed, &pixels(side(), 80)).unwrap();
    let files = [short(PictureFile::Open), short(PictureFile::Short), (long, u32::MAX)].into_iter();
    for (at, (file, says)) in files.enumerate() {
        let mut world = World::one_screen();
        let desktopd = Desktopd::on(&mut world);
        let _program = notes(&mut world);
        desktopd.windows.set_icon(MAIN, says, file.as_fd()).unwrap();
        world.settle();
        assert!(desktopd.is_ended(&mut world), "{at}");
        shows(&mut world, None);
    }
    // One that is whole and larger than any is passed over unread.
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let _program = notes(&mut world);
    gives(&mut world, &desktopd, ICON_SIDE_MOST as i32 + 1, 80);
    shows(&mut world, None);
}

#[test]
fn an_icon_stays_when_the_desktop_ends_and_the_next_one_is_asked_for_it() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let _program = notes(&mut world);
    gives(&mut world, &desktopd, side(), 80);
    desktopd.program.ends(&mut world);
    world.settle();
    shows(&mut world, Some(80));
    let desktopd = Desktopd::on(&mut world);
    assert_eq!(wanted(&mut world, &desktopd), [(MAIN.to_owned(), side())]);
    shows(&mut world, Some(80));
    gives(&mut world, &desktopd, side(), 120);
    shows(&mut world, Some(120));
}

#[test]
fn a_window_on_a_screen_of_another_scale_has_the_icon_drawn_for_it() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let _program = notes(&mut world);
    gives(&mut world, &desktopd, side(), 80);
    desktopd.windows.icons_wanted();
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 2}}}"#);
    let theme = Theme::basic().zoomed(window_frame::Zoom::of(2.0).unwrap());
    assert_eq!(wanted(&mut world, &desktopd), [(MAIN.to_owned(), theme.icon_side)]);
    // The one there is stands in for it, as large.
    assert_eq!(icons_there(&mut world, 80), theme.icon_side.pow(2));
    gives(&mut world, &desktopd, theme.icon_side, 120);
    assert_eq!(icons_there(&mut world, 120), theme.icon_side.pow(2));
    // At the first scale again, it is there still.
    set(&mut world, r#"{"screens": {"virtio0/0": {"scale": 1}}}"#);
    assert_eq!(wanted(&mut world, &desktopd), []);
    assert_eq!(icons_there(&mut world, 80), side().pow(2));
}

#[test]
fn a_maximized_window_has_its_icon_and_so_has_the_tile_it_is_offered_by() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let other = notes(&mut world);
    gives(&mut world, &desktopd, side(), 80);
    chord(&mut world, &[KEY_LEFTMETA], KEY_UP);
    world.follow(&other, (320, 200), 7);
    world.settle();
    assert_eq!(icons_there(&mut world, 80), side().pow(2));
    chord(&mut world, &[KEY_LEFTMETA], KEY_DOWN);
    world.follow(&other, (320, 200), 7);
    let snapped = notes(&mut world);
    chord(&mut world, &[KEY_LEFTMETA], KEY_LEFT);
    world.follow(&snapped, (320, 200), 7);
    world.settle();
    let icon = AppIcon::new(side(), pixels(side(), 80)).unwrap();
    let face = Face { title: "window-test", icon: Some(&icon), elevated: false };
    shows_tiles(&mut world, RIGHT_HALF, &[face], Some(0));
}
