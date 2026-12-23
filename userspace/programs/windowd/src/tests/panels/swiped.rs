// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The swipes of three and four fingers that desktopd's views follow: a view
//! that comes and goes as far as the fingers do, late or after they lifted,
//! what ends a swipe in the middle, and the switcher's panel under three
//! fingers that go sideways.

use input::abi::{KEY_LEFTMETA, KEY_W};
use touchpad::{FLICK, Phase as Step, SWIPE_BEGINS_AT, Toward};
use window_frame::Rect;
use window_protocols::client::{SceneTarget, SceneTold, ShellScene};
use window_protocols::shell::{Key, Phase, SceneKind, WHOLE};

use super::driven::Driven;
use crate::tests::desktopd::titled;
use crate::tests::moving::{SIZE, Shot, frames, is_at_rest, own_corner, press, titled_at};
use crate::tests::screens::to_second;
use crate::tests::{World, framed};

/// Where the window's frame has its corner, where a view has it, and where it
/// is half of the way there.
const AT: (i32, i32) = (60, 60);
const THERE: (i32, i32) = (600, 400);
const HALF: (i32, i32) = (330, 230);

/// How long the views of these tests take by themselves, in milliseconds.
const TAKES_MS: u32 = 200;

/// Three fingers up, and what they open.
const SPREAD: (usize, Toward, Key, SceneKind) = (3, Toward::Up, Key::Spread, SceneKind::Spread);

/// Four, and what they do.
const OVERVIEW: (usize, Toward, Key, SceneKind) =
    (4, Toward::Up, Key::Overview, SceneKind::Overview);

/// The share of the way that arms a swipe at which it is `at` of its own.
fn share(at: f64) -> f64 {
    SWIPE_BEGINS_AT + at * 2.0 * (1.0 - SWIPE_BEGINS_AT)
}

impl Driven {
    /// A desktop whose windows move, with one window at [`AT`].
    fn that_moves() -> Driven {
        let mut world = World::one_screen();
        let program = titled_at(&mut world, AT, 7, "One");
        world.motion(true);
        let mut driven = Driven::on(world, &[]);
        driven.programs.push(program);
        is_at_rest(&mut driven.world);
        driven
    }

    /// `fingers` fingers are `at` of the way of a swipe `toward` a side.
    fn swipes(&mut self, fingers: usize, toward: Toward, at: f64) {
        let now = self.world.now();
        self.world.desktop.swipe_moved(now, fingers, toward, share(at));
        self.world.settle();
    }

    /// They lift there, at `speed`, or do not lift where none is said.
    fn lifts(&mut self, at: f64, speed: Option<f64>) {
        let now = self.world.now();
        self.world.desktop.swipe_ended(now, share(at), speed);
        self.world.settle();
    }

    /// Three fingers sideways come to `step`.
    fn steps(&mut self, toward: Toward, step: Step) {
        let now = self.world.now();
        self.world.desktop.swipe_moved(now, 3, toward, 1.0);
        self.world.desktop.swiped(now, 3, toward, step);
        self.world.settle();
    }

    /// desktopd's view of `kind`, which has the window at [`THERE`] in
    /// [`TAKES_MS`].
    fn opens(&mut self, kind: SceneKind) -> ShellScene {
        let window = self.number(0);
        let scene = self.desk.does(&mut self.world, move |client| {
            let output = client.outputs()[0].clone();
            Ok(client.desktop()?.scene(&output, kind)?)
        });
        let (layout, _) = framed(SIZE);
        let place = (THERE.0, THERE.1, layout.frame.w as u32, layout.frame.h as u32);
        let target = SceneTarget { window, place, strength: WHOLE };
        scene.set_target(target, &self.windows).unwrap();
        scene.commit(TAKES_MS).unwrap();
        self.answers();
        scene
    }

    /// Such a view, there.
    fn has_open(&mut self, kind: SceneKind) -> ShellScene {
        let scene = self.opens(kind);
        frames(&mut self.world);
        assert_eq!(self.told(&scene), [SceneTold::Arrived]);
        self.sent();
        scene
    }

    /// What `scene` was told since this was last asked.
    fn told(&mut self, scene: &ShellScene) -> Vec<SceneTold> {
        self.answers();
        scene.told()
    }

    fn shot(&mut self) -> Shot {
        Shot::of(&mut self.world, 0)
    }

    /// Whether the window shows with its frame's corner at `corner`, but for
    /// a pixel. Its lower corners are round, and not looked at.
    fn shows_at(&mut self, corner: (i32, i32)) -> bool {
        let shot = self.shot();
        let near = |by: i32| {
            let own = own_corner((corner.0 + by, corner.1 + by));
            shot.has_window(own, Rect::new(own.0, own.1, SIZE.0 as i32, SIZE.1 as i32 - 20), 7)
        };
        near(0) || near(-1) || near(1)
    }
}

#[test]
fn a_view_is_as_far_as_the_fingers_are_and_goes_on_or_back_as_they_lift() {
    for (fingers, toward, key, kind) in [SPREAD, OVERVIEW] {
        // Where they lift, how fast, and whether the view comes.
        let ends = [
            (0.6, Some(0.0), true),
            (0.4, Some(0.0), false),
            (0.2, Some(FLICK), true),
            (0.8, Some(-FLICK), false),
            (0.9, None, false),
        ];
        for (at, speed, comes) in ends {
            let mut driven = Driven::that_moves();
            let before = driven.shot();
            // It is asked for as the swipe begins, and once.
            driven.swipes(fingers, toward, 0.0);
            assert_eq!(driven.sent(), [(key, Phase::Pressed, 0)]);
            driven.swipes(fingers, toward, 0.25);
            assert_eq!(before, driven.shot());
            let scene = driven.opens(kind);
            assert!(driven.shows_at((195, 145)), "{at} {speed:?}");
            driven.swipes(fingers, toward, 0.5);
            assert!(driven.shows_at(HALF), "{at} {speed:?}");
            // No clock moves what fingers hold.
            driven.pass(500);
            assert!(driven.shows_at(HALF), "{at} {speed:?}");
            driven.lifts(at, speed);
            frames(&mut driven.world);
            let told = if comes { SceneTold::Arrived } else { SceneTold::Closed };
            assert_eq!(driven.told(&scene), [told], "{at} {speed:?}");
            assert_eq!(driven.sent(), []);
            assert!(if comes { driven.shows_at(THERE) } else { driven.shot() == before });
            is_at_rest(&mut driven.world);
        }
    }
}

#[test]
fn a_view_that_the_fingers_finished_before_it_was_there_comes_by_itself() {
    let mut driven = Driven::that_moves();
    driven.swipes(3, Toward::Up, 0.0);
    driven.lifts(0.8, Some(0.0));
    assert_eq!(driven.sent(), [(Key::Spread, Phase::Pressed, 0)]);
    driven.has_open(SceneKind::Spread);
    assert!(driven.shows_at(THERE) && !driven.lists());
}

#[test]
fn a_view_that_the_fingers_took_back_before_it_was_there_is_closed_as_it_comes() {
    let mut driven = Driven::that_moves();
    let before = driven.shot();
    driven.swipes(3, Toward::Up, 0.0);
    driven.lifts(0.1, Some(0.0));
    assert_eq!(driven.sent(), [(Key::Spread, Phase::Pressed, 0)]);
    let scene = driven.opens(SceneKind::Spread);
    frames(&mut driven.world);
    assert_eq!(driven.told(&scene), [SceneTold::Closed]);
    assert_eq!(before, driven.shot());
    drop(scene);
    // One that a key asks for is not.
    driven.swipes(3, Toward::Up, 0.0);
    driven.lifts(0.1, Some(0.0));
    press(&mut driven.world, &[KEY_LEFTMETA], KEY_W);
    driven.sent();
    driven.has_open(SceneKind::Spread);
    assert!(driven.shows_at(THERE));
}

#[test]
fn a_swipe_up_that_desktopd_does_not_answer_is_the_list_s_if_the_fingers_finish_it() {
    for on in [true, false] {
        let mut driven = Driven::that_moves();
        driven.swipes(3, Toward::Up, 0.0);
        driven.lifts(if on { 0.8 } else { 0.1 }, Some(0.0));
        assert!(!driven.lists());
        driven.hangs();
        assert_eq!(driven.lists(), on);
    }
}

#[test]
fn a_view_closes_as_far_as_the_fingers_go_the_other_way_and_nothing_else_is_cleared() {
    for (fingers, _, key, kind) in [SPREAD, OVERVIEW] {
        for on in [true, false] {
            let mut driven = Driven::that_moves();
            let before = driven.shot();
            let scene = driven.has_open(kind);
            driven.swipes(fingers, Toward::Down, 0.0);
            assert_eq!(driven.sent(), [(key, Phase::Pressed, 0)]);
            scene.leave(TAKES_MS).unwrap();
            driven.answers();
            driven.swipes(fingers, Toward::Down, 0.5);
            driven.pass(500);
            assert!(driven.shows_at(HALF), "{key:?}");
            driven.lifts(if on { 0.7 } else { 0.3 }, Some(0.0));
            frames(&mut driven.world);
            if on {
                assert_eq!(driven.told(&scene), [SceneTold::Left]);
                assert_eq!(driven.sent(), []);
                assert_eq!(before, driven.shot(), "{key:?}");
            } else {
                // desktopd took it for closed, and is asked for it again.
                assert_eq!(driven.sent(), [(key, Phase::Pressed, 0)]);
                assert!(driven.shows_at(THERE), "{key:?}");
            }
            is_at_rest(&mut driven.world);
        }
    }
}

#[test]
fn three_down_in_the_overview_and_four_down_in_spread_do_nothing() {
    for (fingers, kind) in [(3, SceneKind::Overview), (4, SceneKind::Spread)] {
        let mut driven = Driven::that_moves();
        let _scene = driven.has_open(kind);
        driven.swipes(fingers, Toward::Down, 0.5);
        driven.lifts(0.9, Some(0.0));
        frames(&mut driven.world);
        assert_eq!(driven.sent(), []);
        assert!(driven.shows_at(THERE), "{kind:?}");
    }
}

#[test]
fn a_session_that_locks_under_the_fingers_takes_the_view_back_and_the_rest_of_the_swipe_is_nothing()
{
    let mut driven = Driven::that_moves();
    let before = driven.shot();
    driven.swipes(3, Toward::Up, 0.0);
    let scene = driven.opens(SceneKind::Spread);
    driven.swipes(3, Toward::Up, 0.6);
    let now = driven.world.now();
    driven.world.desktop.lock(true, now);
    driven.world.settle();
    driven.swipes(3, Toward::Up, 0.9);
    driven.world.desktop.lock(false, now);
    driven.swipes(3, Toward::Up, 1.0);
    driven.lifts(1.0, Some(0.0));
    frames(&mut driven.world);
    assert_eq!(driven.told(&scene), [SceneTold::Closed]);
    assert_eq!(before, driven.shot());
    assert_eq!(driven.sent(), [(Key::Spread, Phase::Pressed, 0)]);
    drop(scene);
    // The next swipe is one of its own.
    driven.swipes(3, Toward::Up, 0.5);
    assert_eq!(driven.sent(), [(Key::Spread, Phase::Pressed, 0)]);
    let _scene = driven.opens(SceneKind::Spread);
    assert!(driven.shows_at(HALF));
}

#[test]
fn a_desktopd_that_ends_under_the_fingers_leaves_the_windows_in_their_places() {
    let mut driven = Driven::that_moves();
    let before = driven.shot();
    driven.swipes(3, Toward::Up, 0.0);
    let scene = driven.opens(SceneKind::Spread);
    driven.swipes(3, Toward::Up, 0.5);
    let Driven { mut world, programs: _programs, desk, windows, keys } = driven;
    drop((windows, keys, scene));
    desk.ends(&mut world);
    let now = world.now();
    world.desktop.swipe_moved(now, 3, Toward::Up, share(0.8));
    world.desktop.swipe_ended(now, share(0.8), Some(0.0));
    is_at_rest(&mut world);
    assert_eq!(before, Shot::of(&mut world, 0));
    assert!(!world.desktop.shows_a_panel());
}

#[test]
fn on_a_still_desktop_nothing_follows_and_the_view_is_asked_for_as_the_fingers_lift() {
    for (fingers, toward, key, _) in [SPREAD, OVERVIEW] {
        let mut driven = Driven::with(&["One"]);
        driven.swipes(fingers, toward, 0.0);
        driven.swipes(fingers, toward, 0.9);
        assert_eq!(driven.sent(), []);
        driven.lifts(0.9, Some(-FLICK));
        assert_eq!(driven.sent(), []);
        driven.swipes(fingers, toward, 0.0);
        driven.lifts(0.2, Some(FLICK));
        assert_eq!(driven.pressed().iter().map(|key| key.key).collect::<Vec<_>>(), [key]);
        driven.hangs();
        // windowd has a list for the one, and nothing for the other.
        assert_eq!(driven.lists(), key == Key::Spread);
    }
}

#[test]
fn fingers_sideways_hold_the_switcher_and_each_step_moves_its_choice() {
    let mut driven = Driven::with(&["One", "Two", "Three", "Four"]);
    driven.steps(Toward::Right, Step::Armed);
    let held = driven.pressed();
    let [held] = &held[..] else { panic!("{held:?}") };
    assert_eq!((held.key, held.phase, held.number), (Key::Switch, Phase::Held, 1));
    // desktopd opens a panel for each time it is asked before it has one:
    // what the fingers do meanwhile it hears once the panel is there.
    driven.steps(Toward::Right, Step::Step { back: false });
    driven.steps(Toward::Right, Step::Step { back: false });
    assert_eq!(driven.sent(), []);
    driven.shows_panel(held.serial);
    assert_eq!(driven.sent(), [(Key::Switch, Phase::Held, 3)]);
    driven.steps(Toward::Right, Step::Step { back: true });
    assert_eq!(driven.sent(), [(Key::Switch, Phase::Held, 2)]);
    assert_eq!(driven.works_in(), Some(3));
    driven.steps(Toward::Right, Step::Done);
    driven.lifts(0.5, Some(0.0));
    let let_go = driven.pressed().remove(0);
    assert_eq!((let_go.key, let_go.phase), (Key::Switch, Phase::LetGo));
    let second = driven.number(1);
    driven.windows.activate(second, let_go.serial).unwrap();
    driven.answers();
    assert_eq!(driven.works_in(), Some(1));
    assert_eq!(driven.sent(), []);
}

#[test]
fn fingers_that_lift_before_the_switcher_is_there_go_to_what_they_came_to() {
    let mut driven = Driven::with(&["One", "Two", "Three"]);
    driven.steps(Toward::Left, Step::Armed);
    driven.steps(Toward::Left, Step::Step { back: false });
    driven.steps(Toward::Left, Step::Done);
    driven.lifts(0.5, Some(0.0));
    let sent = [(Key::Switch, Phase::Held, -1), (Key::Switch, Phase::Canceled, 0)];
    assert_eq!(driven.sent(), sent);
    assert_eq!(driven.works_in(), Some(1), "two back of three");
    // Fast enough, they show nothing on the way.
    driven.steps(Toward::Right, Step::Done);
    driven.lifts(0.2, Some(FLICK));
    assert_eq!((driven.works_in(), driven.sent()), (Some(2), Vec::new()));
}

#[test]
fn fingers_that_come_back_or_a_session_that_locks_cancel_the_switcher() {
    for locks in [false, true] {
        let mut driven = Driven::with(&["One", "Two", "Three"]);
        driven.steps(Toward::Right, Step::Armed);
        let serial = driven.pressed()[0].serial;
        driven.shows_panel(serial);
        if locks {
            let now = driven.world.now();
            driven.world.desktop.lock(true, now);
            driven.world.settle();
            driven.world.desktop.lock(false, now);
            driven.steps(Toward::Right, Step::Step { back: false });
            driven.steps(Toward::Right, Step::Done);
            driven.lifts(0.9, Some(0.0));
        } else {
            driven.steps(Toward::Right, Step::Canceled);
            driven.lifts(0.1, Some(0.0));
        }
        assert_eq!(driven.sent(), [(Key::Switch, Phase::Canceled, 0)], "{locks}");
        assert_eq!((driven.works_in(), driven.panel_has_keys()), (Some(2), false), "{locks}");
        driven.steps(Toward::Right, Step::Armed);
        assert_eq!(driven.sent(), [(Key::Switch, Phase::Held, 1)], "{locks}");
    }
}

#[test]
fn a_desktopd_that_hangs_under_fingers_sideways_leaves_them_the_list_at_the_same_choice() {
    let mut driven = Driven::with(&["One", "Two", "Three"]);
    driven.steps(Toward::Right, Step::Armed);
    driven.steps(Toward::Right, Step::Step { back: false });
    driven.hangs();
    assert!(driven.lists());
    driven.steps(Toward::Right, Step::Step { back: true });
    assert!(driven.lists());
    driven.steps(Toward::Right, Step::Done);
    driven.lifts(0.9, Some(0.0));
    assert_eq!((driven.works_in(), driven.lists()), (Some(1), false));
}

#[test]
fn the_views_of_both_screens_follow_the_fingers_each_from_when_it_is_there() {
    let mut world = World::new(&[Some((1024, 768)), Some((1024, 768))], false);
    let one = titled(&mut world, "One");
    to_second(&mut world);
    let programs = [one, titled(&mut world, "Two")];
    world.motion(true);
    let mut driven = Driven::on(world, &[]);
    driven.programs.extend(programs);
    is_at_rest(&mut driven.world);
    let shots = |driven: &mut Driven| [0, 1].map(|screen| Shot::of(&mut driven.world, screen));
    let before = shots(&mut driven);
    driven.swipes(3, Toward::Up, 0.0);
    let first = driven.opens(SceneKind::Spread);
    driven.swipes(3, Toward::Up, 0.3);
    let one = shots(&mut driven);
    assert!(one[0] != before[0] && one[1] == before[1]);
    // The other screen's comes later, and is no less the fingers'.
    let window = driven.number(1);
    let second = driven.desk.does(&mut driven.world, |client| {
        let output = client.outputs()[1].clone();
        Ok(client.desktop()?.scene(&output, SceneKind::Spread)?)
    });
    let target = SceneTarget { window, place: (0, 0, 100, 100), strength: WHOLE };
    second.set_target(target, &driven.windows).unwrap();
    second.commit(TAKES_MS).unwrap();
    driven.answers();
    driven.pass(400);
    let both = shots(&mut driven);
    assert!(both[0] == one[0] && both[1] != one[1]);
    driven.swipes(3, Toward::Up, 0.6);
    let further = shots(&mut driven);
    assert!(further[0] != both[0] && further[1] != both[1]);
    assert_eq!((driven.told(&first), driven.told(&second)), (Vec::new(), Vec::new()));
    driven.lifts(0.2, Some(0.0));
    frames(&mut driven.world);
    let closed = || vec![SceneTold::Closed];
    assert_eq!((driven.told(&first), driven.told(&second)), (closed(), closed()));
    assert_eq!(before, shots(&mut driven));
}
