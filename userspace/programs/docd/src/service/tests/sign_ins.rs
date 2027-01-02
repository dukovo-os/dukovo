// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sign-ins with another party's account, from either side.

use std::time::Duration;

use file_work::apps::{self, Answer as Told, Manage, Refused as Not};
use file_work::sign_in::{SignIn, Signing};

use super::apps::{DESKTOP, DRAW, PLAY, refused, world};
use super::*;
use crate::tasks::{Came, Task};

const BACK: &str = "org.draw:/back?code=7";

fn sign_in() -> SignIn {
    SignIn {
        address: "https://accounts.example/authorize".into(),
        callback: "org.draw:/back".into(),
        private: false,
        window: "w".into(),
    }
}

/// `org.draw` asks by its request `id`, and its scheme was looked up.
fn asks(world: &mut World, id: u32) {
    world.asks_app(DRAW, id, apps::Ask::SignIn(sign_in()));
    let task = Task::SignIn { sign_in: sign_in(), scheme: "org.draw".into() };
    assert_eq!(world.tasks(), [(DRAW, id, task)]);
    world.hears(Heard::Came { conn: DRAW, id, came: Came::SignIn(Ok(sign_in())) });
}

/// The same with the window there, as the request `id` of the first program.
fn begins(world: &mut World, id: u32, number: u64) {
    asks(world, id);
    world.manages(ONE, id, Manage::Signing { sign_in: number });
    world.answers.clear();
}

fn back(world: &mut World, conn: Conn, id: u32, address: &str) {
    world.manages(conn, id, Manage::SignedIn { sign_in: 1, address: address.into() });
}

#[test]
fn an_app_gets_the_address_that_the_person_came_back_at_and_nothing_else() {
    let mut world = world();
    world.has_desktop();
    asks(&mut world, 1);
    assert_eq!(world.told_app(DESKTOP, 1), [Told::SignIn(1)]);
    // One at a time, of each app.
    world.asks_app(DRAW, 2, apps::Ask::SignIn(sign_in()));
    assert_eq!(world.told_app(DRAW, 2), refused(Not::Busy));

    world.manages(ONE, 1, Manage::Signing { sign_in: 1 });
    let signing = Signing { sign_in: sign_in(), app: Some("org.draw".into()) };
    assert_eq!(world.told_app(ONE, 1), [Told::Signing(Box::new(signing))]);
    // Nobody else shows it, or says how it went.
    world.manages(TWO, 1, Manage::Signing { sign_in: 1 });
    assert_eq!(world.told_app(TWO, 1), [Told::Ok]);
    back(&mut world, TWO, 2, BACK);
    assert_eq!(world.told_app(TWO, 2), refused(Not::NotYours));
    // Nor does the window say anything but the callback.
    back(&mut world, ONE, 2, "https://accounts.example/?password=x");
    assert_eq!(world.answers(ONE, 2), [Answer::Refused(Refusal::Words)]);
    assert!(world.told_app(DRAW, 1).is_empty());

    back(&mut world, ONE, 3, BACK);
    assert_eq!(world.told_app(DRAW, 1), [Told::SignedIn(Some(BACK.into()))]);
    assert_eq!(world.told_app(ONE, 3), [Told::Ok]);
    assert_eq!(world.told_app(ONE, 1), [Told::Ok], "the window closes");
    back(&mut world, ONE, 4, BACK);
    assert_eq!(world.told_app(ONE, 4), refused(Not::NotYours), "it is over");
}

#[test]
fn a_sign_in_that_is_not_the_apps_does_not_begin() {
    let mut world = world();
    world.has_desktop();
    let plain = SignIn { address: "http://accounts.example/".into(), ..sign_in() };
    world.asks_app(DRAW, 1, apps::Ask::SignIn(plain));
    assert_eq!(world.answers(DRAW, 1), [Answer::Refused(Refusal::Words)]);
    let long = SignIn { window: "w".repeat(200), ..sign_in() };
    world.asks_app(DRAW, 2, apps::Ask::SignIn(long));
    assert_eq!(world.answers(DRAW, 2), [Answer::Refused(Refusal::Words)]);
    world.asks_app(PLAY, 3, apps::Ask::SignIn(sign_in()));
    assert_eq!(world.tasks().len(), 1);
    world.hears(Heard::Came { conn: PLAY, id: 3, came: Came::SignIn(Err(Not::NotYours)) });
    assert_eq!(world.told_app(PLAY, 3), refused(Not::NotYours));
    assert!(world.told_app(DESKTOP, 1).is_empty());
}

#[test]
fn either_side_ends_a_sign_in() {
    let mut world = world();
    asks(&mut world, 9);
    assert_eq!(world.told_app(DRAW, 9), refused(Not::NoDesktop));
    world.has_desktop();
    begins(&mut world, 1, 1);
    world.hears(Heard::Said { conn: DRAW, asked: Asked { id: 1, ask: Ask::Close } });
    assert_eq!((world.told_app(ONE, 1), world.told_app(DRAW, 1)), (vec![Told::Ok], vec![]));
    begins(&mut world, 2, 2);
    world.hears(Heard::Left { conn: ONE });
    assert_eq!(world.told_app(DRAW, 2), [Told::SignedIn(None)]);
    // The desktop does not start its window.
    asks(&mut world, 3);
    world.pass(Duration::from_secs(9));
    assert!(world.told_app(DRAW, 3).is_empty());
    world.pass(Duration::from_secs(1));
    assert_eq!(world.told_app(DRAW, 3), refused(Not::NoDesktop));
    // An app that left while it was looked up.
    world.asks_app(DRAW, 4, apps::Ask::SignIn(sign_in()));
    world.does.clear();
    world.hears(Heard::Left { conn: DRAW });
    world.hears(Heard::Came { conn: DRAW, id: 4, came: Came::SignIn(Ok(sign_in())) });
    assert!(world.told_app(DESKTOP, 1).iter().all(|told| *told == Told::SignIn(3)));
    assert!(world.service.apps.sign_ins.next_tick().is_none());
}
