// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picture of the screen that an AI client asks the person for (ADR
//! 1271): what actionsd gets and when, and all that ends it without one.

use std::time::{Duration, Instant};

use ::consent::Act;
use input::abi::{KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_TAB};
use window_frame::consent::Spot;
use window_protocols::client::{ConsentTold, ShellTold as Told};
use window_protocols::shell::Acted;
use window_test::{Client, ContentHint, ContentPurpose};

use super::for_client::{CLIENT, Stage};
use super::screen_pictures::hide;
use super::{PATIENCE, World};
use crate::cards::Part;
use crate::consent::picture::WANTED_MOST;
use crate::screen_picture::marking::Way;

const SEND: Spot = Spot::Button(0);
const AGAIN: Spot = Spot::Button(1);
const DONT_SEND: Spot = Spot::Button(2);

fn asks() -> Vec<Act> {
    vec![Act::ChoosePicture { reason: "To see why it is cut off.".to_owned() }]
}

/// The size of the picture on the card that shows, if it has one.
fn shown(world: &World) -> Option<(u32, u32)> {
    let sheet = world.desktop.cards().sheet()?;
    sheet.parts.iter().find_map(|part| match part {
        Part::Picture { of, .. } => Some(*of),
        _ => None,
    })
}

fn marks(world: &World) -> bool {
    world.desktop.picturing().0.is_some()
}

/// The person goes through the windows by the arrow keys to the one called
/// `title`.
fn lights(world: &mut World, title: &str) {
    let wanted = format!("The window {title}");
    for _ in 0..3 {
        if world.desktop.picturing().0.unwrap().says() == wanted {
            return;
        }
        world.tap(KEY_DOWN);
    }
    panic!("{title} is not lit");
}

impl Stage {
    /// The person said that they choose a picture for a call, and marks it
    /// now: the call's serial.
    fn picks(&mut self) -> u32 {
        let serial = self.allowed(asks());
        assert!(!marks(&self.world), "the call has not come yet");
        self.desktopd.shell.act(serial).unwrap();
        self.desktopd.told(&mut self.world);
        self.world.settle();
        assert!(marks(&self.world));
        serial
    }

    /// The person takes what is lit, and looks at it.
    fn takes(&mut self) -> (u32, u32) {
        self.world.tap(KEY_ENTER);
        self.comes()
    }

    /// The size of the picture on the card that comes once it is made.
    fn comes(&mut self) -> (u32, u32) {
        let until = Instant::now() + PATIENCE;
        loop {
            self.world.settle();
            if let Some(size) = shown(&self.world) {
                // The thread may have been ready at the last turn alone, and a
                // card takes a press only once it was drawn.
                self.world.settle();
                return size;
            }
            assert!(Instant::now() < until, "no card came");
        }
    }

    /// The pictures that actionsd got, by their serials.
    fn got(&mut self) -> Vec<(u32, Vec<u8>)> {
        let told = self.actionsd.told(&mut self.world);
        let pictures = told.into_iter().filter_map(|told| match told {
            ConsentTold::Picture { serial, png } => Some((serial, png.unwrap().to_vec())),
            _ => None,
        });
        pictures.collect()
    }

    /// What desktopd heard of its acts.
    fn outcomes(&mut self) -> Vec<(u32, Acted)> {
        let told = self.desktopd.told(&mut self.world).into_iter();
        let acted = told.filter_map(|told| match told {
            Told::Acted { serial, outcome } => Some((serial, outcome)),
            _ => None,
        });
        acted.collect()
    }

    /// Whether the call `serial` ended as `outcome` and nobody got a picture.
    fn ends_with_none(&mut self, serial: u32, outcome: Acted) -> bool {
        self.world.settle();
        !marks(&self.world)
            && shown(&self.world).is_none()
            && self.got().is_empty()
            && self.outcomes() == [(serial, outcome)]
    }
}

#[test]
fn the_client_gets_what_the_person_marked_and_sent_and_nothing_before() {
    let mut stage = Stage::new();
    let serial = stage.picks();
    assert!(stage.got().is_empty() && stage.outcomes().is_empty(), "the person marks");
    assert_eq!(stage.takes(), (1024, 768));
    assert!(!marks(&stage.world));
    assert!(stage.got().is_empty() && stage.outcomes().is_empty(), "the person looks at it");
    // It is none of the person's own pictures.
    assert!(stage.world.desktop.take_pictures().is_empty());
    stage.world.answers(SEND);
    let got = stage.got();
    let [(of, png)] = &got[..] else { panic!("{} pictures", got.len()) };
    assert_eq!((*of, &png[..8]), (serial, &b"\x89PNG\r\n\x1a\n"[..]));
    assert_eq!(stage.outcomes(), [(serial, Acted::Done)]);
    assert!(stage.world.desktop.take_pictures().is_empty());
    assert_eq!(stage.acted(serial), Acted::Refused, "a yes is good for one picture");
}

#[test]
fn a_person_who_leaves_the_marking_or_does_not_send_the_picture_gives_none() {
    let mut stage = Stage::new();
    let serial = stage.picks();
    stage.world.tap(KEY_ESC);
    assert!(stage.ends_with_none(serial, Acted::Declined));
    let serial = stage.picks();
    stage.takes();
    stage.world.answers(DONT_SEND);
    assert!(stage.ends_with_none(serial, Acted::Declined));
}

#[test]
fn a_person_who_chooses_again_marks_again_and_sends_that_one() {
    let mut stage = Stage::new();
    let serial = stage.picks();
    stage.takes();
    stage.world.answers(AGAIN);
    assert!(marks(&stage.world) && stage.outcomes().is_empty());
    // The first arrow marks a part of half the screen's width and height.
    stage.world.tap(KEY_DOWN);
    assert_eq!(stage.takes(), (512, 384));
    stage.world.answers(SEND);
    assert_eq!((stage.got().len(), stage.outcomes()), (1, vec![(serial, Acted::Done)]));
}

#[test]
fn the_bar_offers_a_part_a_window_and_a_screen_and_no_later_time() {
    let mut stage = Stage::new();
    stage.picks();
    let mut ways = Vec::new();
    for _ in Way::ALL {
        ways.push(stage.world.desktop.picturing().0.unwrap().way());
        stage.world.tap(KEY_TAB);
    }
    assert_eq!(ways, [Way::Part, Way::Window, Way::Screen, Way::Leave, Way::Part]);
}

#[test]
fn a_private_window_is_a_plate_in_it_and_cannot_be_taken_itself() {
    let mut stage = Stage::new();
    hide(&mut stage.world, &stage.numbers);
    let serial = stage.picks();
    stage.world.tap(KEY_TAB);
    lights(&mut stage.world, "Numbers");
    stage.world.tap(KEY_ENTER);
    stage.world.settle();
    assert!(marks(&stage.world), "the marking goes on");
    lights(&mut stage.world, "Letter");
    stage.takes();
    assert!(stage.got().is_empty());
    stage.world.answers(DONT_SEND);
    assert!(stage.ends_with_none(serial, Acted::Declined));
}

#[test]
fn a_lock_a_stop_and_a_client_that_leaves_end_it_at_every_step() {
    let ends: [fn(&mut Stage); 3] = [
        |stage| {
            let now = stage.world.now();
            stage.world.desktop.lock(true, now);
        },
        Stage::stops,
        |stage| {
            stage.actionsd.consent.client_gone(CLIENT).unwrap();
            stage.actionsd.catches_up(&mut stage.world);
        },
    ];
    for (at, end) in ends.into_iter().enumerate() {
        let mut stage = Stage::new();
        let serial = stage.picks();
        end(&mut stage);
        assert!(stage.ends_with_none(serial, Acted::Refused), "{at}, while they mark");
        let mut stage = Stage::new();
        let serial = stage.picks();
        stage.takes();
        end(&mut stage);
        assert!(stage.ends_with_none(serial, Acted::Refused), "{at}, while they look");
    }
}

#[test]
fn a_picture_that_is_made_as_the_person_stops_the_clients_goes_to_nobody() {
    let mut stage = Stage::new();
    let serial = stage.picks();
    stage.world.tap(KEY_ENTER);
    stage.stops();
    std::thread::sleep(Duration::from_millis(200));
    assert!(stage.ends_with_none(serial, Acted::Refused));
}

#[test]
fn the_person_marks_for_one_call_after_the_other_and_no_more_wait_than_may() {
    let mut stage = Stage::new();
    // Each yes is given before the first marking begins, so that a card
    // shows for every one of them.
    let serials: Vec<u32> = (0..=WANTED_MOST).map(|_| stage.allowed(asks())).collect();
    for serial in &serials {
        stage.desktopd.shell.act(*serial).unwrap();
    }
    assert_eq!(stage.outcomes(), [(serials[WANTED_MOST], Acted::Refused)]);
    for serial in &serials[..WANTED_MOST] {
        assert!(marks(&stage.world));
        stage.world.tap(KEY_ESC);
        stage.world.settle();
        assert_eq!(stage.outcomes(), [(*serial, Acted::Declined)]);
    }
    assert!(!marks(&stage.world));
}

#[test]
fn a_window_in_which_the_person_types_a_password_is_in_no_picture() {
    for (purpose, is_taken) in [(ContentPurpose::Normal, true), (ContentPurpose::Password, false)] {
        let mut stage = Stage::new();
        stage.world.ask(&stage.numbers, Client::use_text_input).unwrap();
        stage.world.settle();
        let types =
            move |client: &mut Client| client.enable_text_input(purpose, ContentHint::None, "", 0);
        stage.world.ask(&stage.numbers, types).unwrap();
        stage.world.settle();
        stage.picks();
        stage.world.tap(KEY_TAB);
        lights(&mut stage.world, "Numbers");
        stage.world.tap(KEY_ENTER);
        stage.world.settle();
        assert_eq!(marks(&stage.world), !is_taken, "{purpose:?}");
    }
}

#[cfg(feature = "test-input")]
#[test]
fn no_program_that_drives_the_desktop_marks_or_sends_it() {
    use input::abi::BTN_LEFT;

    use super::screen_pictures::drives_keys;
    use super::test_input::{send, start};

    let mut stage = Stage::new();
    let tester = start(&mut stage.world);
    stage.picks();
    drives_keys(&mut stage.world, &tester, &[KEY_DOWN, KEY_ENTER, KEY_ESC]);
    assert!(marks(&stage.world));
    stage.takes();
    // The card has shown for as long as a press on it needs, and the person has
    // the keyboard there.
    stage.world.super_a();
    stage.world.kernel.borrow_mut().pass(2_000_000_000);
    stage.world.settle();
    for _ in 0..3 {
        drives_keys(&mut stage.world, &tester, &[KEY_TAB, KEY_ENTER]);
    }
    let (x, y) = stage.world.spot(SEND);
    let done = send(&mut stage.world, &tester, move |driver| {
        driver.input().pointer_to(1.0, 1.0).unwrap();
        driver.input().pointer_to(x.into(), y.into()).unwrap();
        for down in [true, false] {
            driver.input().button(BTN_LEFT.into(), down).unwrap();
        }
    });
    done.unwrap();
    assert!(stage.got().is_empty() && stage.outcomes().is_empty());
    assert!(shown(&stage.world).is_some(), "the card waits for the person");
}
