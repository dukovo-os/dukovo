// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A private window while the desktop has a view of its screen: from the
//! first frame of the view to the last of the way back a plain plate lies
//! where the window is, and nothing that its program draws shows, in the view
//! itself or in the pictures of desktops beside it.
//!
//! The windows here are of a color that the desktop has nowhere else, so that
//! a frame that shows any of it is found, however faint that is.

use input::abi::{KEY_D, KEY_LEFTMETA};
use window_frame::{Rect, Theme};
use window_protocols::client::ShellScene;
use window_protocols::shell::{SceneKind, WHOLE};
use window_test::Client;
use window_test::panels::{Ink, Layer, PictureOf, Pictured};

use super::scenes::{AT, THERE, Viewed, as_large, is_heard, number};
use super::thumbnails::keeps_to_itself;
use super::{Desk, corner};
use crate::plates;
use crate::scenes::Asked;
use crate::settings::{Looks, Settings};
use crate::tests::moving::{SIZE, Shot, frames, is_at_rest, pass, press};
use crate::tests::{Program, World};
use crate::windows::desks::Desk as Change;
use crate::windows::views::Views;

/// The color of the windows, and one that a program paints over it.
const OWN: [u8; 3] = [230, 0, 230];
const OTHER: [u8; 3] = [190, 0, 250];

/// The whole of the first screen.
const ALL: Rect = Rect { x: 0, y: 0, w: 1024, h: 768 };

/// A place that is much smaller than a window, whose picture at rest is a
/// copy.
const SMALL: (i32, i32, u32, u32) = (600, 400, 160, 110);

/// Has `program` paint the whole of its window in `color`.
fn paints(world: &mut World, program: &Program, color: [u8; 3]) {
    let [red, green, blue] = color;
    let pixels = [blue, green, red, 0].repeat((SIZE.0 * SIZE.1) as usize);
    world.ask(program, move |client| client.show_pixels(SIZE, &pixels)).unwrap();
}

/// Whether anything of the windows' color is in `there`.
fn tells(shot: &Shot, there: Rect) -> bool {
    let is_told = |x: i32, y: i32| {
        let [red, green, blue] = shot.at(x, y);
        red.min(blue) > green.saturating_add(3)
    };
    let mut rows = there.y..there.bottom();
    rows.any(|y| (there.x..there.right()).any(|x| is_told(x, y)))
}

/// How many pixels have the color of a plate.
fn plated(shot: &Shot) -> usize {
    let (color, _) = plates::hidden(&Theme::basic(), false);
    shot.count([color.red, color.green, color.blue])
}

/// How many pixels the frame of a window as large as its own has.
fn whole() -> usize {
    let (_, _, wide, high) = as_large(AT);
    (wide * high) as usize
}

/// Turns until a frame has shown, so that none waits that was drawn before
/// what comes next.
fn shows_one(world: &mut World) {
    let before = world.showed();
    while world.showed() == before {
        world.turn();
    }
}

/// Has the settings hide the contents of the windows of the tests' programs,
/// or not, on a desktop with `motion` or without.
fn hides(world: &mut World, hidden: bool, motion: bool) {
    let look = Looks { still: !motion, ..Looks::default() };
    let mut settings = Settings { look, ..Settings::default() };
    if hidden {
        settings.hidden_previews.insert("org.dukovo.window-test".to_owned());
    }
    world.desktop.set(&settings).unwrap();
}

impl Viewed {
    /// A window in [`OWN`], and a view of `kind` that has it at `place` with
    /// the next commit, on a desktop with `motion` or without.
    fn painted(kind: SceneKind, place: (i32, i32, u32, u32), motion: bool) -> Viewed {
        let mut viewed = Viewed::of(kind);
        viewed.world.motion(motion);
        paints(&mut viewed.world, &viewed.program, OWN);
        viewed.goes("One", place, WHOLE);
        is_at_rest(&mut viewed.world);
        viewed
    }

    fn turns_private(&mut self) {
        keeps_to_itself(&mut self.world, &self.program, true);
    }

    /// Each frame of the first screen that a view has, until the views are as
    /// `done` says for the screen's name.
    fn frames_until(&mut self, done: impl Fn(&Views, &str) -> bool) -> Vec<Shot> {
        let (screen, until) = (self.screen(), self.world.now() + 10_000_000_000);
        let mut shots = Vec::new();
        while !done(&self.world.desktop.shell().windows.views, &screen) {
            assert!(self.world.now() < until, "the view goes nowhere");
            let before = self.world.showed();
            self.world.turn();
            let viewed = self.world.desktop.shell().windows.views.scenes.lives(&screen);
            if viewed && self.world.showed() > before {
                shots.push(self.shot());
            }
        }
        shots
    }

    /// Has the view do as `asked`, and returns each of its frames until it
    /// has its windows where they go or is over.
    fn does(&mut self, asked: impl FnOnce(&ShellScene)) -> Vec<Shot> {
        asked(&self.scene);
        // What was asked for is sent, and nobody waits until it is heard.
        let sends = |client: &mut Client| client.caught_up().unwrap();
        self.desktopd.program.jobs.send(Box::new(sends)).unwrap();
        let mut shots = self.frames_until(Views::moves_on);
        shots.extend(self.frames_until(|views, screen| !views.moves_on(screen)));
        self.desktopd.catches_up(&mut self.world);
        shots
    }

    fn arrives(&mut self) -> Vec<Shot> {
        self.does(|scene| scene.commit(200).unwrap())
    }

    fn goes_home(&mut self) -> Vec<Shot> {
        self.does(|scene| scene.leave(200).unwrap())
    }
}

#[test]
fn nothing_of_a_private_window_shows_from_the_first_frame_of_a_view_to_its_last() {
    let (large, small) = (as_large(THERE), SMALL);
    for kind in [SceneKind::Spread, SceneKind::Overview] {
        for (motion, place) in [(true, large), (true, small), (false, large), (false, small)] {
            let of = format!("{kind:?}, motion {motion}, {place:?}");
            let mut viewed = Viewed::painted(kind, place, motion);
            let before = viewed.shot();
            // One that is not private shows all the while.
            assert!(viewed.arrives().iter().all(|shot| tells(shot, ALL)), "{of}");
            assert!(viewed.goes_home().iter().all(|shot| tells(shot, ALL)), "{of}");
            viewed.turns_private();
            assert_eq!(before, viewed.shot(), "{of}: it is not itself in its own place");
            for there in [true, false] {
                let shots = if there { viewed.arrives() } else { viewed.goes_home() };
                assert!(shots.len() > 3, "{of}: {} frames", shots.len());
                let told = shots.iter().position(|shot| tells(shot, ALL));
                assert_eq!(told, None, "{of}, there {there}: of {} frames", shots.len());
                is_at_rest(&mut viewed.world);
                let shot = viewed.shot();
                if there {
                    assert!(!tells(&shot, ALL) && plated(&shot) > 10_000, "{of} at rest");
                } else {
                    assert_eq!(before, shot, "{of}: it is not itself again");
                }
            }
        }
    }
}

#[test]
fn a_private_window_that_is_minimized_is_a_plate_in_a_view_too() {
    for motion in [true, false] {
        let mut viewed = Viewed::painted(SceneKind::Spread, as_large(THERE), motion);
        viewed.turns_private();
        viewed.world.ask(&viewed.program, |client| client.minimize().unwrap());
        is_at_rest(&mut viewed.world);
        let before = viewed.shot();
        assert!(!viewed.arrives().iter().any(|shot| tells(shot, ALL)), "{motion}");
        // What its program draws meanwhile changes nothing.
        paints(&mut viewed.world, &viewed.program, OTHER);
        is_at_rest(&mut viewed.world);
        let shot = viewed.shot();
        assert_eq!((tells(&shot, ALL), plated(&shot)), (false, whole()), "{motion}");
        assert!(!viewed.goes_home().iter().any(|shot| tells(shot, ALL)), "{motion}");
        is_at_rest(&mut viewed.world);
        assert_eq!(before, viewed.shot(), "{motion}");
    }
}

#[test]
fn the_dialogs_and_menus_of_a_private_window_show_no_more_than_it_does() {
    // A dialog fades out where it is as a view begins, and is there again as
    // that is left.
    for private in [false, true] {
        let mut viewed = Viewed::painted(SceneKind::Overview, as_large(AT), true);
        let shows = |client: &mut Client| {
            client.dialog((200, 400), 8, None, false).unwrap();
            client.popup((100, 80), (20, 20), 9, false).unwrap();
        };
        viewed.world.ask(&viewed.program, shows);
        if private {
            viewed.turns_private();
        }
        is_at_rest(&mut viewed.world);
        // What of the dialog lies under its window.
        let beside = Rect::new(180, 320, 100, 40);
        assert!(tells(&viewed.shot(), beside));
        for there in [true, false] {
            let shots = if there { viewed.arrives() } else { viewed.goes_home() };
            let within = if private { ALL } else { beside };
            let told = shots.iter().any(|shot| tells(shot, within));
            assert_eq!(told, !private, "there {there}");
        }
    }
}

/// Where a view is when its window turns private.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turns {
    /// The windows are where it has them.
    AtRest,
    /// They are on their way there.
    There,
    /// They are on their way back.
    Back,
}

#[test]
fn a_window_that_turns_private_in_a_view_shows_nothing_from_the_next_frame_on() {
    let places = [as_large(THERE), SMALL];
    let turns = [Turns::AtRest, Turns::There, Turns::Back];
    let all = turns.map(|turns| places.map(|place| [true, false].map(|on| (turns, place, on))));
    for (turns, place, motion) in all.into_iter().flatten().flatten() {
        let of = format!("{turns:?}, motion {motion}, {place:?}");
        let mut viewed = Viewed::painted(SceneKind::Spread, place, motion);
        if turns != Turns::There {
            viewed.arrives();
            is_at_rest(&mut viewed.world);
        }
        if turns != Turns::AtRest {
            let scene = &viewed.scene;
            let there = turns == Turns::There;
            if there { scene.commit(1000) } else { scene.leave(1000) }.unwrap();
            is_heard(&mut viewed.world, &viewed.desktopd);
            pass(&mut viewed.world, 30);
            shows_one(&mut viewed.world);
        }
        assert!(tells(&viewed.shot(), ALL), "{of}: it does not show before");
        hides(&mut viewed.world, true, motion);
        let shots = if turns == Turns::Back {
            viewed.frames_until(|views, screen| !views.moves_on(screen))
        } else {
            frames(&mut viewed.world).0
        };
        assert!(!shots.is_empty(), "{of}: nothing is drawn again");
        for shot in &shots {
            assert!(!tells(shot, ALL) && plated(shot) > 10_000, "{of}");
        }
        is_at_rest(&mut viewed.world);
        assert_eq!(tells(&viewed.shot(), ALL), turns == Turns::Back, "{of} at rest");
    }
}

#[test]
fn a_view_at_rest_follows_a_program_that_turns_its_window_private_and_back() {
    let mut viewed = Viewed::painted(SceneKind::Spread, SMALL, true);
    viewed.arrives();
    is_at_rest(&mut viewed.world);
    let before = viewed.shot();
    viewed.turns_private();
    assert!(!tells(&viewed.shot(), ALL));
    keeps_to_itself(&mut viewed.world, &viewed.program, false);
    is_at_rest(&mut viewed.world);
    assert_eq!(before, viewed.shot());
}

#[test]
fn a_picture_that_fades_as_a_view_begins_is_gone_if_it_shows_a_private_window() {
    let mut viewed = Viewed::painted(SceneKind::Spread, as_large(THERE), false);
    viewed.turns_private();
    // The desk is cleared, and how it was fades out.
    press(&mut viewed.world, &[KEY_LEFTMETA], KEY_D);
    pass(&mut viewed.world, 30);
    shows_one(&mut viewed.world);
    let shot = viewed.shot();
    assert!(tells(&shot, ALL) && shot.at(200, 200) != OWN, "{:?}", shot.at(200, 200));
    let screen = viewed.screen();
    let shell = viewed.world.desktop.shell();
    shell.windows.commit_scene(&screen, &Asked::default(), 200_000_000);
    shell.changed.windows = true;
    let shots = viewed.frames_until(|views, screen| !views.moves_on(screen));
    assert!(!shots.is_empty() && !shots.iter().any(|shot| tells(shot, ALL)));
}

#[test]
fn a_peek_at_a_private_window_shows_it() {
    for minimized in [false, true] {
        let mut viewed = Viewed::painted(SceneKind::Spread, SMALL, true);
        viewed.turns_private();
        if minimized {
            viewed.world.ask(&viewed.program, |client| client.minimize().unwrap());
        }
        let window = number(&mut viewed.world, &viewed.desktopd, "One");
        viewed.desktopd.windows.peek(window, true).unwrap();
        viewed.desktopd.catches_up(&mut viewed.world);
        is_at_rest(&mut viewed.world);
        assert!(viewed.shot().count(OWN) > (SIZE.0 * (SIZE.1 - 20)) as usize, "{minimized}");
    }
}

/// Where the panel here has the picture of the desktop at place `at`.
fn pictured(at: usize) -> Rect {
    Rect::new(20 + 240 * at as i32, 10, 200, 150)
}

/// A desktop with `count` desktops, of which the first has a window in
/// [`OWN`], and a panel with the pictures of all.
fn with_desktops(count: usize) -> (World, Program, Desk) {
    let mut world = World::one_screen();
    let program = world.program();
    paints(&mut world, &program, OWN);
    for _ in 1..count {
        changes(&mut world, Change::Append);
    }
    let desk = Desk::on(&mut world);
    let lies = corner((240 * count as u32, 170));
    let panel = desk.shows(&mut world, Layer::Panel, lies, Ink::Shade(200, 255));
    let picture = |at: usize| {
        let Rect { x, y, w, h } = pictured(at);
        let of = PictureOf::Desktop(at as u32);
        Pictured { of, place: (x, y, w as u32, h as u32), strength: WHOLE }
    };
    let pictures: Vec<Pictured> = (0..count).map(picture).collect();
    desk.does(&mut world, move |client| {
        client.picture_panel(panel, &pictures)?;
        client.commit_panel(panel)
    });
    is_at_rest(&mut world);
    (world, program, desk)
}

/// Has the first screen's desktops change as `change` says.
fn changes(world: &mut World, change: Change) {
    let screen = world.desktop.shell().windows.screens()[0].0.clone();
    world.desktop.shell().change_desks(&screen, change, None);
}

#[test]
fn the_picture_of_a_desktop_has_a_plate_at_once_for_a_window_that_turns_private() {
    let (mut world, program, _desk) = with_desktops(1);
    // The picture was drawn a moment ago, and what changes waits its time.
    for color in [OTHER, OWN] {
        paints(&mut world, &program, color);
        shows_one(&mut world);
    }
    assert!(tells(&Shot::of(&mut world, 0), pictured(0)));
    hides(&mut world, true, false);
    let (shots, _) = frames(&mut world);
    assert!(!shots.is_empty());
    for shot in &shots {
        assert!(!tells(shot, pictured(0)));
        // The window itself is in its own place.
        assert!(tells(shot, Rect::new(400, 300, 200, 100)));
    }
}

#[test]
fn a_desktop_that_is_moved_or_closed_leaves_its_picture_to_no_other() {
    let (mut world, _program, _desk) = with_desktops(3);
    // The desktop with the window goes about, and then the one before it
    // closes, each a few frames after the last.
    let carries = [(0, 1), (1, 2), (2, 0), (0, 1)].map(|(from, to)| Change::Carry(from, to));
    for change in carries.into_iter().chain([Change::CloseAt(0)]) {
        changes(&mut world, change);
        let its = world.desktop.shell().windows.opened()[0].desk();
        let (mut quiet, mut seen) = (0, 0);
        // After so many turns no frame that was drawn waits to be shown.
        while quiet < 10 || seen == 0 {
            let before = world.showed();
            world.turn();
            quiet += 1;
            if world.showed() > before {
                let shot = Shot::of(&mut world, 0);
                let told: Vec<usize> = (0..3).filter(|at| tells(&shot, pictured(*at))).collect();
                assert_eq!(told, [its], "{change:?}");
                (quiet, seen) = (0, seen + 1);
            }
        }
    }
}
