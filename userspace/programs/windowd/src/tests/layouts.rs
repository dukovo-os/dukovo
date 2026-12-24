// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layouts chosen from the picker and the snap bar, groups of windows
//! and arranging them (ADR 0727).

use input::abi::{
    BTN_LEFT, KEY_1, KEY_A, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_LEFTMETA, KEY_RIGHT, KEY_Z,
};
use smithay::desktop::Window;
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::letters::Fixed;
use window_frame::picker::{self, Menu, Numbers};
use window_frame::{Canvas, Rect, Theme};
use window_test::Heard;

use super::moving::Shot;
use super::screens::set;
use super::snap::{arrow, draws_on, fills, parts, picker_placed, picker_under, shows_picker};
use super::{Program, World, framed};
use crate::screens::BACKGROUND;
use crate::settings::{Looks, Settings};
use crate::windows::desks::Desk;
use crate::windows::layouts::Layout;
use crate::windows::work::Reserved;
use crate::windows::zones::{Fills, Level, Place, Side, Zone};

/// The size of a window's own pixels as it first shows.
const SIZE: (u32, u32) = (320, 200);

/// Where the snap bar lies on a screen 1024 wide: four pictures in a
/// row, in the middle and a little under the top.
const BAR: (i32, i32) = (335, 8);

/// The middle of the right part of the bar's second picture, two thirds
/// and one third.
const BAR_THIRD: (i32, i32) = (493, 41);

/// The middle of the title bar of a window of [`SIZE`] as it first
/// shows.
fn title() -> (i32, i32) {
    let (_, (left, top)) = framed(SIZE);
    (left + 60, top + 12)
}

/// Takes hold of the title bar of a window as it first shows, and drags
/// it to `to`.
fn drag(world: &mut World, to: (i32, i32)) {
    let (x, y) = title();
    world.point(x, y);
    world.button(BTN_LEFT, true);
    world.point(x + 10, y + 10);
    world.point(to.0, to.1);
}

/// Turns for `milliseconds` of the kernel's clock.
fn wait(world: &mut World, milliseconds: u32) {
    for _ in 0..milliseconds / 2 {
        world.turn();
    }
}

/// Fails unless the first screen shows the snap bar with the target
/// `hot` lit.
fn shows_bar(world: &mut World, hot: Option<usize>) {
    let (theme, letters) = (Theme::basic(), Fixed::new());
    let layouts = parts(1024, 768);
    let menu = Menu { layouts: &layouts, columns: layouts.len(), name: None };
    let (width, height) = picker::place(&theme, &letters, &menu).size;
    let all = Rect::new(0, 0, width, height);
    let mut drawn = vec![0; Canvas::bytes_of(&all)];
    let canvas = &mut Canvas::over(all, &mut drawn);
    picker::draw(&theme, &letters, &menu, hot, Numbers::None, canvas);
    world.shows_drawn((all, &drawn), BAR, &[], false);
}

/// Whether the bar's place shows the desktop and nothing else.
fn no_bar(world: &mut World) -> bool {
    world.colour(BAR.0 as u32 + 12, 30) == BACKGROUND
}

#[test]
fn the_snap_bar_comes_after_150_ms_at_the_top_and_a_zone_let_go_on_snaps() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 5);
    drag(&mut world, (30, 30));
    wait(&mut world, 120);
    assert!(no_bar(&mut world));
    wait(&mut world, 60);
    world.settle();
    shows_bar(&mut world, None);
    // Where the right third would be glows only once it is pointed at.
    assert_eq!(world.colour(900, 700), BACKGROUND);
    world.point(BAR_THIRD.0, BAR_THIRD.1);
    world.settle();
    shows_bar(&mut world, Some(3));
    assert_ne!(world.colour(900, 700), BACKGROUND);
    assert_eq!(world.colour(600, 700), BACKGROUND);
    world.button(BTN_LEFT, false);
    let (size, _) = world.follow(&program, SIZE, 6);
    world.settle();
    fills(&mut world, ((682, 0), (342, 768)), size, 6);
    assert!(no_bar(&mut world));
}

#[test]
fn the_snap_bar_goes_when_the_pointer_leaves_the_strip_and_the_bar() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 5);
    drag(&mut world, (30, 30));
    wait(&mut world, 200);
    world.settle();
    // Below the strip but on the bar, it stays.
    world.point(BAR.0 + 20, 52);
    world.settle();
    assert!(!no_bar(&mut world));
    world.point(100, 300);
    world.settle();
    assert!(no_bar(&mut world));
    world.button(BTN_LEFT, false);
}

#[test]
fn straight_to_the_top_edge_maximizes_beside_the_bar_and_over_it() {
    for across in [100, BAR.0 + 4] {
        let mut world = World::one_screen();
        let program = world.program();
        world.show(&program, SIZE, 5);
        drag(&mut world, (across, 0));
        wait(&mut world, 200);
        world.button(BTN_LEFT, false);
        let bar = Theme::basic().bar as u32;
        assert_eq!(world.follow(&program, SIZE, 6), ((1024, 768 - bar), true), "{across}");
    }
}

#[test]
fn the_snap_bar_slides_down_on_a_desktop_that_moves() {
    let mut world = World::one_screen();
    world.motion(true);
    let program = world.program();
    world.show(&program, SIZE, 5);
    world.settle();
    drag(&mut world, (30, 30));
    wait(&mut world, 176);
    assert_eq!(world.colour(BAR.0 as u32 + 12, 52), BACKGROUND);
    wait(&mut world, 200);
    world.settle();
    shows_bar(&mut world, None);
    world.button(BTN_LEFT, false);
}

#[test]
fn the_snap_bar_slides_down_on_its_own_screen_and_not_at_the_foot_of_the_one_above() {
    let mut world = World::new(&[Some((1024, 768)), Some((1024, 768))], false);
    let text = r#"{"look": {"motion": "full"},
        "layouts": [{"screens": {"virtio0/0": [0, 768], "virtio0/1": [0, 0]}}]}"#;
    set(&mut world, text);
    // The window opens on the lower screen, where the pointer is.
    world.point(500, 400);
    let program = world.program();
    world.show(&program, SIZE, 5);
    world.settle();
    drag(&mut world, (30, 30));
    wait(&mut world, 60);
    let above = Shot::of(&mut world, 1);
    let mut frames = 0;
    for _ in 0..200 {
        let before = world.showed();
        world.turn();
        if world.showed() > before {
            assert_eq!(above, Shot::of(&mut world, 1));
            frames += usize::from(!no_bar(&mut world));
        }
    }
    assert!(frames > 2, "{frames} frames of the bar");
    shows_bar(&mut world, None);
    world.button(BTN_LEFT, false);
}

#[test]
fn the_snap_bar_can_be_turned_off() {
    let mut world = World::one_screen();
    let look = Looks { still: true, ..Looks::default() };
    let settings = Settings { look, snap_bar: false, ..Settings::default() };
    world.desktop.set(&settings).unwrap();
    let program = world.program();
    world.show(&program, SIZE, 5);
    drag(&mut world, (30, 30));
    wait(&mut world, 300);
    world.settle();
    assert!(no_bar(&mut world));
    world.button(BTN_LEFT, false);
}

/// Presses Super+Z.
fn super_z(world: &mut World) {
    world.chord(KEY_LEFTMETA, KEY_Z);
    world.settle();
}

/// The corner of the picker under a window of [`SIZE`] as it first
/// shows.
fn picker_corner() -> (i32, i32) {
    let (layout, at) = framed(SIZE);
    picker_under(at, (layout.frame.w, layout.frame.h)).1
}

/// The key of the digit `digit`.
fn key_of(digit: u16) -> u16 {
    KEY_1 + digit - 1
}

#[test]
fn super_z_numbers_the_layouts_and_then_the_zones_of_the_chosen_one() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 5);
    super_z(&mut world);
    let corner = picker_corner();
    shows_picker(&mut world, corner, Some(0), Numbers::Layouts);
    world.tap(key_of(2));
    world.settle();
    shows_picker(&mut world, corner, Some(2), Numbers::Zones(1));
    world.tap(key_of(2));
    let (size, _) = world.follow(&program, SIZE, 6);
    world.settle();
    fills(&mut world, ((682, 0), (342, 768)), size, 6);
}

#[test]
fn super_z_takes_the_arrows_enter_and_the_pointer() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 5);
    super_z(&mut world);
    world.tap(KEY_RIGHT);
    world.tap(KEY_ENTER);
    let (size, _) = world.follow(&program, SIZE, 6);
    world.settle();
    fills(&mut world, ((512, 0), (512, 768)), size, 6);
    // Again, under the button where it is now, by the pointer.
    super_z(&mut world);
    let corner = picker_under((512, 0), (512, 768)).1;
    let left = picker_placed().targets[0].rect;
    world.click(corner.0 + left.x + 4, corner.1 + left.y + 4);
    world.settle();
    fills(&mut world, ((0, 0), (512, 768)), size, 6);
}

#[test]
fn escape_and_any_other_key_close_the_picker_the_keys_opened() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 5);
    let corner = picker_corner();
    let inside = ((corner.0 + 20) as u32, (corner.1 + 40) as u32);
    let before = world.colour(inside.0, inside.1);
    for key in [KEY_ESC, KEY_A, KEY_Z] {
        super_z(&mut world);
        assert_ne!(world.colour(inside.0, inside.1), before, "{key}");
        world.tap(key);
        world.settle();
        assert_eq!(world.colour(inside.0, inside.1), before, "{key}");
    }
    let told = world.told(&program);
    let pressed = |heard: &Heard| matches!(heard, Heard::Key { pressed: true, .. });
    let of_the_picker = |heard: &Heard| {
        pressed(heard) && *heard != Heard::Key { code: u32::from(KEY_LEFTMETA), pressed: true }
    };
    assert!(!told.iter().any(of_the_picker), "{told:?}");
}

#[test]
fn choosing_a_layout_moves_the_windows_snapped_there_to_its_splits() {
    let mut world = World::one_screen();
    let (first, second) = (world.program(), world.program());
    world.show(&first, SIZE, 7);
    world.show(&second, SIZE, 8);
    arrow(&mut world, &second, KEY_LEFT, 9);
    world.tap(KEY_ESC);
    // The other window, which was beneath in the middle, takes the
    // keyboard at a press on what shows of it.
    world.click(600, 400);
    world.settle();
    super_z(&mut world);
    world.tap(key_of(2));
    world.tap(key_of(2));
    let right = draws_on(&mut world, &first, 10).unwrap();
    let left = draws_on(&mut world, &second, 11).unwrap();
    fills(&mut world, ((682, 0), (342, 768)), right, 10);
    fills(&mut world, ((0, 0), (682, 768)), left, 11);
}

/// Windows shown by as many programs, the last in front with the
/// keyboard, and their windows in the order shown.
fn shown<const N: usize>(world: &mut World) -> ([Program; N], [Window; N]) {
    let programs: [Program; N] = core::array::from_fn(|_| world.program());
    for (seed, program) in (7..).zip(&programs) {
        world.show(program, SIZE, seed);
    }
    let opened = world.desktop.shell_mut().windows.opened();
    let windows: Vec<Window> = opened.iter().map(|framed| framed.window.clone()).collect();
    (programs, windows.try_into().unwrap())
}

fn zone_of(world: &mut World, window: &Window) -> Fills {
    world.desktop.shell_mut().windows.fills(window)
}

fn group_of(world: &mut World, window: &Window) -> u32 {
    world.desktop.shell_mut().windows.group_of(window)
}

fn frame_of(world: &mut World, window: &Window) -> Rectangle<i32, Logical> {
    world.desktop.shell_mut().windows.framed(window).unwrap().frame()
}

const LEFT: Fills = Fills::Zone(Zone::Half(Side::Left));
const RIGHT: Fills = Fills::Zone(Zone::Half(Side::Right));

/// Snaps `window` to `fills`, as the person does.
fn snap(world: &mut World, window: &Window, fills: Fills) {
    let shell = world.desktop.shell_mut();
    shell.windows.fill(window, fills);
    // Whatever has the person move windows says so.
    shell.changed.windows = true;
    world.settle();
}

#[test]
fn windows_side_by_side_are_a_group_until_one_is_maximized_moved_or_closed() {
    let mut world = World::one_screen();
    let (programs, [one, two, three]) = shown::<3>(&mut world);
    snap(&mut world, &one, LEFT);
    assert_eq!(group_of(&mut world, &one), 0);
    snap(&mut world, &two, RIGHT);
    let group = group_of(&mut world, &one);
    assert!(group != 0 && group_of(&mut world, &two) == group);
    // A third takes the place of the one it overlaps, which stays where
    // it is.
    let upper = Fills::Zone(Zone::Quarter(Side::Right, Level::Upper));
    snap(&mut world, &three, upper);
    assert_eq!([group_of(&mut world, &one), group_of(&mut world, &three)], [group; 2]);
    assert_eq!((group_of(&mut world, &two), zone_of(&mut world, &two)), (0, RIGHT));
    // Maximized it leaves, and a group of one is none.
    snap(&mut world, &three, Fills::All);
    assert_eq!([group_of(&mut world, &one), group_of(&mut world, &three)], [0; 2]);
    snap(&mut world, &two, RIGHT);
    let next = group_of(&mut world, &one);
    assert!(next > group);
    let [first, second, _] = programs;
    second.ends(&mut world);
    world.settle();
    assert_eq!(group_of(&mut world, &one), 0);
    drop(first);
}

#[test]
fn a_window_that_is_taken_to_another_desktop_or_screen_leaves_its_group() {
    let mut world = World::new(&[Some((1024, 768)), Some((1024, 768))], false);
    let (_programs, [one, two]) = shown::<2>(&mut world);
    snap(&mut world, &one, LEFT);
    snap(&mut world, &two, RIGHT);
    assert_ne!(group_of(&mut world, &one), 0);
    let shell = world.desktop.shell_mut();
    shell.windows.next_screen(&two, false);
    shell.changed.windows = true;
    world.settle();
    assert_eq!([group_of(&mut world, &one), group_of(&mut world, &two)], [0; 2]);
}

#[test]
fn showing_a_group_brings_all_of_it_forward_with_the_keyboard_on_the_last_used() {
    let mut world = World::one_screen();
    let (_programs, [one, two, three]) = shown::<3>(&mut world);
    snap(&mut world, &one, LEFT);
    snap(&mut world, &two, RIGHT);
    let group = group_of(&mut world, &one);
    let shell = world.desktop.shell_mut();
    shell.focus(Some(&one));
    shell.minimize(&one);
    shell.focus(Some(&three));
    world.settle();
    // A minimized window stays in its group.
    assert_eq!(group_of(&mut world, &one), group);
    world.desktop.shell_mut().show_group(group);
    world.settle();
    let shell = world.desktop.shell_mut();
    let order: Vec<Window> = shell.windows.stacked().map(|framed| framed.window.clone()).collect();
    assert_eq!(order, [one.clone(), two.clone(), three]);
    assert_eq!(shell.active(), Some(&one));
}

#[test]
fn arranging_lays_the_windows_into_a_layout_or_another_and_puts_them_back() {
    let mut world = World::one_screen();
    let (_programs, [one, two, three]) = shown::<3>(&mut world);
    let output = world.desktop.shell_mut().windows.space.outputs().next().unwrap().clone();
    let name = output.name();
    let before = [&one, &two, &three].map(|window| frame_of(&mut world, window));
    // Those a layout has no zone for stay as they are.
    world.desktop.shell_mut().arrange(&output, Some(Layout::Halves));
    world.settle();
    let halves = [&three, &two, &one].map(|window| zone_of(&mut world, window));
    assert_eq!(halves, [LEFT, RIGHT, Fills::Nothing]);
    world.desktop.shell_mut().arrange(&output, Some(Layout::Stacked));
    world.settle();
    // The last used has the large zone.
    assert_eq!(zone_of(&mut world, &three), LEFT);
    let upper = Fills::Zone(Zone::Quarter(Side::Right, Level::Upper));
    let lower = Fills::Zone(Zone::Quarter(Side::Right, Level::Lower));
    assert_eq!([zone_of(&mut world, &two), zone_of(&mut world, &one)], [upper, lower]);
    assert!(group_of(&mut world, &one) != 0);
    assert!(world.desktop.shell_mut().windows.arranged(&name));
    world.desktop.shell_mut().arrange(&output, None);
    world.settle();
    for (window, frame) in [&one, &two, &three].into_iter().zip(before) {
        assert_eq!(zone_of(&mut world, window), Fills::Nothing);
        assert_eq!(frame_of(&mut world, window).loc, frame.loc);
    }
    assert!(!world.desktop.shell_mut().windows.arranged(&name));
}

#[test]
fn one_window_has_the_first_zone_and_a_change_ends_the_arrangement() {
    let mut world = World::one_screen();
    let (_programs, [one]) = shown::<1>(&mut world);
    let output = world.desktop.shell_mut().windows.space.outputs().next().unwrap().clone();
    world.desktop.shell_mut().arrange(&output, Some(Layout::Halves));
    world.settle();
    assert_eq!(zone_of(&mut world, &one), LEFT);
    assert!(world.desktop.shell_mut().windows.arranged(&output.name()));
    let _other = shown_one(&mut world);
    assert!(!world.desktop.shell_mut().windows.arranged(&output.name()));
}

#[test]
fn an_arrangement_stays_with_its_desktop_as_the_desktops_move_and_close() {
    let mut world = World::one_screen();
    let (_programs, [one, two]) = shown::<2>(&mut world);
    let output = world.desktop.shell_mut().windows.space.outputs().next().unwrap().clone();
    let name = output.name();
    let before = [&one, &two].map(|window| frame_of(&mut world, window).loc);
    world.desktop.shell_mut().arrange(&output, Some(Layout::Halves));
    let windows = &mut world.desktop.shell_mut().windows;
    // Another desktop comes before it, and is not the arranged one.
    for (change, holds) in [
        (Desk::Append, true),
        (Desk::Carry(0, 1), true),
        (Desk::Show(0), false),
        (Desk::Show(1), true),
        (Desk::CloseAt(0), true),
    ] {
        assert!(windows.desk(&name, change, None).is_some());
        assert_eq!(windows.arranged(&name), holds, "{change:?}");
    }
    world.desktop.shell_mut().arrange(&output, None);
    world.settle();
    assert_eq!([&one, &two].map(|window| frame_of(&mut world, window).loc), before);
}

/// One more window.
fn shown_one(world: &mut World) -> Program {
    let program = world.program();
    world.show(&program, SIZE, 20);
    program
}

#[test]
fn windows_are_arranged_and_snapped_in_the_work_area_of_their_own_screen() {
    let mut world = World::new(&[Some((1024, 768)), Some((1024, 768))], false);
    let (_programs, [one, two]) = shown::<2>(&mut world);
    let windows = &mut world.desktop.shell_mut().windows;
    let screens = windows.screens();
    let taskbar = Reserved { bottom: 48, ..Reserved::default() };
    windows.reserve(&screens[1].0, taskbar);
    windows.next_screen(&two, false);
    let first = frame_of(&mut world, &one);
    let windows = &mut world.desktop.shell_mut().windows;
    let outputs: Vec<_> = windows.space.outputs().cloned().collect();
    let second = outputs.iter().find(|output| output.name() == screens[1].0).unwrap().clone();
    world.desktop.shell_mut().arrange(&second, Some(Layout::Halves));
    world.settle();
    assert_eq!(zone_of(&mut world, &two), LEFT);
    assert_eq!(frame_of(&mut world, &one), first);
    // A layout chosen on the second screen snaps there, above what the
    // taskbar keeps.
    let third = Zone::Third(Place::Right);
    let columns = Layout::Columns;
    let windows = &mut world.desktop.shell_mut().windows;
    windows.snap_in(&one, &screens[1].0, columns, third);
    let area = windows.area_in(&screens[1].0, columns, third).unwrap();
    assert_eq!((area.loc.y, area.size.h), (screens[1].1.loc.y, 768 - 48));
    assert_eq!(windows.framed(&one).unwrap().screen(), screens[1].0);
    assert_eq!(windows.framed(&one).unwrap().fills(), Fills::Zone(third));
}

#[test]
fn the_snap_bar_comes_down_at_the_top_of_the_work_area_under_a_panel_there() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, 5);
    let windows = &mut world.desktop.shell_mut().windows;
    let screen = windows.screens()[0].0.clone();
    windows.reserve(&screen, Reserved { top: 48, ..Reserved::default() });
    world.settle();
    let at: Point<i32, Logical> =
        world.desktop.shell_mut().windows.opened()[0].frame().loc + Point::from((60, 12));
    world.point(at.x, at.y);
    world.button(BTN_LEFT, true);
    world.point(at.x, at.y + 10);
    world.point(100, 90);
    wait(&mut world, 200);
    world.settle();
    assert_eq!(world.colour(BAR.0 as u32 + 12, 30), BACKGROUND);
    assert_ne!(world.colour(BAR.0 as u32 + 12, 48 + 30), BACKGROUND);
    world.button(BTN_LEFT, false);
}
