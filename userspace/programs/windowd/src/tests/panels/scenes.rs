// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The views of the desktop's that move the windows of a screen about
//! (`dukovo_shell_scene_v1`): where they have the windows, how these get
//! there and back, what reaches a program meanwhile, and what ends a view.

use display_pattern::pattern;
use input::abi::{BTN_LEFT, KEY_A, KEY_D, KEY_ESC, KEY_LEFTMETA};
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::utils::Rectangle;
use window_frame::theme::{Scheme, Source};
use window_frame::{Rect, Theme};
use window_protocols::client::{SceneTarget, SceneTold, ShellScene};
use window_protocols::shell::{EVERY_DESKTOP, MOVE_MOST_MS, SceneKind, WHOLE, manager};
use window_test::panels::{Ink, Layer, Lies, Paper};
use window_test::{Client, Heard};

use super::{Desk, MANAGER, TASKBAR, corner, is_error};
use crate::plates;
use crate::scenes::{Asked, Target};
use crate::screens::BACKGROUND;
use crate::settings::Looks;
use crate::shell_protocol::{HANGS_NS, scenes};
use crate::tests::desktopd::Desktopd;
use crate::tests::direct::fills;
use crate::tests::glass::dress;
use crate::tests::moving::{
    SIZE, Shot, frames, is_about, is_at_rest, own_corner, pass, press, titled_at,
};
use crate::tests::screens::{pixel, to_second};
use crate::tests::{Program, World, framed};

/// Where the windows' frames have their corners, and where a view has them.
pub(super) const AT: (i32, i32) = (60, 60);
pub(super) const THERE: (i32, i32) = (600, 400);

/// A desktopd with a view of the first screen, which moves nothing yet.
fn view(world: &mut World) -> (Desktopd, ShellScene) {
    view_of(world, SceneKind::Spread)
}

/// The same, with a view of this `kind`.
fn view_of(world: &mut World, kind: SceneKind) -> (Desktopd, ShellScene) {
    let desktopd = Desktopd::on(world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let scene = desktopd.shell.scene(&output, kind).unwrap();
    desktopd.catches_up(world);
    (desktopd, scene)
}

/// Has the desktop take in what desktopd asked for, and wait for nothing
/// that comes of it.
pub(super) fn is_heard(world: &mut World, desktopd: &Desktopd) {
    world.ask(&desktopd.program, |client| client.caught_up().unwrap());
}

/// The number of the window whose title is `title`.
pub(super) fn number(world: &mut World, desktopd: &Desktopd, title: &str) -> u64 {
    let list = desktopd.list(world);
    list.windows.iter().find(|window| window.title == title).unwrap().id
}

/// The place whose corner is at `corner` that a frame of a window fills at
/// its own size.
pub(super) fn as_large(corner: (i32, i32)) -> (i32, i32, u32, u32) {
    let (layout, _) = framed(SIZE);
    (corner.0, corner.1, layout.frame.w as u32, layout.frame.h as u32)
}

/// A desktop with one window at [`AT`], and a view that has it at [`THERE`]
/// with its next commit.
pub(super) struct Viewed {
    pub(super) world: World,
    pub(super) program: Program,
    pub(super) desktopd: Desktopd,
    pub(super) scene: ShellScene,
}

impl Viewed {
    fn new() -> Viewed {
        Viewed::of(SceneKind::Spread)
    }

    pub(super) fn of(kind: SceneKind) -> Viewed {
        let mut world = World::one_screen();
        let program = titled_at(&mut world, AT, 7, "One");
        let (desktopd, scene) = view_of(&mut world, kind);
        let mut viewed = Viewed { world, program, desktopd, scene };
        viewed.goes("One", as_large(THERE), WHOLE);
        viewed
    }

    /// Has the next commit take the window called `title` to `place`.
    pub(super) fn goes(&mut self, title: &str, place: (i32, i32, u32, u32), strength: u32) {
        let window = number(&mut self.world, &self.desktopd, title);
        let target = SceneTarget { window, place, strength };
        self.scene.set_target(target, &self.desktopd.windows).unwrap();
    }

    /// Commits the view, and waits until it is where it goes.
    pub(super) fn commits(&mut self, duration_ms: u32) {
        self.scene.commit(duration_ms).unwrap();
        self.desktopd.catches_up(&mut self.world);
    }

    /// Leaves it, and waits until the windows are in their places.
    pub(super) fn leaves(&mut self, duration_ms: u32) {
        self.scene.leave(duration_ms).unwrap();
        self.desktopd.catches_up(&mut self.world);
    }

    /// What it was told of the view since this was last asked.
    fn told(&mut self) -> Vec<SceneTold> {
        self.desktopd.catches_up(&mut self.world);
        self.scene.told()
    }

    pub(super) fn shot(&mut self) -> Shot {
        Shot::of(&mut self.world, 0)
    }

    /// The name of the first screen.
    pub(super) fn screen(&mut self) -> String {
        self.world.desktop.shell().windows.screens()[0].0.clone()
    }
}

/// Whether `shot` shows the window of `seed` with its frame's corner at
/// `corner`, as large as it is. Its lower corners are round, and not looked
/// at.
fn has(shot: &Shot, corner: (i32, i32), seed: u32) -> bool {
    let own = own_corner(corner);
    shot.has_window(own, Rect::new(own.0, own.1, SIZE.0 as i32, SIZE.1 as i32 - 20), seed)
}

#[test]
fn a_second_view_of_a_screen_and_one_of_no_known_kind_are_errors() {
    let mut world = World::one_screen();
    let (desktopd, _scene) = view(&mut world);
    let output = world.ask(&desktopd.program, |client| client.outputs()[0].clone());
    let _second = desktopd.shell.scene(&output, SceneKind::Overview).unwrap();
    let why = world.ask(&desktopd.program, |client| client.caught_up().unwrap_err());
    is_error(&why, MANAGER, manager::BAD_SCENE);
    let made = scenes::get(world.desktop.shell(), ObjectId::null(), None, 2);
    assert_eq!(made.err().map(|fault| fault.0), Some(manager::BAD_SCENE));
}

#[test]
fn a_view_that_was_left_or_let_go_of_makes_room_for_the_next() {
    let mut viewed = Viewed::new();
    viewed.commits(0);
    viewed.leaves(0);
    assert_eq!(viewed.told(), [SceneTold::Arrived, SceneTold::Left]);
    for _ in 0..2 {
        let output =
            viewed.world.ask(&viewed.desktopd.program, |client| client.outputs()[0].clone());
        let next = viewed.desktopd.shell.scene(&output, SceneKind::Spread).unwrap();
        next.commit(0).unwrap();
        assert!(!viewed.desktopd.is_ended(&mut viewed.world));
        drop(next);
        viewed.desktopd.catches_up(&mut viewed.world);
    }
    assert!(has(&viewed.shot(), AT, 7));
}

#[test]
fn nothing_goes_anywhere_before_the_commit() {
    let mut viewed = Viewed::new();
    let before = viewed.shot();
    viewed.scene.set_ground(0).unwrap();
    assert_eq!(viewed.told(), []);
    assert_eq!(before, viewed.shot());
    is_at_rest(&mut viewed.world);
    viewed.commits(0);
    assert!(has(&viewed.shot(), THERE, 7));
}

#[test]
fn a_view_takes_its_time_there_and_back_and_shows_at_rest_what_one_without_motion_does() {
    let shots = |motion: bool, duration_ms: u32| {
        let mut viewed = Viewed::new();
        viewed.goes("One", (500, 300, 200, 150), WHOLE);
        viewed.world.motion(motion);
        viewed.world.settle();
        let before = viewed.shot();
        viewed.scene.commit(duration_ms).unwrap();
        is_heard(&mut viewed.world, &viewed.desktopd);
        let (_, took_there) = frames(&mut viewed.world);
        assert_eq!(viewed.told(), [SceneTold::Arrived]);
        is_at_rest(&mut viewed.world);
        let there = viewed.shot();
        viewed.scene.leave(duration_ms).unwrap();
        is_heard(&mut viewed.world, &viewed.desktopd);
        let (_, took_back) = frames(&mut viewed.world);
        assert_eq!(viewed.told(), [SceneTold::Left]);
        is_at_rest(&mut viewed.world);
        assert_eq!(before, viewed.shot(), "the window is not as it was");
        (there, took_there, took_back)
    };
    let (moved, there, back) = shots(true, 300);
    assert!(is_about(there, 300) && is_about(back, 300), "{there} {back}");
    let (at_once, there, _) = shots(true, 0);
    assert!(there < 20 && moved == at_once, "{there}");
    let (still, there, back) = shots(false, 300);
    // It is there with the first frame, and how it was fades out over it.
    assert!(is_about(there, 100) && is_about(back, 100), "{there} {back}");
    assert_eq!(moved, still);
    // No view takes longer than this, whatever desktopd says.
    let (_, there, _) = shots(true, u32::MAX);
    assert!(there <= u64::from(MOVE_MOST_MS) + 45, "{there}");
}

#[test]
fn a_window_is_shown_whole_and_in_the_middle_of_its_place_whatever_the_shape_of_that() {
    let mut viewed = Viewed::new();
    let (_, _, wide, high) = as_large(THERE);
    // As high as the frame at half its size, and much wider.
    viewed.goes("One", (300, 300, 600, high / 2), WHOLE);
    viewed.commits(0);
    let (left, right) = viewed.shot().reaches(300 + high as i32 / 4).unwrap();
    // The window's shadow falls beside it.
    let (from, to) = (600 - wide as i32 / 4, 600 + wide as i32 / 4);
    assert!((from - 20..=from).contains(&left) && (to - 1..to + 20).contains(&right));
}

#[test]
fn in_high_contrast_a_small_window_at_rest_has_its_line_around_it() {
    let mut viewed = Viewed::new();
    dress(&mut viewed.world, Looks { scheme: Scheme::HighContrast, ..Looks::default() });
    let (_, _, wide, high) = as_large(THERE);
    viewed.goes("One", (300, 300, wide / 2, high / 2), WHOLE);
    viewed.commits(0);
    let shot = viewed.shot();
    // The ground is black, and so is the frame within its line.
    let (column, row) = (300 + wide as i32 / 4, 300 + high as i32 / 4);
    let across = |x: &i32| shot.at(*x, row) != [0; 3];
    let down = |y: &i32| shot.at(column, *y) != [0; 3];
    let (left, right) = ((0..1024).find(across).unwrap(), (0..1024).rfind(across).unwrap());
    let (top, bottom) = ((0..700).find(down).unwrap(), (0..700).rfind(down).unwrap());
    let looks = Source::built_in();
    let line = looks.theme(looks.chosen(Scheme::HighContrast, None, None)).active.outline;
    for (x, y) in [(left, row), (right, row), (column, top), (column, bottom)] {
        assert_eq!(shot.at(x, y), [line.red, line.green, line.blue], "({x}, {y})");
    }
}

#[test]
fn a_window_without_a_place_does_not_show_and_a_minimized_one_with_one_does() {
    let mut viewed = Viewed::new();
    let minimized = titled_at(&mut viewed.world, (60, 400), 8, "Two");
    viewed.world.ask(&minimized, |client| client.minimize().unwrap());
    viewed.world.settle();
    let before = viewed.shot();
    let one = number(&mut viewed.world, &viewed.desktopd, "One");
    viewed.scene.unset_target(one, &viewed.desktopd.windows).unwrap();
    viewed.goes("Two", as_large(THERE), WHOLE);
    viewed.commits(0);
    let shot = viewed.shot();
    assert!(has(&shot, THERE, 8) && shot.is_bare(Rect::new(0, 0, 560, 768)));
    viewed.leaves(0);
    assert_eq!(before, viewed.shot());
}

#[test]
fn a_minimized_window_that_a_view_shows_is_drawn_on_by_its_program() {
    let mut viewed = Viewed::new();
    viewed.world.ask(&viewed.program, |client| client.minimize().unwrap());
    viewed.commits(0);
    // It is told of the frame that shows what it drew.
    viewed.world.show(&viewed.program, SIZE, 9);
    assert!(has(&viewed.shot(), THERE, 9));
}

#[test]
fn a_window_that_ended_is_passed_over() {
    let mut viewed = Viewed::new();
    let gone = titled_at(&mut viewed.world, (60, 400), 8, "Two");
    viewed.goes("Two", as_large((60, 400)), WHOLE);
    gone.ends(&mut viewed.world);
    viewed.commits(0);
    let shot = viewed.shot();
    assert!(has(&shot, THERE, 7) && shot.is_bare(Rect::new(0, 380, 560, 388)));
    assert_eq!(viewed.told(), [SceneTold::Arrived]);
}

#[test]
fn windows_lie_as_they_are_stacked_and_the_one_in_front_over_all() {
    let mut viewed = Viewed::new();
    let _two = titled_at(&mut viewed.world, (60, 400), 8, "Two");
    viewed.goes("Two", as_large(THERE), WHOLE);
    viewed.commits(0);
    assert!(has(&viewed.shot(), THERE, 8));
    let one = number(&mut viewed.world, &viewed.desktopd, "One");
    viewed.scene.set_front(one, &viewed.desktopd.windows).unwrap();
    viewed.commits(0);
    assert!(has(&viewed.shot(), THERE, 7));
    // It is in front for one commit, and the order of the windows its own.
    viewed.commits(0);
    assert!(has(&viewed.shot(), THERE, 8));
    assert_eq!(viewed.world.desktop.titles_shown(), ["One", "Two"]);
}

#[test]
fn what_lies_behind_the_windows_is_as_dark_as_the_view_has_it_and_the_panels_are_not() {
    let mut world = World::one_screen();
    let _one = titled_at(&mut world, AT, 7, "One");
    let desk = Desk::on(&mut world);
    let gives = |client: &mut Client| client.paper(0, EVERY_DESKTOP, Paper::of((1024, 768), 1));
    desk.does(&mut world, gives);
    let over = Lies { margin: [THERE.1, 0, 0, THERE.0], ..corner((40, 40)) };
    desk.shows(&mut world, Layer::Background, corner((40, 40)), Ink::Shade(200, 255));
    desk.shows(&mut world, Layer::Panel, TASKBAR, Ink::Shade(200, 255));
    desk.shows(&mut world, Layer::Top, over, Ink::Shade(90, 255));
    let before = Shot::of(&mut world, 0);
    // The program that has the panels has no view to ask for.
    let shell = world.desktop.shell();
    let window = shell.windows.opened()[0].window.clone();
    let (x, y, wide, high) = as_large(THERE);
    let within = Rectangle::new((x, y).into(), (wide as i32, high as i32).into());
    let targets = vec![Target { window, within, strength: 1.0 }];
    let screen = shell.windows.screens()[0].0.clone();
    shell.windows.commit_scene(&screen, &Asked { targets, front: None, ground: 0.5 }, 0);
    shell.changed.windows = true;
    world.settle();
    let shot = Shot::of(&mut world, 0);
    for (x, y) in [(20, 20), (500, 200), (300, 600)] {
        let halves = before.at(x, y).map(|part| part / 2);
        let near = shot.at(x, y).iter().zip(halves).all(|(part, half)| part.abs_diff(half) < 3);
        assert!(near, "({x}, {y}): {:?}, half of {:?}", shot.at(x, y), before.at(x, y));
    }
    let own = own_corner(THERE);
    assert!(shot.has_window(own, Rect::new(own.0 + 40, own.1 + 40, 200, 100), 7));
    // The taskbar is as ever, and the panels on top lie over the windows.
    assert_eq!((shot.at(500, 750), shot.at(620, 420)), ([200; 3], [90; 3]));
}

#[test]
fn a_view_turns_round_from_where_the_windows_are() {
    let mut viewed = Viewed::new();
    viewed.world.motion(true);
    viewed.world.settle();
    let before = viewed.shot();
    viewed.scene.commit(200).unwrap();
    is_heard(&mut viewed.world, &viewed.desktopd);
    pass(&mut viewed.world, 40);
    // The window goes down as it goes right, so no row shows it all the way.
    let edge = |shot: &Shot| {
        (0..700).step_by(20).filter_map(|y| shot.reaches(y)).map(|(left, _)| left).min()
    };
    let left = edge(&viewed.shot()).unwrap();
    assert!((AT.0..THERE.0).contains(&left), "{left}");
    viewed.scene.leave(200).unwrap();
    is_heard(&mut viewed.world, &viewed.desktopd);
    let (shots, _) = frames(&mut viewed.world);
    let lefts: Vec<i32> = shots.iter().filter_map(edge).collect();
    // The first frame may be one more of the way there.
    assert!(lefts[1..].is_sorted_by(|one, other| one >= other), "{lefts:?}");
    // The view did not arrive.
    assert_eq!(viewed.told(), [SceneTold::Left]);
    assert_eq!(before, viewed.shot());
}

#[test]
fn a_window_that_has_no_place_any_more_fades_out_where_it_is() {
    let mut viewed = Viewed::new();
    viewed.world.motion(true);
    let one = number(&mut viewed.world, &viewed.desktopd, "One");
    viewed.scene.unset_target(one, &viewed.desktopd.windows).unwrap();
    viewed.scene.commit(200).unwrap();
    is_heard(&mut viewed.world, &viewed.desktopd);
    let (shots, _) = frames(&mut viewed.world);
    let (x, y) = own_corner((AT.0 + 50, AT.1 + 50));
    let own = pattern::colour(7, 50, 50);
    for shot in &shots {
        assert!(shot.is_bare(Rect::new(500, 0, 524, 768)));
        // The desktop shows through it, and it turns no darker than that.
        for (part, (own, ground)) in shot.at(x, y).iter().zip(own.iter().zip(&BACKGROUND)) {
            assert!((own.min(ground)..=own.max(ground)).contains(&part), "{:?}", shot.at(x, y));
        }
    }
    assert!(![own, BACKGROUND].contains(&shots[1].at(x, y)));
    assert!(shots.last().unwrap().is_bare(Rect::new(0, 0, 1024, 768)));
}

#[test]
fn a_window_that_opens_while_a_view_shows_waits_until_that_is_left() {
    let mut viewed = Viewed::new();
    viewed.commits(0);
    let program = viewed.world.program();
    viewed.world.ask(&program, |client| client.show(SIZE, 9).unwrap());
    viewed.world.settle();
    let shot = viewed.shot();
    assert!(has(&shot, THERE, 7) && shot.is_bare(Rect::new(0, 0, 560, 768)));
    viewed.leaves(0);
    let place = viewed.world.desktop.shell().windows.opened().last().unwrap().frame().loc;
    assert!(has(&viewed.shot(), (place.x, place.y), 9));
}

#[test]
fn no_pointer_button_or_wheel_reaches_a_window_of_a_view_and_the_keys_do() {
    let mut viewed = Viewed::new();
    viewed.world.point(200, 200);
    viewed.world.settle();
    viewed.world.told(&viewed.program);
    viewed.commits(0);
    let heard = viewed.world.told(&viewed.program);
    assert!(heard.contains(&Heard::Leave), "{heard:?}");
    // Neither where the window was nor where the view has it.
    for at in [(200, 200), (THERE.0 + 100, THERE.1 + 100)] {
        viewed.world.click(at.0, at.1);
        let now = viewed.world.now();
        viewed.world.desktop.wheel(now, 120, 0);
    }
    viewed.world.tap(KEY_A);
    let heard = viewed.world.told(&viewed.program);
    let code = u32::from(KEY_A);
    assert_eq!(heard, [true, false].map(|pressed| Heard::Key { code, pressed }));
    viewed.leaves(0);
    viewed.world.click(200, 200);
    let heard = viewed.world.told(&viewed.program);
    let code = u32::from(BTN_LEFT);
    assert!(heard.contains(&Heard::Button { code, pressed: true }), "{heard:?}");
}

#[test]
fn a_menu_of_a_window_is_done_as_a_view_begins() {
    let mut viewed = Viewed::new();
    viewed
        .world
        .ask(&viewed.program, |client| client.popup((100, 80), (20, 20), 9, false).unwrap());
    viewed.world.settle();
    viewed.commits(0);
    viewed.world.heard(&viewed.program, |heard| *heard == Heard::PopupDone);
}

#[test]
fn a_window_whose_pixels_the_screen_shows_straight_is_drawn_while_a_view_has_it() {
    let mut world = World::one_screen();
    let program = world.program();
    fills(&mut world, &program, 7);
    assert!(world.desktop.straight(0).0.is_some());
    let (desktopd, scene) = view(&mut world);
    let window = desktopd.window(&mut world, 0).id;
    let target = SceneTarget { window, place: (100, 100, 512, 384), strength: WHOLE };
    scene.set_target(target, &desktopd.windows).unwrap();
    scene.commit(0).unwrap();
    desktopd.catches_up(&mut world);
    assert!(world.desktop.straight(0).0.is_none());
    let shot = Shot::of(&mut world, 0);
    assert_eq!((shot.at(50, 50), shot.at(700, 600)), (BACKGROUND, BACKGROUND));
    scene.leave(0).unwrap();
    desktopd.catches_up(&mut world);
    assert!(world.desktop.straight(0).0.is_some());
}

#[test]
fn a_view_is_over_and_the_windows_in_their_places_as_the_session_is_locked() {
    let mut viewed = Viewed::new();
    let before = viewed.shot();
    viewed.commits(0);
    let now = viewed.world.now();
    viewed.world.desktop.lock(true, now);
    assert_eq!(viewed.told(), [SceneTold::Arrived, SceneTold::Closed]);
    // What it still asks is passed over.
    viewed.commits(0);
    assert_eq!(viewed.told(), []);
    let now = viewed.world.now();
    viewed.world.desktop.lock(false, now);
    viewed.world.settle();
    assert_eq!(before, viewed.shot());
}

#[test]
fn a_view_is_over_as_the_desktop_has_not_the_screens() {
    let mut viewed = Viewed::new();
    let before = viewed.shot();
    viewed.commits(0);
    viewed.world.kernel.borrow_mut().lend(false);
    viewed.world.hear_layer();
    viewed.world.settle();
    viewed.world.kernel.borrow_mut().lend(true);
    viewed.world.settle();
    assert_eq!(viewed.told(), [SceneTold::Arrived, SceneTold::Closed]);
    assert_eq!(before, viewed.shot());
}

#[test]
fn a_view_is_over_with_its_screen_and_the_view_of_another_goes_on() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let _one = titled_at(&mut world, AT, 7, "One");
    to_second(&mut world);
    let (desktopd, first) = view(&mut world);
    let outputs = world.ask(&desktopd.program, |client| client.outputs());
    let second = desktopd.shell.scene(&outputs[1], SceneKind::Spread).unwrap();
    let window = desktopd.window(&mut world, 0).id;
    let target = SceneTarget { window, place: as_large(THERE), strength: WHOLE };
    first.set_target(target, &desktopd.windows).unwrap();
    for scene in [&first, &second] {
        scene.commit(0).unwrap();
    }
    desktopd.catches_up(&mut world);
    world.kernel.borrow_mut().found(1, None);
    world.settle();
    desktopd.catches_up(&mut world);
    assert_eq!(second.told(), [SceneTold::Arrived, SceneTold::Closed]);
    assert_eq!(first.told(), [SceneTold::Arrived]);
    assert!(has(&Shot::of(&mut world, 0), THERE, 7));
}

#[test]
fn a_view_moves_the_windows_of_its_own_screen_alone() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let _one = titled_at(&mut world, AT, 7, "One");
    to_second(&mut world);
    let two = world.program();
    world.show(&two, SIZE, 8);
    world.settle();
    let place = world.desktop.shell().windows.opened().last().unwrap().frame().loc;
    let own = own_corner((place.x - 1024, place.y));
    let before = pixel(&mut world, 1, own);
    let (desktopd, scene) = view(&mut world);
    scene.commit(0).unwrap();
    desktopd.catches_up(&mut world);
    assert!(Shot::of(&mut world, 0).is_bare(Rect::new(0, 0, 1024, 768)));
    assert_eq!(pixel(&mut world, 1, own), before);
}

#[test]
fn a_view_is_over_as_desktopd_ends_or_hangs() {
    for hangs in [true, false] {
        let mut viewed = Viewed::new();
        let before = viewed.shot();
        viewed.commits(0);
        assert_ne!(before, viewed.shot());
        if hangs {
            // It is asked whether it runs as it is sent a key.
            viewed.world.tap(KEY_LEFTMETA);
            viewed.desktopd.catches_up(&mut viewed.world);
            assert_ne!(before, viewed.shot(), "it has a second to answer");
            viewed.world.kernel.borrow_mut().pass(HANGS_NS);
            viewed.world.settle();
            // What windowd shows in its place is put away.
            viewed.world.tap(KEY_ESC);
            viewed.world.settle();
            is_heard(&mut viewed.world, &viewed.desktopd);
            assert_eq!(viewed.scene.told(), [SceneTold::Arrived, SceneTold::Closed]);
            assert_eq!(before, viewed.shot());
        } else {
            let Viewed { mut world, desktopd, scene, program: _program } = viewed;
            drop((scene, desktopd));
            world.settle();
            assert_eq!(before, Shot::of(&mut world, 0));
        }
    }
}

/// How many frames of the motion that `viewed` begins show plates, and how
/// many do not, on a machine that takes `lag_ns` longer for each frame.
fn plates_shown(viewed: &mut Viewed, lag_ns: u64) -> (usize, usize) {
    is_heard(&mut viewed.world, &viewed.desktopd);
    let screen = viewed.screen();
    let (color, _) = plates::colors(&Theme::basic(), false);
    let (mut plates, mut others) = (0, 0);
    while viewed.world.desktop.shell().windows.views.moves_on(&screen) {
        let showed = viewed.world.showed();
        viewed.world.turn();
        if viewed.world.showed() > showed {
            viewed.world.kernel.borrow_mut().pass(lag_ns);
        }
        let is_plate = viewed.shot().count([color.red, color.green, color.blue]) > 40_000;
        *(if is_plate { &mut plates } else { &mut others }) += 1;
    }
    is_at_rest(&mut viewed.world);
    (plates, others)
}

#[test]
fn a_machine_that_misses_three_beats_moves_plates_and_shows_the_windows_at_rest() {
    let mut viewed = Viewed::new();
    viewed.world.motion(true);
    viewed.world.settle();
    let before = viewed.shot();
    // One that keeps its beat moves the windows themselves.
    viewed.scene.commit(1000).unwrap();
    assert_eq!(plates_shown(&mut viewed, 0).0, 0);
    let there = viewed.shot();
    viewed.scene.leave(1000).unwrap();
    let (plates, others) = plates_shown(&mut viewed, 50_000_000);
    assert!(plates > 3 && others > 1, "{plates} {others}");
    assert_eq!(before, viewed.shot(), "the window is not itself at rest");
    // The next motion begins with plates, however fast.
    viewed.scene.commit(200).unwrap();
    let (plates, others) = plates_shown(&mut viewed, 0);
    assert!(plates > 3 * others, "{plates} {others}");
    assert_eq!(there, viewed.shot());
}

#[test]
fn fingers_drive_a_view_and_finish_it_or_take_it_back() {
    for on in [true, false] {
        let mut viewed = Viewed::new();
        viewed.world.motion(true);
        viewed.world.settle();
        let before = viewed.shot();
        viewed.scene.commit(200).unwrap();
        is_heard(&mut viewed.world, &viewed.desktopd);
        let screen = viewed.screen();
        viewed.world.desktop.shell().follow_scene(&screen, 0.5);
        viewed.world.settle();
        let half = ((AT.0 + THERE.0) / 2, (AT.1 + THERE.1) / 2);
        assert!(has(&viewed.shot(), half, 7), "{on}");
        // No clock moves what fingers hold.
        pass(&mut viewed.world, 500);
        assert!(has(&viewed.shot(), half, 7), "{on}");
        viewed.world.desktop.shell().let_go_of_scene(&screen, on);
        let (_, took) = frames(&mut viewed.world);
        assert!(is_about(took, 100), "{took}");
        // Back from the first commit, the view is over.
        let told = if on { SceneTold::Arrived } else { SceneTold::Closed };
        assert_eq!(viewed.told(), [told]);
        let shot = viewed.shot();
        assert!(if on { has(&shot, THERE, 7) } else { shot == before }, "{on}");
        is_at_rest(&mut viewed.world);
    }
}

#[test]
fn a_desk_that_was_cleared_begins_a_view_from_its_edges_and_has_them_again() {
    let mut viewed = Viewed::new();
    press(&mut viewed.world, &[KEY_LEFTMETA], KEY_D);
    viewed.world.settle();
    let edges = viewed.shot();
    viewed.commits(0);
    assert!(has(&viewed.shot(), THERE, 7));
    viewed.leaves(0);
    assert_eq!(edges, viewed.shot());
}
