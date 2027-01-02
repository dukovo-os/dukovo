// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that was built with the SDK of version 1 of the protocol, whose
//! messages are those that this version's own crate wrote.

use super::*;

/// What such an app says, a message on each line.
const SAYS: &str =
    include_str!("../../../../dukui/dukui-actions-protocol/src/recorded/version-1/from-app.jsonl");

/// The first recorded message that `finds` picks something out of.
fn said<T>(finds: impl Fn(FromApp) -> Option<T>) -> T {
    let read = |line| serde_json::from_str(line).unwrap();
    SAYS.lines().map(read).find_map(finds).unwrap()
}

/// What its card says.
fn shown() -> Shown {
    said(|message| match message {
        FromApp::Ready { shown, .. } => Some(shown),
        _ => None,
    })
}

/// The app says its recorded hello, and hears one in its own version.
#[track_caller]
fn greets(world: &mut World) -> Link {
    let link = world.app_is_reached(&notes());
    world.app_says(link, said(Some));
    let heard = world.app_hears(link);
    assert_eq!(heard[0], ToApp::Hello { version: 1 });
    world.does.extend(heard[1..].iter().cloned().map(|message| Does::Tell { link, message }));
    link
}

#[test]
fn an_older_app_runs_what_the_person_allowed_and_hears_no_word_it_does_not_know() {
    let mut world = World::new("older-runs");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = greets(&mut world);
    let call = world.app_gets(link);
    assert_eq!((call.go, call.client.key.as_str()), (Go::Ask, ""));
    let json = serde_json::to_string(&call).unwrap();
    assert!(!json.contains("\"key\""), "{json}");
    let (call, shown) = (call.call, shown());
    world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
    world.person(Answer::Allowed);
    let run = ToApp::Run { call, said_yes_to: shown.digest(), may_act: None };
    assert_eq!(world.app_hears(link), [run]);
    world.app_ends(link, call, done());
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);
}

#[test]
fn an_older_app_is_asked_about_by_its_manifests_class_and_offers_what_that_does() {
    let mut world = World::new("older-class");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = greets(&mut world);
    let call = world.app_gets(link).call;
    world.app_says(link, FromApp::Ready { call, shown: shown() });
    match world.card() {
        (_, consent::Asks::Change(change)) => assert!(change.relaxes),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_persons_stop_ends_what_an_older_app_does_which_knows_no_hold() {
    let mut world = World::new("older-stop");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = greets(&mut world);
    let call = world.app_gets(link).call;
    world.app_says(link, FromApp::Ready { call, shown: shown() });
    world.person(Answer::Allowed);
    world.app_hears(link);
    world.stops();
    world.told(asker, Told::StoppedByThePerson);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
}

#[test]
fn the_work_an_older_app_holds_for_a_client_has_its_card() {
    let mut world = World::new("older-holds");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = greets(&mut world);
    let call = world.app_gets(link);
    world.app_says(link, FromApp::Ready { call: call.call, shown: shown() });
    world.person(Answer::Allowed);
    world.app_hears(link);
    let mut ask = said(|message| match message {
        FromApp::Ask(ask) if matches!(ask.held, Held::Link { .. }) => Some(ask),
        _ => None,
    });
    ask.follows = None;
    if let Held::Link { client, call: of, .. } = &mut ask.held {
        // It gives back the client that it was told, which has no key there.
        (*client, *of) = (call.client.clone(), call.call);
    }
    world.app_says(link, FromApp::Ask(ask));
    assert!(world.card_out().is_some());
}
