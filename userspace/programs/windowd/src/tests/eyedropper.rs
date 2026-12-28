// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A color that the person points at for a program (`pick_color` of
//! `dukovo_capture_v1`, ADR 1274), on the whole desktop: what gets a program
//! nothing first, then what ends it, and then the color.

use display_pattern::pattern;
use input::abi::{
    BTN_RIGHT, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_LEFTALT, KEY_LEFTSHIFT, KEY_RIGHT,
    KEY_TAB, KEY_UP,
};
use manifest::bundle::permissions::at_use::State;
use window_protocols::capture::Reason;
use window_protocols::client::PickedColor;
use window_test::ObjectId;

use super::capture::{Sharing, any, reason};
use super::laid::settings;
use super::screen_pictures::hide;
use super::who::app;
use super::{World, middle};
use crate::screen_picture::eyedropper::Eyedropper;

const SIZE: (u32, u32) = (320, 200);
/// The pattern of the window of the app that asks ([`Sharing`]).
const SEED: u32 = 7;
const WHY: &str = "The ink of your pen";
/// Longer than a person needs to see the eyedropper.
const SEEN: u64 = 400_000_000;

/// Whether the person has a color to point at.
fn dropper(sharing: &Sharing) -> Option<&Eyedropper> {
    sharing.meeting.world.desktop.eyedropper()
}

impl Sharing {
    fn surface(&mut self) -> ObjectId {
        let meeting = &mut self.meeting;
        meeting.world.ask(&meeting.program, |client| client.window_surface().unwrap())
    }

    /// Asks for a color after the event `serial`.
    fn wants_with(&mut self, serial: u32) -> PickedColor {
        let surface = self.surface();
        let color = self.captures.pick_color(&surface, WHY, serial).unwrap();
        self.settle();
        color
    }

    /// Asks with what the person just did, and lets them look at it.
    fn wants(&mut self) -> PickedColor {
        let serial = self.meeting.press();
        let color = self.wants_with(serial);
        self.seen();
        color
    }

    /// The person has had the time to see it.
    fn seen(&mut self) {
        self.meeting.world.settle();
        self.meeting.world.kernel.borrow_mut().pass(SEEN);
        self.meeting.world.settle();
    }

    /// What the program was told since this was last asked.
    fn hears(&mut self, color: &PickedColor) -> Option<Result<[u8; 3], Reason>> {
        self.settle();
        color.told()
    }

    /// The person clicks at (`x`, `y`) of the screen.
    fn clicks(&mut self, (x, y): (i32, i32)) {
        self.meeting.world.click(x, y);
        self.meeting.world.settle();
    }
}

/// The place on the screen of the pixel (`x`, `y`) of the app's window.
fn on_window(x: i32, y: i32) -> (i32, i32) {
    let (left, top) = middle(SIZE);
    (left as i32 + x, top as i32 + y)
}

#[test]
fn a_program_that_asks_without_the_person_s_press_is_told_none() {
    let mut sharing = Sharing::new();
    let pressed = sharing.meeting.press();
    // None, and one that it makes up.
    for serial in [0, pressed + 1000] {
        let color = sharing.wants_with(serial);
        assert!(dropper(&sharing).is_none());
        assert_eq!(sharing.hears(&color), Some(Err(Reason::NotNow)));
    }
}

#[test]
fn a_press_gives_one_color_and_no_other() {
    let mut sharing = Sharing::new();
    let serial = sharing.meeting.press();
    let first = sharing.wants_with(serial);
    // Not while it is looked for, nor with the same press after it, nor with
    // the press's release.
    let beside = sharing.wants_with(serial);
    assert_eq!(sharing.hears(&beside), Some(Err(Reason::NotNow)));
    sharing.seen();
    sharing.clicks(on_window(10, 10));
    assert!(matches!(sharing.hears(&first), Some(Ok(_))));
    for serial in [serial, serial - 1, 0] {
        let again = sharing.wants_with(serial);
        assert!(dropper(&sharing).is_none());
        assert_eq!(sharing.hears(&again), Some(Err(Reason::NotNow)), "{serial}");
    }
    assert_eq!(sharing.hears(&first), None, "it is told once");
    // Nor does the press have the person pick a picture.
    let picture = sharing.picks_with(&any(), serial);
    assert_eq!(reason(&sharing.told(&picture)), Some(Reason::NotNow));
}

#[test]
fn a_program_that_follows_the_pointer_hears_nothing_until_the_person_gives_a_color() {
    let mut sharing = Sharing::new();
    let color = sharing.wants();
    for step in 0..40 {
        sharing.meeting.world.point(100 + 5 * step, 90 + 3 * step);
        let beside = sharing.wants_with(0);
        assert_eq!(sharing.hears(&beside), Some(Err(Reason::NotNow)));
        beside.stop().unwrap();
        assert_eq!(sharing.hears(&color), None, "{step}");
    }
    // Nor does another press in the eyedropper give it a second.
    sharing.meeting.world.button(BTN_RIGHT, true);
    sharing.meeting.world.button(BTN_RIGHT, false);
    assert_eq!(sharing.hears(&color), None);
    sharing.clicks((300, 300));
    assert!(matches!(sharing.hears(&color), Some(Ok(_))));
    sharing.clicks((301, 300));
    assert_eq!(sharing.hears(&color), None);
}

#[test]
fn a_program_that_asks_a_thousand_times_gets_one_and_is_let_go_if_it_keeps_them() {
    let mut sharing = Sharing::new();
    let serial = sharing.meeting.press();
    let surface = sharing.surface();
    let first = sharing.wants_with(serial);
    for _ in 0..1000 {
        sharing.captures.pick_color(&surface, WHY, serial).unwrap().stop().unwrap();
    }
    sharing.settle();
    assert!(dropper(&sharing).is_some());
    sharing.seen();
    sharing.clicks((200, 200));
    assert!(matches!(sharing.hears(&first), Some(Ok(_))));
    let _kept: Vec<_> =
        (0..80).map(|_| sharing.captures.pick_color(&surface, WHY, serial).unwrap()).collect();
    let meeting = &mut sharing.meeting;
    assert!(meeting.world.ask(&meeting.program, |client| client.caught_up().is_err()));
}

#[test]
fn the_second_press_of_a_double_press_gives_nothing() {
    let mut sharing = Sharing::new();
    let serial = sharing.meeting.press();
    let color = sharing.wants_with(serial);
    sharing.clicks(on_window(50, 50));
    sharing.meeting.world.tap(KEY_ENTER);
    assert_eq!(sharing.hears(&color), None);
    assert!(dropper(&sharing).is_some());
    sharing.seen();
    sharing.clicks(on_window(50, 50));
    assert!(matches!(sharing.hears(&color), Some(Ok(_))));
}

#[test]
fn a_reason_that_is_too_long_ends_the_connection() {
    let mut sharing = Sharing::new();
    let surface = sharing.surface();
    assert!(sharing.captures.pick_color(&surface, &"w".repeat(401), 0).is_err());
    assert!(sharing.captures.pick_color(&surface, &"w".repeat(400), 0).is_ok());
    let meeting = &mut sharing.meeting;
    assert!(meeting.world.ask(&meeting.program, |client| client.caught_up().is_ok()));
}

#[cfg(feature = "test-input")]
#[test]
fn no_program_that_drives_the_desktop_gives_a_color() {
    use input::abi::{BTN_LEFT, KEY_SPACE};

    use super::test_input::{send, start};

    let mut sharing = Sharing::new();
    let tester = start(&mut sharing.meeting.world);
    let color = sharing.wants();
    let before = dropper(&sharing).unwrap().at();
    let done = send(&mut sharing.meeting.world, &tester, |driver| {
        driver.input().pointer_to(300.0, 200.0).unwrap();
        for down in [true, false] {
            driver.input().button(BTN_LEFT.into(), down).unwrap();
        }
        for key in [KEY_RIGHT, KEY_ENTER, KEY_SPACE] {
            driver.input().key(key.into(), true).unwrap();
            driver.input().key(key.into(), false).unwrap();
        }
    });
    done.unwrap();
    assert_eq!(sharing.hears(&color), None);
    assert_eq!(dropper(&sharing).unwrap().at(), before);
}

#[test]
fn a_window_that_hides_its_contents_has_no_color() {
    let mut sharing = Sharing::new();
    let world = &mut sharing.meeting.world;
    let notes = world.program_as(app("org.lantern.notes"));
    world.show(&notes, SIZE, 3);
    world.settle();
    hide(world, &notes);
    // The person goes back to the app, which has the keyboard then.
    let own = sharing.meeting.world.desktop.surfaces();
    assert_eq!(own.len(), 2);
    sharing.meeting.world.chord(KEY_LEFTALT, KEY_TAB);
    let color = sharing.wants();
    let mut hidden = None;
    for (x, y) in (0..64).flat_map(|x| (0..48).map(move |y| (x * 16 + 8, y * 16 + 8))) {
        sharing.meeting.world.point(x, y);
        if dropper(&sharing).unwrap().color().is_none() {
            hidden = Some((x, y));
        }
    }
    let hidden = hidden.expect("the other window shows somewhere");
    sharing.meeting.world.point(hidden.0, hidden.1);
    assert_eq!(dropper(&sharing).unwrap().says(), "Hidden");
    sharing.clicks(hidden);
    sharing.meeting.world.tap(KEY_ENTER);
    assert_eq!(sharing.hears(&color), None);
    assert!(dropper(&sharing).is_some(), "the person can go elsewhere");
    sharing.clicks((4, 4));
    assert!(matches!(sharing.hears(&color), Some(Ok(_))));
}

#[test]
fn it_ends_with_escape_the_lock_the_window_and_the_request() {
    let mut sharing = Sharing::new();
    let color = sharing.wants();
    sharing.meeting.world.tap(KEY_ESC);
    assert_eq!(sharing.hears(&color), Some(Err(Reason::Canceled)));
    assert!(dropper(&sharing).is_none());

    let color = sharing.wants();
    color.stop().unwrap();
    sharing.settle();
    assert!(dropper(&sharing).is_none());

    let color = sharing.wants();
    let now = sharing.meeting.world.now();
    sharing.meeting.world.desktop.lock(true, now);
    assert_eq!(sharing.hears(&color), Some(Err(Reason::Away)));
    assert!(dropper(&sharing).is_none());

    let mut sharing = Sharing::new();
    let color = sharing.wants();
    sharing.meeting.world.kernel.borrow_mut().lend(false);
    sharing.meeting.world.settle();
    assert_eq!(sharing.hears(&color), Some(Err(Reason::Away)));

    let mut sharing = Sharing::new();
    let color = sharing.wants();
    let meeting = &mut sharing.meeting;
    meeting.world.ask(&meeting.program, |client| client.close_window().unwrap());
    meeting.world.settle();
    assert_eq!(sharing.hears(&color), Some(Err(Reason::Gone)));
    assert!(dropper(&sharing).is_none());
}

#[test]
fn a_program_that_ends_has_the_screens_go_on() {
    let mut sharing = Sharing::new();
    let color = sharing.wants();
    let Sharing { meeting, captures, .. } = sharing;
    let super::permissions::Meeting { mut world, program, permissions, .. } = meeting;
    assert!(world.desktop.eyedropper().is_some());
    drop((program, permissions, captures, color));
    world.settle();
    assert!(world.desktop.eyedropper().is_none());
}

#[test]
fn a_press_gives_the_pixel_that_is_there_also_to_an_app_that_may_not_capture() {
    for stands in [State::Granted, State::Denied, State::NotAsked] {
        let mut sharing = Sharing::that(stands);
        let color = sharing.wants();
        sharing.clicks(on_window(31, 17));
        let is = pattern::colour(SEED, 31, 17);
        assert_eq!(sharing.hears(&color), Some(Ok(is)), "{stands:?}");
        assert!(dropper(&sharing).is_none());
    }
}

#[test]
fn a_program_that_is_no_app_has_a_color_too() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, SIZE, SEED);
    world.settle();
    let (captures, surface) = world
        .ask(&program, |client| (client.captures().unwrap(), client.window_surface().unwrap()));
    world.tap(KEY_RIGHT);
    world.settle();
    let serial = world.ask(&program, |client| {
        client.caught_up().unwrap();
        client.input_serial().unwrap()
    });
    let color = captures.pick_color(&surface, "", serial).unwrap();
    world.ask(&program, |client| client.caught_up().unwrap());
    world.settle();
    world.kernel.borrow_mut().pass(SEEN);
    world.settle();
    let (x, y) = on_window(200, 100);
    world.click(x, y);
    world.settle();
    world.ask(&program, |client| client.caught_up().unwrap());
    assert_eq!(color.told(), Some(Ok(pattern::colour(SEED, 200, 100))));
}

#[test]
fn an_arrow_goes_one_pixel_and_with_shift_ten_and_enter_gives_the_color() {
    let mut sharing = Sharing::new();
    let color = sharing.wants();
    let (x, y) = on_window(100, 100);
    let world = &mut sharing.meeting.world;
    world.point(x, y);
    for key in [KEY_RIGHT, KEY_RIGHT, KEY_DOWN, KEY_LEFT] {
        world.tap(key);
    }
    assert_eq!(world.desktop.eyedropper().unwrap().at(), (0, (x + 1, y + 1)));
    world.chord(KEY_LEFTSHIFT, KEY_RIGHT);
    world.chord(KEY_LEFTSHIFT, KEY_UP);
    assert_eq!(world.desktop.eyedropper().unwrap().at(), (0, (x + 11, y - 9)));
    // The pointer is there too, and a mouse goes on from it.
    let (left, top) = world.desktop.pointer_at();
    assert_eq!((left.floor() as i32, top.floor() as i32), (x + 11, y - 9));
    world.tap(KEY_ENTER);
    assert_eq!(sharing.hears(&color), Some(Ok(pattern::colour(SEED, 111, 91))));
}

#[test]
fn an_arrow_that_is_held_goes_on_until_it_comes_up() {
    const MS: u64 = 1_000_000;
    let mut sharing = Sharing::new();
    let _color = sharing.wants();
    let (x, y) = on_window(100, 100);
    let world = &mut sharing.meeting.world;
    let text = r#"{"keyboard": {"repeat_delay_ms": 400, "repeat_rate": 10}}"#;
    world.desktop.set(&settings(text)).unwrap();
    world.point(x, y);
    let at = |world: &World| world.desktop.eyedropper().unwrap().at().1.0 - x;
    let passes = |world: &mut World, ms: u64| {
        world.kernel.borrow_mut().pass(ms * MS);
        world.settle();
    };
    world.key(KEY_RIGHT, true);
    // Frames take some of the time too.
    passes(world, 300);
    assert_eq!(at(world), 1, "it waits as long as the person set");
    passes(world, 100);
    assert_eq!(at(world), 2);
    for step in 3..6 {
        passes(world, 101);
        assert_eq!(at(world), step);
    }
    // A desktop that was busy goes one step, and not all it missed.
    passes(world, 5000);
    assert_eq!(at(world), 6);
    // Shift counts from when it is held.
    world.key(KEY_LEFTSHIFT, true);
    passes(world, 101);
    assert_eq!(at(world), 16);
    world.key(KEY_LEFTSHIFT, false);
    // Another arrow goes on in its place, and its release alone ends it.
    world.key(KEY_LEFT, true);
    world.key(KEY_RIGHT, false);
    passes(world, 401);
    assert_eq!(at(world), 14);
    world.key(KEY_LEFT, false);
    passes(world, 1000);
    assert_eq!(at(world), 14);
    // One that is held as the session locks does not go on in the next.
    world.key(KEY_LEFT, true);
    let now = world.now();
    world.desktop.lock(true, now);
    world.desktop.lock(false, now);
    let _next = sharing.wants();
    let world = &mut sharing.meeting.world;
    world.point(x, y);
    passes(world, 1000);
    assert_eq!(at(world), 0);
}

#[test]
fn the_screens_stand_still_and_the_app_hears_no_key_or_press_of_it() {
    let mut sharing = Sharing::new();
    let color = sharing.wants();
    let (x, y) = on_window(60, 60);
    // What the app draws meanwhile is no color of the still screens.
    sharing.meeting.world.point(x, y);
    let was = dropper(&sharing).unwrap().color();
    sharing.paints(200);
    sharing.clicks((x, y));
    assert_eq!(sharing.hears(&color).map(Result::ok), Some(was));
    assert!(was.is_some());
    assert!(sharing.waits().is_none());
}
