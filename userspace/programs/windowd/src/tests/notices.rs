// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications as banners over the windows (ADR 0845), and the
//! notice that a password is asked for (ADR 0846).

use display::loan::Asked;
use display::screen_link::Rest;
use display_pattern::pattern;
use input::abi::{BTN_LEFT, BTN_RIGHT, KEY_A, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_N};
use window_frame::banner::{self, Banner, Kind, Run};
use window_frame::letters::Fixed;
use window_frame::{Canvas, Theme};
use window_protocols::power::State;
use window_test::Heard;

use super::World;
use super::direct::fills;
use super::screens::{pixel, point_in, set, to_second};
use crate::notices::Notice;
use crate::screens::BACKGROUND;

const SECOND: u64 = 1_000_000_000;

/// What the notifications of these tests say under their titles.
const BODY: &str = "214 files copied to /shared/backups in 3 minutes.";

/// Where the corner of the banner nearest the top right corner of a
/// screen 1024 wide is: 14 from the top and from the right, 372 wide.
const TOP_RIGHT: (i32, i32) = (1024 - 14 - 372, 14);

/// The room between two banners.
const GAP: i32 = 10;

/// A notification of the person's `backup`, titled `title`.
pub(super) fn notice(title: &str) -> Notice {
    Notice {
        from: "backup".into(),
        title: title.into(),
        body: BODY.into(),
        critical: false,
        seconds: None,
    }
}

/// Tells the desktop that `notice` came, and waits for what it shows.
pub(super) fn notify(world: &mut World, notice: Notice) {
    let now = world.now();
    world.desktop.notified(now, notice);
    world.settle();
}

/// Lets `ns` pass, and waits for what the desktop shows then.
fn pass(world: &mut World, ns: u64) {
    world.kernel.borrow_mut().pass(ns);
    world.settle();
}

/// The banner of the notification `notice`.
pub(super) fn banner_of<'a>(notice: &'a Notice, body: &'a [Run<'a>; 1]) -> Banner<'a> {
    let kind = if notice.critical { Kind::Critical } else { Kind::Notification };
    Banner { kind, from: &notice.from, title: &notice.title, body }
}

/// The notice that a password is asked for, as it was approved.
const ASK: Banner<'static> = Banner {
    kind: Kind::Ask,
    from: "Dukovo",
    title: "A password is asked for",
    body: &[
        Run::Words("Press"),
        Run::Key("Ctrl"),
        Run::Key("Alt"),
        Run::Key("Delete"),
        Run::Words("to type it at the system's own prompt."),
    ],
};

/// The notice that an answer is asked for: the same notice in the
/// words for a question.
const ASK_ANSWER: Banner<'static> = Banner {
    kind: Kind::Ask,
    from: "Dukovo",
    title: "An answer is asked for",
    body: &[
        Run::Words("Press"),
        Run::Key("Ctrl"),
        Run::Key("Alt"),
        Run::Key("Delete"),
        Run::Words("to give it at the system's own prompt."),
    ],
};

/// How high the box of `banner` is.
fn rows(banner: &Banner<'_>) -> i32 {
    banner::place(&Theme::basic(), &Fixed::new(), banner).size.1
}

/// Fails unless the first screen shows `banner` over the bare desktop,
/// pixel for pixel as the frame library draws it, the corner of its box
/// at `corner`.
fn shows_banner(world: &mut World, banner: &Banner<'_>, corner: (i32, i32)) {
    let theme = Theme::basic();
    let letters = Fixed::new();
    let bounds = banner::place(&theme, &letters, banner).bounds;
    let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
    banner::draw(&theme, &letters, banner, &mut Canvas::over(bounds, &mut drawn));
    world.shows_drawn((bounds, &drawn), corner, &[], true);
}

/// Fails unless the first screen shows the notification `notice` with
/// the corner of its box at `corner`.
fn shows_notice(world: &mut World, notice: &Notice, corner: (i32, i32)) {
    let body = [Run::Words(notice.body.as_str())];
    shows_banner(world, &banner_of(notice, &body), corner);
}

/// Whether the first screen shows the bare desktop where a banner
/// whose box has its corner at `corner` would have its middle.
fn bare(world: &mut World, corner: (i32, i32)) -> bool {
    world.colour((corner.0 + 186) as u32, (corner.1 + 20) as u32) == BACKGROUND
}

#[test]
fn a_notification_shows_at_the_top_right_pixel_for_pixel_and_goes_after_five_seconds() {
    let mut world = World::one_screen();
    let came = world.now();
    notify(&mut world, notice("Backup finished"));
    shows_notice(&mut world, &notice("Backup finished"), TOP_RIGHT);
    // Nothing is due but its end, so a desktop that shows it is still.
    assert_eq!(world.desktop.due(world.now()), Some(came + 5 * SECOND));
    pass(&mut world, 4 * SECOND);
    assert!(!bare(&mut world, TOP_RIGHT));
    pass(&mut world, SECOND);
    assert!(bare(&mut world, TOP_RIGHT));
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn a_low_battery_is_warned_of_and_a_very_low_one_stays() {
    let mut world = World::one_screen();
    let now = world.now();
    world.desktop.battery_low(now, 10, Some(25 * 60));
    world.settle();
    let low = Notice {
        from: "System".into(),
        title: "Battery low: 10%".into(),
        body: "About 25 minutes left. Plug in soon.".into(),
        critical: false,
        seconds: None,
    };
    shows_notice(&mut world, &low, TOP_RIGHT);
    pass(&mut world, 5 * SECOND);
    assert!(bare(&mut world, TOP_RIGHT));
    let now = world.now();
    world.desktop.battery_low(now, 5, None);
    world.settle();
    let very_low = Notice {
        title: "Battery very low: 5%".into(),
        body: "Plug in now and save your work.".into(),
        critical: true,
        ..low
    };
    shows_notice(&mut world, &very_low, TOP_RIGHT);
    assert_eq!(world.desktop.due(world.now()), None);
}

#[test]
fn an_almost_empty_battery_is_told_of_until_the_charger_is_plugged_in() {
    let mut world = World::one_screen();
    let now = world.now();
    world.desktop.battery_critical(now, 3, Rest::ShutDown, 60);
    world.settle();
    let notice = Notice {
        from: "System".into(),
        title: "Battery almost empty: 3%".into(),
        body: "This computer shuts down in 60 seconds. Plug it in to go on working.".into(),
        critical: true,
        seconds: None,
    };
    shows_notice(&mut world, &notice, TOP_RIGHT);
    // Counted again, as after a sleep: one notice shows, not two.
    let now = world.now();
    world.desktop.battery_critical(now, 2, Rest::Sleep, 60);
    world.settle();
    let title = "Battery almost empty: 2%".into();
    let body = "This computer sleeps in 60 seconds. Plug it in to go on working.".into();
    shows_notice(&mut world, &Notice { title, body, ..notice }, TOP_RIGHT);
    world.desktop.power(State { on_battery: true, saving: false });
    world.settle();
    assert!(!bare(&mut world, TOP_RIGHT));
    world.desktop.power(State::default());
    world.settle();
    assert!(bare(&mut world, TOP_RIGHT));
}

#[test]
fn a_sender_s_own_time_is_kept_and_a_critical_one_stays_until_it_is_pressed_on() {
    let mut world = World::one_screen();
    notify(&mut world, Notice { seconds: Some(20), ..notice("Twenty seconds") });
    pass(&mut world, 19 * SECOND);
    assert!(!bare(&mut world, TOP_RIGHT));
    pass(&mut world, SECOND);
    assert!(bare(&mut world, TOP_RIGHT));
    // A sender that says 0 asks for it to stay, and a critical one
    // stays whatever its sender said.
    let stays = Notice { seconds: Some(0), ..notice("Until pressed") };
    let critical = Notice { critical: true, seconds: Some(3), ..notice("The drive is full") };
    notify(&mut world, stays.clone());
    notify(&mut world, critical.clone());
    assert_eq!(world.desktop.due(world.now()), None);
    pass(&mut world, 3600 * SECOND);
    let under = (TOP_RIGHT.0, TOP_RIGHT.1 + rows(&banner_of(&critical, &[Run::Words(BODY)])) + GAP);
    shows_notice(&mut world, &critical, TOP_RIGHT);
    shows_notice(&mut world, &stays, under);
    // A press on one dismisses it, and the other takes its place.
    world.click(TOP_RIGHT.0 + 100, TOP_RIGHT.1 + 30);
    world.settle();
    shows_notice(&mut world, &stays, TOP_RIGHT);
    assert!(bare(&mut world, under));
    world.click(TOP_RIGHT.0 + 100, TOP_RIGHT.1 + 30);
    world.settle();
    assert!(bare(&mut world, TOP_RIGHT));
}

#[test]
fn the_newest_is_nearest_the_corner_and_no_more_than_four_show() {
    let mut world = World::one_screen();
    let titles = ["One", "Two", "Three", "Four", "Five", "Six"];
    for title in titles {
        let now = world.now();
        world.desktop.notified(now, notice(title));
    }
    world.settle();
    let step = rows(&banner_of(&notice("One"), &[Run::Words(BODY)])) + GAP;
    let place = |at: i32| (TOP_RIGHT.0, TOP_RIGHT.1 + at * step);
    for (at, title) in ["Four", "Three", "Two", "One"].into_iter().enumerate() {
        shows_notice(&mut world, &notice(title), place(at as i32));
    }
    assert!(bare(&mut world, place(4)));
    // One is dismissed: the next that waited shows, nearest the
    // corner, and those under it stay.
    world.click(place(1).0 + 100, place(1).1 + 30);
    world.settle();
    for (at, title) in ["Five", "Four", "Two", "One"].into_iter().enumerate() {
        shows_notice(&mut world, &notice(title), place(at as i32));
    }
    // The time of one that waited starts when it shows.
    pass(&mut world, 5 * SECOND);
    shows_notice(&mut world, &notice("Six"), place(0));
    assert!(bare(&mut world, place(1)));
    pass(&mut world, 5 * SECOND);
    assert!(bare(&mut world, place(0)));
}

#[test]
fn super_shift_and_n_closes_the_notifications_that_show() {
    let mut world = World::one_screen();
    let critical = Notice { critical: true, ..notice("The drive is full") };
    for notice in [notice("One"), critical.clone(), notice("Three"), notice("Four"), notice("Five")]
    {
        let now = world.now();
        world.desktop.notified(now, notice);
    }
    world.settle();
    let step = rows(&banner_of(&notice("One"), &[Run::Words(BODY)])) + GAP;
    let place = |at: i32| (TOP_RIGHT.0, TOP_RIGHT.1 + at * step);
    shows_notice(&mut world, &notice("Four"), place(0));
    shows_notice(&mut world, &critical, place(2));
    // The four that show go, the critical one too, which no time
    // takes away, and the one that waited shows.
    let close = |world: &mut World| {
        world.key(KEY_LEFTMETA, true);
        world.chord(KEY_LEFTSHIFT, KEY_N);
        world.key(KEY_LEFTMETA, false);
        world.settle();
    };
    close(&mut world);
    shows_notice(&mut world, &notice("Five"), place(0));
    assert!(bare(&mut world, place(1)));
    close(&mut world);
    assert!(bare(&mut world, place(0)));
    // With none it does nothing.
    close(&mut world);
    assert!(bare(&mut world, place(0)));
}

#[test]
fn a_critical_one_that_waits_is_the_first_to_show() {
    let mut world = World::one_screen();
    let critical = Notice { critical: true, ..notice("The drive is full") };
    for title in ["One", "Two", "Three", "Four", "Five"] {
        let now = world.now();
        world.desktop.notified(now, notice(title));
    }
    notify(&mut world, critical.clone());
    shows_notice(&mut world, &notice("Four"), TOP_RIGHT);
    world.click(TOP_RIGHT.0 + 100, TOP_RIGHT.1 + 30);
    world.settle();
    shows_notice(&mut world, &critical, TOP_RIGHT);
    // The plain one that came before it shows once the others' time is
    // over, and the critical one is still there under it.
    pass(&mut world, 5 * SECOND);
    let under =
        (TOP_RIGHT.0, TOP_RIGHT.1 + rows(&banner_of(&notice("Five"), &[Run::Words(BODY)])) + GAP);
    shows_notice(&mut world, &notice("Five"), TOP_RIGHT);
    shows_notice(&mut world, &critical, under);
}

#[test]
fn the_person_says_the_corner_and_the_time_and_do_not_disturb_shows_critical_ones_alone() {
    let mut world = World::one_screen();
    set(&mut world, r#"{"notifications": {"position": "bottom-left", "timeout_seconds": 10}}"#);
    let plain = notice("Backup finished");
    let high = rows(&banner_of(&plain, &[Run::Words(BODY)]));
    let bottom_left = (14, 768 - 14 - high);
    notify(&mut world, plain.clone());
    shows_notice(&mut world, &plain, bottom_left);
    // A second is nearer the corner, and the first above it.
    notify(&mut world, notice("Second"));
    shows_notice(&mut world, &notice("Second"), bottom_left);
    shows_notice(&mut world, &plain, (14, bottom_left.1 - GAP - high));
    pass(&mut world, 9 * SECOND);
    assert!(!bare(&mut world, bottom_left));
    pass(&mut world, SECOND);
    assert!(bare(&mut world, bottom_left));
    // The other corners.
    for (corner, at) in [
        ("top-left", (14, 14)),
        ("bottom-right", (1024 - 14 - 372, 768 - 14 - high)),
        ("top-right", TOP_RIGHT),
    ] {
        set(&mut world, &format!(r#"{{"notifications": {{"position": "{corner}"}}}}"#));
        notify(&mut world, plain.clone());
        shows_notice(&mut world, &plain, at);
        world.click(at.0 + 100, at.1 + 30);
        world.settle();
        assert!(bare(&mut world, at), "{corner}");
    }
    // One that shows goes when the person asks not to be disturbed, a
    // critical one stays, and of those that come only critical ones
    // show.
    let critical = Notice { critical: true, ..notice("The drive is full") };
    notify(&mut world, critical.clone());
    notify(&mut world, plain.clone());
    shows_notice(&mut world, &plain, TOP_RIGHT);
    set(&mut world, r#"{"notifications": {"do_not_disturb": true}}"#);
    shows_notice(&mut world, &critical, TOP_RIGHT);
    notify(&mut world, plain.clone());
    let under = (TOP_RIGHT.0, TOP_RIGHT.1 + high + GAP);
    assert!(bare(&mut world, under));
    notify(&mut world, Notice { title: "Second".into(), ..critical.clone() });
    shows_notice(&mut world, &critical, under);
    // Asked to be disturbed again, plain ones show again.
    set(&mut world, "{}");
    notify(&mut world, plain.clone());
    shows_notice(&mut world, &plain, TOP_RIGHT);
}

#[test]
fn a_banner_is_over_a_window_and_takes_the_press_on_it_and_nothing_else() {
    let mut world = World::one_screen();
    let program = world.program();
    fills(&mut world, &program, 6);
    // All the screen shows is the window's own picture until a banner
    // comes, which windowd draws over it.
    assert!(world.desktop.straight(0).0.is_some());
    world.point(TOP_RIGHT.0 + 100, TOP_RIGHT.1 + 30);
    world.settle();
    world.told(&program);
    notify(&mut world, notice("Backup finished"));
    assert!(world.desktop.straight(0).0.is_none());
    assert_ne!(world.colour(700, 34), pattern::colour(6, 700, 34));
    // Left of the banner the window shows, as before.
    assert_eq!(world.colour(500, 34), pattern::colour(6, 500, 34));
    // The pointer, which is where the banner came to be, is over
    // nothing: the window's program is told it left. The window has
    // the keyboard still.
    world.tap(KEY_A);
    let told = world.told(&program);
    assert!(told.contains(&Heard::Leave), "{told:?}");
    assert!(told.contains(&Heard::Key { code: u32::from(KEY_A), pressed: true }), "{told:?}");
    // The press dismisses the banner. Neither it nor the release that
    // follows reaches the program, which has the pointer again when the
    // banner is gone.
    world.button(BTN_LEFT, true);
    world.settle();
    world.button(BTN_LEFT, false);
    world.settle();
    let told = world.told(&program);
    assert!(!told.iter().any(|heard| matches!(heard, Heard::Button { .. })), "{told:?}");
    assert!(told.iter().any(|heard| matches!(heard, Heard::Enter(..))), "{told:?}");
    assert_eq!(world.colour(700, 34), pattern::colour(6, 700, 34));
    assert!(world.desktop.straight(0).0.is_some());
    // And the next press there is the program's.
    world.button(BTN_LEFT, true);
    world.button(BTN_LEFT, false);
    let told = world.told(&program);
    assert!(told.contains(&Heard::Button { code: u32::from(BTN_LEFT), pressed: true }), "{told:?}");
}

#[test]
fn a_press_that_began_elsewhere_is_not_a_banner_s() {
    let mut world = World::one_screen();
    let program = world.program();
    fills(&mut world, &program, 6);
    notify(&mut world, Notice { critical: true, ..notice("The drive is full") });
    // A button held from the window on: a second button over the
    // banner belongs with it, and dismisses nothing.
    world.point(300, 300);
    world.button(BTN_LEFT, true);
    world.point(TOP_RIGHT.0 + 100, TOP_RIGHT.1 + 30);
    world.button(BTN_RIGHT, true);
    world.button(BTN_RIGHT, false);
    world.button(BTN_LEFT, false);
    world.settle();
    assert_ne!(world.colour(700, 34), pattern::colour(6, 700, 34));
    let told = world.told(&program);
    let buttons = told.iter().filter(|heard| matches!(heard, Heard::Button { .. })).count();
    assert_eq!(buttons, 4, "{told:?}");
}

#[test]
fn banners_stack_on_the_screen_the_pointer_was_on_when_the_first_came() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    to_second(&mut world);
    notify(&mut world, notice("One"));
    let on_second = (800 - 14 - 372 + 186, 14 + 20);
    let on_first = (TOP_RIGHT.0 + 186, TOP_RIGHT.1 + 20);
    assert_ne!(pixel(&mut world, 1, on_second), BACKGROUND);
    assert_eq!(pixel(&mut world, 0, on_first), BACKGROUND);
    // The pointer goes to the first screen: the next one stacks with
    // the one that shows, where the person looked when it came.
    world.point(500, 400);
    world.settle();
    notify(&mut world, notice("Two"));
    assert_eq!(pixel(&mut world, 0, on_first), BACKGROUND);
    let high = rows(&banner_of(&notice("One"), &[Run::Words(BODY)]));
    assert_ne!(pixel(&mut world, 1, (on_second.0, on_second.1 + high + GAP)), BACKGROUND);
    // Both gone, the next shows on the screen the pointer is on.
    pass(&mut world, 6 * SECOND);
    assert_eq!(pixel(&mut world, 1, on_second), BACKGROUND);
    notify(&mut world, notice("Three"));
    assert_ne!(pixel(&mut world, 0, on_first), BACKGROUND);
    assert_eq!(pixel(&mut world, 1, on_second), BACKGROUND);
}

#[test]
fn on_a_screen_too_low_for_four_the_others_wait_for_room() {
    let mut world = World::new(&[Some((800, 300))], false);
    for title in ["One", "Two", "Three"] {
        let now = world.now();
        world.desktop.notified(now, Notice { critical: true, ..notice(title) });
    }
    world.settle();
    // Each is 94 high: two and the room around them are 226 of the
    // 300, and a third would reach past the screen's bottom.
    let high = rows(&banner_of(&notice("One"), &[Run::Words(BODY)]));
    assert_eq!(high, 94);
    let middle_of = |at: i32| (800 - 14 - 186, 14 + at * (high + GAP) + 20);
    let press_on = |world: &mut World, at: i32| {
        point_in(world, (800, 300), middle_of(at));
        world.button(BTN_LEFT, true);
        world.button(BTN_LEFT, false);
        world.settle();
    };
    assert_ne!(pixel(&mut world, 0, middle_of(0)), BACKGROUND);
    assert_ne!(pixel(&mut world, 0, middle_of(1)), BACKGROUND);
    assert_eq!(pixel(&mut world, 0, middle_of(2)), BACKGROUND);
    // One is dismissed, and the third has room: two show again.
    press_on(&mut world, 1);
    assert_ne!(pixel(&mut world, 0, middle_of(0)), BACKGROUND);
    assert_ne!(pixel(&mut world, 0, middle_of(1)), BACKGROUND);
    // Another, and none waits: one is left.
    press_on(&mut world, 1);
    assert_ne!(pixel(&mut world, 0, middle_of(0)), BACKGROUND);
    assert_eq!(pixel(&mut world, 0, middle_of(1)), BACKGROUND);
    press_on(&mut world, 0);
    assert_eq!(pixel(&mut world, 0, middle_of(0)), BACKGROUND);
}

#[test]
fn the_notice_of_what_is_asked_for_is_nearest_the_corner_and_stays_while_it_is() {
    let mut world = World::one_screen();
    let plain = notice("Backup finished");
    notify(&mut world, plain.clone());
    let now = world.now();
    world.desktop.asks(now, Some(Asked::Password));
    world.settle();
    shows_banner(&mut world, &ASK, TOP_RIGHT);
    let under = (TOP_RIGHT.0, TOP_RIGHT.1 + rows(&ASK) + GAP);
    shows_notice(&mut world, &plain, under);
    // Told again, nothing changes.
    let before = world.showed();
    let now = world.now();
    world.desktop.asks(now, Some(Asked::Password));
    world.settle();
    assert_eq!(world.showed(), before);
    // It has no time of its own, and a press on it neither dismisses it
    // nor reaches anything.
    pass(&mut world, 3600 * SECOND);
    assert!(bare(&mut world, under));
    world.click(TOP_RIGHT.0 + 100, TOP_RIGHT.1 + 30);
    world.settle();
    shows_banner(&mut world, &ASK, TOP_RIGHT);
    assert_eq!(world.desktop.due(world.now()), None);
    // A notification that comes meanwhile shows under it.
    notify(&mut world, plain.clone());
    shows_notice(&mut world, &plain, under);
    // The password is typed and a question is next at the prompt: the
    // notice says so, in the same place.
    let now = world.now();
    world.desktop.asks(now, Some(Asked::Question));
    world.settle();
    shows_banner(&mut world, &ASK_ANSWER, TOP_RIGHT);
    assert_eq!(rows(&ASK_ANSWER), rows(&ASK));
    shows_notice(&mut world, &plain, under);
    // That is answered too: the notice goes, and the notification is
    // nearest the corner.
    let now = world.now();
    world.desktop.asks(now, None);
    world.settle();
    shows_notice(&mut world, &plain, TOP_RIGHT);
    assert!(bare(&mut world, under));
}

#[test]
fn no_banner_shows_while_the_screen_is_locked_and_those_that_came_show_once_it_is_not() {
    let mut world = World::one_screen();
    let shown = notice("Backup finished");
    notify(&mut world, shown.clone());
    shows_notice(&mut world, &shown, TOP_RIGHT);
    // The one that shows goes, and one that comes meanwhile waits.
    let now = world.now();
    world.desktop.lock(true, now);
    world.settle();
    assert!(bare(&mut world, TOP_RIGHT));
    let came = notice("Backup started");
    notify(&mut world, came.clone());
    assert!(bare(&mut world, TOP_RIGHT));
    // Both show, the first to come nearest the corner's far end.
    let now = world.now();
    world.desktop.lock(false, now);
    world.settle();
    shows_notice(&mut world, &came, TOP_RIGHT);
    let under = (TOP_RIGHT.0, TOP_RIGHT.1 + rows(&banner_of(&shown, &[Run::Words(BODY)])) + GAP);
    shows_notice(&mut world, &shown, under);
}
