// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card that the person picks with what an app captures (ADR 1274), on
//! the whole desktop: what does not answer it first, then what is on it, and
//! then what the app gets.

use input::abi::{BTN_LEFT, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_SPACE, KEY_TAB};
use smithay::reexports::wayland_server::Resource;
use window_frame::consent::Spot;
use window_protocols::capture::{How, Kind, Reason};
use window_protocols::client::CaptureTold as Told;

use super::capture::{Sharing, any, asks, frames, reason};
use super::permissions::MEETING;
use super::who::app;
use super::{Program, World};
use crate::capture::Source;
use crate::cards::{Told as Became, What};

const SECOND: u64 = 1_000_000_000;
const SHARE: Spot = Spot::Button(0);
const CANCEL: Spot = Spot::Button(1);

/// The names on the card that shows, with whether each is off.
fn offered(world: &World) -> Vec<(String, bool)> {
    let reads = world.desktop.cards().reads();
    let pieces = reads.map_or_default(|reads| reads.pieces).into_iter();
    let picks = pieces.filter(|piece| matches!(piece.what, What::Choice(_)));
    picks.map(|piece| (piece.words, piece.off.is_some())).collect()
}

pub(super) fn names(world: &World) -> Vec<String> {
    offered(world).into_iter().map(|(name, _)| name).collect()
}

/// Another app `id` with a window called `title`, of one `shade`.
fn shows(sharing: &mut Sharing, id: &str, title: &'static str, shade: u8) -> Program {
    let world = &mut sharing.meeting.world;
    let program = world.program_as(app(id));
    world.show(&program, (240, 150), 3);
    world.ask(&program, move |client| {
        client.title(title).unwrap();
        client.repaint(shade).unwrap();
        client.caught_up().unwrap();
    });
    world.settle();
    program
}

/// What the app was told that it captures, if anything.
fn chosen(told: &[Told]) -> Option<Kind> {
    told.iter().find_map(|told| match told {
        Told::Chosen { source, .. } => Some(*source),
        _ => None,
    })
}

#[test]
fn nothing_is_picked_for_the_person_and_there_is_no_yes_until_something_is() {
    let mut sharing = Sharing::new();
    let capture = sharing.picks(&any());
    assert!(sharing.meeting.card());
    let pieces = sharing.meeting.world.desktop.cards().reads().unwrap().pieces;
    assert!(pieces.iter().all(|piece| piece.what != What::Choice(true)));
    sharing.meeting.world.answers(SHARE);
    assert!(sharing.meeting.card(), "the button is off");
    assert!(sharing.told(&capture).is_empty());
    // Every other press on the card does nothing either.
    sharing.meeting.world.answers(Spot::Row(0));
    assert!(sharing.told(&capture).is_empty(), "a pick alone gives nothing");
    sharing.meeting.world.answers(SHARE);
    assert!(!sharing.meeting.card());
    let told = sharing.told(&capture);
    assert_eq!((chosen(&told), frames(&told).len()), (Some(Kind::Screen), 1));
}

#[test]
fn the_person_who_cancels_or_does_nothing_gives_nothing() {
    let mut sharing = Sharing::new();
    let capture = sharing.picks(&any());
    sharing.meeting.world.answers(Spot::Row(0));
    sharing.meeting.world.answers(CANCEL);
    let told = sharing.told(&capture);
    assert_eq!((reason(&told), told.len()), (Some(Reason::Canceled), 1));
    // As long as a card shows, and as it waits for the cards before it.
    for told in [Became::Unanswered, Became::Waited, Became::Away] {
        let mut sharing = Sharing::new();
        let capture = sharing.picks(&any());
        sharing.meeting.world.answers(Spot::Row(0));
        sharing.meeting.world.desktop.becomes_of_picker(told);
        assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Canceled), "{told:?}");
    }
}

#[test]
fn no_key_for_a_window_answers() {
    let mut sharing = Sharing::new();
    let capture = sharing.picks(&any());
    for key in [KEY_ENTER, KEY_SPACE, KEY_TAB, KEY_ENTER] {
        sharing.meeting.world.tap(key);
    }
    assert!(sharing.meeting.card());
    assert!(sharing.told(&capture).is_empty());
}

#[cfg(feature = "test-input")]
#[test]
fn no_program_that_drives_the_desktop_picks() {
    use super::test_input::{send, start};

    let mut sharing = Sharing::new();
    let tester = start(&mut sharing.meeting.world);
    let capture = sharing.picks(&any());
    for spot in [Spot::Row(0), SHARE] {
        let (x, y) = sharing.meeting.world.spot(spot);
        let done = send(&mut sharing.meeting.world, &tester, move |driver| {
            driver.input().pointer_to(x.into(), y.into()).unwrap();
            for down in [true, false] {
                driver.input().button(BTN_LEFT.into(), down).unwrap();
            }
        });
        done.unwrap();
        sharing.settle();
    }
    assert!(sharing.meeting.card());
    let pieces = sharing.meeting.world.desktop.cards().reads().unwrap().pieces;
    assert!(pieces.iter().all(|piece| piece.what != What::Choice(true)));
    assert!(sharing.told(&capture).is_empty());
    // Nor does it mark the part of the screen that an app gets.
    let mut sharing = Sharing::new();
    let tester = start(&mut sharing.meeting.world);
    let capture = sharing.picks(&asks(&[Kind::Area], How::Picture));
    sharing.meeting.world.answers(Spot::Row(0));
    sharing.meeting.world.answers(SHARE);
    let done = send(&mut sharing.meeting.world, &tester, |driver| {
        driver.input().pointer_to(300.0, 200.0).unwrap();
        driver.input().button(BTN_LEFT.into(), true).unwrap();
        driver.input().pointer_to(400.0, 300.0).unwrap();
        driver.input().button(BTN_LEFT.into(), false).unwrap();
        for down in [true, false] {
            driver.input().key(KEY_ENTER.into(), down).unwrap();
        }
    });
    done.unwrap();
    assert!(sharing.told(&capture).is_empty());
    assert!(sharing.meeting.world.desktop.picturing().0.is_some());
}

#[test]
fn the_card_goes_with_what_let_it_be_and_the_next_app_can_ask() {
    let mut sharing = Sharing::new();
    let capture = sharing.picks(&any());
    assert!(sharing.meeting.card());
    capture.stop().unwrap();
    sharing.settle();
    let reads = sharing.meeting.world.desktop.cards().reads();
    assert!(reads.is_none_or(|reads| reads.pieces.is_empty()), "it was withdrawn");
    let mut sharing = Sharing::new();
    let first = sharing.picks(&any());
    let now = sharing.meeting.world.now();
    sharing.meeting.world.desktop.lock(true, now);
    sharing.settle();
    assert!(!sharing.meeting.card());
    assert_eq!(reason(&sharing.told(&first)), Some(Reason::Away));
    let now = sharing.meeting.world.now();
    sharing.meeting.world.desktop.lock(false, now);
    sharing.settle();
    assert!(!sharing.meeting.card(), "it does not come back");
    let second = sharing.picks(&any());
    assert!(sharing.meeting.card());
    assert_eq!(reason(&sharing.told(&second)), None);
}

#[test]
fn a_window_that_no_picture_for_others_has_is_not_there_and_one_that_hides_is_off() {
    let mut sharing = Sharing::new();
    shows(&mut sharing, "org.lantern.notes", "Notes", 40);
    let closes = shows(&mut sharing, "org.lantern.writer", "Letter", 90);
    let elevated = sharing.meeting.world.program_as(crate::clients::Kind::Elevated);
    sharing.meeting.world.show(&elevated, (200, 100), 5);
    sharing.meeting.world.ask(&elevated, |client| client.title("Admin").unwrap());
    let shell = sharing.meeting.world.desktop.shell_mut();
    shell.windows.kept_out.insert("org.lantern.notes".to_owned());
    sharing.settle();
    let own = sharing.window();
    let Source::Window(own) = own else { panic!() };
    // The app's window has the keyboard, for its press to count.
    let window = sharing.meeting.world.desktop.shell().windows.by_use();
    let window = window.iter().find(|framed| {
        framed.window.toplevel().is_some_and(|toplevel| toplevel.wl_surface().id() == own)
    });
    let title = window.unwrap().title().to_owned();
    // The others are smaller, and in the middle of it.
    let frame = window.unwrap().frame();
    sharing.meeting.world.click(frame.loc.x + 8, frame.loc.y + frame.size.h - 8);
    let capture = sharing.picks(&asks(&[Kind::Window], How::Stream));
    let world = &sharing.meeting.world;
    assert_eq!(names(world), [title.clone(), "Letter".to_owned()]);
    let said = world.desktop.cards().reads().unwrap().pieces;
    assert!(
        said.iter().any(|piece| piece.words == "Windows that hide their contents are not here.")
    );
    // The app hears nothing of the others, nor that there are any.
    assert!(sharing.told(&capture).is_empty());
    sharing.meeting.world.answers(Spot::Row(1));
    closes.ends(&mut sharing.meeting.world);
    sharing.settle();
    assert_eq!(offered(&sharing.meeting.world), [(title.clone(), false), ("Letter".into(), true)]);
    sharing.meeting.world.answers(SHARE);
    assert!(sharing.meeting.card(), "what was picked is gone");
    sharing.meeting.world.desktop.shell_mut().windows.kept_out.insert(MEETING.to_owned());
    sharing.meeting.world.settle();
    assert_eq!(offered(&sharing.meeting.world), [(title, true), ("Letter".into(), true)]);
    sharing.meeting.world.answers(CANCEL);
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Canceled));
}

#[test]
fn a_card_with_nothing_to_pick_has_no_yes() {
    let mut sharing = Sharing::new();
    let serial = sharing.meeting.press();
    sharing.meeting.world.desktop.shell_mut().windows.kept_out.insert(MEETING.to_owned());
    let capture = sharing.captures.pick(&asks(&[Kind::Window], How::Stream), serial).unwrap();
    sharing.settle();
    let pieces = sharing.meeting.world.desktop.cards().reads().unwrap().pieces;
    let buttons = pieces.iter().filter(|piece| piece.what == What::Button);
    assert_eq!(buttons.map(|piece| &*piece.words).collect::<Vec<_>>(), ["Do not share"]);
    assert!(sharing.told(&capture).is_empty(), "the app does not hear that there is nothing");
    sharing.meeting.world.answers(Spot::Button(0));
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Canceled));
}

#[test]
fn the_card_shows_each_window_as_it_is_and_no_picture_for_others_has_the_card() {
    let mut sharing = Sharing::new();
    let screen = asks(&[Kind::Screen], How::Stream);
    let of_screen = sharing.screen();
    let (watching, _) = sharing.streams_of(&screen, of_screen);
    sharing.paints(200);
    let capture = sharing.picks(&any());
    let place = |world: &World, tile: usize| {
        let cards = world.desktop.cards();
        let (card, _) = cards.on_screen().unwrap();
        let on = cards.pictures(card).unwrap();
        let (place, _) = on.places[tile];
        (on.at.x + place.x + place.w / 2, on.at.y + place.y + place.h * 2 / 3)
    };
    let at = place(&sharing.meeting.world, 1);
    let color = |sharing: &mut Sharing| {
        sharing.meeting.world.settle();
        sharing.meeting.world.colour(at.0 as u32, at.1 as u32)
    };
    assert_eq!(color(&mut sharing), [200; 3]);
    // It is live.
    for shade in [90, 30] {
        sharing.paints(shade);
        for _ in 0..20 {
            sharing.meeting.world.settle();
        }
        assert_eq!(color(&mut sharing), [shade; 3]);
    }
    // The app that watches the screen meanwhile has a plate for the card.
    let shown = sharing.takes(&watching);
    let row = shown.frame.size.0 as usize;
    let pixel = (at.1 as usize * row + at.0 as usize) * 4;
    let ground = (place(&sharing.meeting.world, 1).1 as usize * row + at.0 as usize + 3) * 4;
    assert_ne!(shown.bytes[pixel..pixel + 3], [30; 3]);
    assert_eq!(shown.bytes[pixel..pixel + 4], shown.bytes[ground..ground + 4]);
    sharing.meeting.world.answers(Spot::Row(1));
    sharing.meeting.world.answers(SHARE);
    assert_eq!(chosen(&sharing.told(&capture)), Some(Kind::Window));
}

#[test]
fn the_keyboard_that_the_person_sends_to_the_card_picks_and_answers() {
    let mut sharing = Sharing::new();
    let capture = sharing.picks(&any());
    let world = &mut sharing.meeting.world;
    world.kernel.borrow_mut().pass(2 * SECOND);
    world.settle();
    world.super_a();
    assert_eq!(world.keyed().as_deref(), Some("Do not share"), "it begins on the no");
    world.tap(KEY_TAB);
    assert_eq!(world.keyed().as_deref(), Some("The whole screen"));
    world.tap(KEY_TAB);
    world.tap(KEY_SPACE);
    world.tap(KEY_TAB);
    assert_eq!(world.keyed().as_deref(), Some("Share it"));
    world.tap(KEY_ENTER);
    assert_eq!(chosen(&sharing.told(&capture)), Some(Kind::Window));
}

#[test]
fn from_the_first_tile_the_yes_is_two_steps_back_however_many_windows_there_are() {
    let mut sharing = Sharing::new();
    let capture = sharing.picks(&any());
    let world = &mut sharing.meeting.world;
    world.kernel.borrow_mut().pass(2 * SECOND);
    world.settle();
    world.super_a();
    for key in [KEY_TAB, KEY_SPACE, KEY_LEFT] {
        world.tap(key);
    }
    assert_eq!(world.keyed().as_deref(), Some("Do not share"));
    world.tap(KEY_LEFT);
    assert_eq!(world.keyed().as_deref(), Some("Share it"));
    world.tap(KEY_ENTER);
    assert_eq!(chosen(&sharing.told(&capture)), Some(Kind::Screen));
}

#[test]
fn a_part_of_the_screen_is_marked_after_the_card_and_given_as_others_may_see_it() {
    let area = asks(&[Kind::Area], How::Picture);
    let begins = |sharing: &mut Sharing| {
        let capture = sharing.picks(&area);
        sharing.meeting.world.answers(Spot::Row(0));
        sharing.meeting.world.answers(SHARE);
        assert!(!sharing.meeting.card());
        assert!(sharing.meeting.world.desktop.picturing().0.is_some());
        assert!(sharing.told(&capture).is_empty(), "nothing is marked yet");
        capture
    };
    let mut sharing = Sharing::new();
    let capture = begins(&mut sharing);
    // Enter with nothing marked takes nothing: the whole screen was not
    // what the card said.
    sharing.meeting.world.tap(KEY_ENTER);
    assert!(sharing.meeting.world.desktop.picturing().0.is_some());
    sharing.meeting.world.tap(KEY_ESC);
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Canceled));
    let capture = begins(&mut sharing);
    let world = &mut sharing.meeting.world;
    world.point(300, 200);
    world.button(BTN_LEFT, true);
    world.point(420, 260);
    world.button(BTN_LEFT, false);
    let told = sharing.told(&capture);
    assert_eq!((chosen(&told), reason(&told)), (Some(Kind::Area), Some(Reason::Done)));
    assert_eq!(frames(&told)[0].size, (120, 60));
    assert!(
        sharing.meeting.world.desktop.take_pictures().is_empty(),
        "none is kept for the person"
    );
    // An app that gives up has the marking go.
    let capture = begins(&mut sharing);
    capture.stop().unwrap();
    sharing.settle();
    assert!(sharing.meeting.world.desktop.picturing().0.is_none());
    // So has the lock.
    let capture = begins(&mut sharing);
    let now = sharing.meeting.world.now();
    sharing.meeting.world.desktop.lock(true, now);
    sharing.settle();
    assert_eq!(reason(&sharing.told(&capture)), Some(Reason::Away));
}
