// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person sees while clients act.

use super::*;
use crate::log::Canceler;

/// What the window server is told of clients.
fn seen(world: &mut World) -> Vec<Does> {
    world.take(|does| {
        let acts = matches!(
            does,
            Does::Client { .. } | Does::ClientGone { .. } | Does::Acts { .. } | Does::Done { .. }
        );
        acts.then(|| does.clone())
    })
}

fn line(client: ClientNumber, doing: &str) -> Does {
    let name = "What you type in Terminal window 1".into();
    Does::Client { client, name, doing: doing.into() }
}

#[test]
fn the_status_area_says_what_a_client_does_and_when_it_does_nothing_more() {
    let mut world = World::new("status");
    let client = world.person_with(5, &[&notes(), &board()]);
    world.call(client, &notes(), "note.list", &json!({}));
    assert_eq!(seen(&mut world), [line(client, "Using Notes")]);
    let link = world.app_runs(&notes());
    let call = world.app_runs_call(link);
    world.call(client, &notes(), "note.show", &note("7"));
    assert_eq!(seen(&mut world), [], "the words are the same");
    let second = world.app_runs_call(link);
    world.call(client, &board(), "note.list", &json!({}));
    assert_eq!(seen(&mut world), [line(client, "Using Board and Notes")]);
    let board_link = world.app_runs(&board());
    let third = world.app_runs_call(board_link);
    world.app_ends(link, call, End::Value { value: json!([]) });
    assert_eq!(seen(&mut world), []);
    world.app_ends(link, second, done());
    assert_eq!(seen(&mut world), [line(client, "Using Board")]);
    world.app_ends(board_link, third, End::Value { value: json!([]) });
    assert_eq!(seen(&mut world), [Does::ClientGone { client }]);
}

#[test]
fn the_key_that_its_changes_are_noted_by_comes_once_with_each_name() {
    let mut world = World::new("client-key");
    let client = world.person_with(5, &[&notes(), &board()]);
    let key = world.state.clients.key(&world.state.clients.get(client).unwrap().named.identity);
    let keys = |world: &mut World| {
        world.take(|does| match does {
            Does::ClientKey { client, key } => Some((*client, key.clone())),
            _ => None,
        })
    };
    world.call(client, &notes(), "note.list", &json!({}));
    assert_eq!(keys(&mut world), [(client, key.clone())]);
    let link = world.app_runs(&notes());
    let call = world.app_runs_call(link);
    world.call(client, &board(), "note.list", &json!({}));
    assert_eq!(keys(&mut world), [], "it is named already");
    let board_link = world.app_runs(&board());
    let other = world.app_runs_call(board_link);
    world.app_ends(link, call, done());
    world.app_ends(board_link, other, done());
    // It was gone, and is named anew.
    world.call(client, &notes(), "note.list", &json!({}));
    assert_eq!(keys(&mut world), [(client, key)]);
}

#[test]
fn a_subscription_and_an_app_kept_for_a_client_are_said_too() {
    let mut world = World::new("follows-line");
    let client = world.person_with(5, &[&notes()]);
    let order = order(&notes(), "note.list", &json!({}));
    let wants = Wants::Watch { order, address: "dukovo://notes/note.list".into() };
    let asker = world.wants(client, wants);
    world.app_is_not_there(&notes());
    let serial = world.starts()[0].0;
    world.calls.started(&mut world.state, serial, Ok(70), world.now);
    world.app_runs(&notes());
    assert_eq!(
        seen(&mut world),
        [line(client, "Using Notes"), line(client, "Following changes in Notes")]
    );
    world.cancel(asker, client);
    assert_eq!(seen(&mut world), [line(client, "Keeping Notes running")]);
    world.wait(MINUTE);
    assert_eq!(seen(&mut world), [Does::ClientGone { client }]);
}

#[test]
fn a_window_is_marked_while_calls_of_the_client_are_for_it() {
    let mut world = World::new("window");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "list.select", &json!({}));
    world.call(client, &board(), "list.select", &json!({}));
    let link = world.app_runs_with(&board(), vec![window(1), window(2)], Vec::new());
    let calls: Vec<CallNumber> = world
        .app_hears(link)
        .into_iter()
        .map(|message| match message {
            ToApp::Call(call) => call.call,
            other => panic!("{other:?}"),
        })
        .collect();
    seen(&mut world);
    let target = |world: &mut World, call, surface| {
        world.app_says(link, FromApp::Target { call, surface });
    };
    let (process, surface) = (1000 + link.0, 11);
    target(&mut world, calls[0], 77);
    assert_eq!(seen(&mut world), [], "the app told of no such window");
    target(&mut world, calls[0], surface);
    assert_eq!(seen(&mut world), [Does::Acts { client, process, surface }]);
    target(&mut world, calls[0], surface);
    target(&mut world, calls[0], 12);
    target(&mut world, calls[1], surface);
    assert_eq!(seen(&mut world), [], "a call is for one window, which has one mark");
    world.app_ends(link, calls[0], done());
    assert_eq!(seen(&mut world), []);
    world.app_ends(link, calls[1], done());
    assert_eq!(
        seen(&mut world),
        [Does::Done { client, process, surface }, Does::ClientGone { client }]
    );
}

#[test]
fn a_call_that_is_asked_about_anew_may_be_for_another_window() {
    for named in [None, Some(1)] {
        let mut world = World::new(&format!("window-anew-{named:?}"));
        let client = world.person_with(5, &[&notes()]);
        let order = Order { window: named, ..order(&notes(), PIN, &note("7")) };
        world.wants(client, Wants::Call(order));
        world.call(client, &notes(), PIN, &note("8"));
        let link = world.app_runs_with(&notes(), vec![window(1), window(2)], Vec::new());
        let call = world.app_words(link, &words("Pin Plans"));
        world.app_says(link, FromApp::Target { call, surface: 11 });
        let (process, surface) = (1000 + link.0, 11);
        world.person(Answer::Allowed);
        let heard = world.app_hears(link);
        let Some(ToApp::Call(next)) = heard.last() else { panic!("{heard:?}") };
        world.app_says(link, FromApp::Ready { call: next.call, shown: words("Pin Bo") });
        let marked = |world: &mut World| {
            let mut seen = seen(world);
            seen.retain(|does| matches!(does, Does::Acts { .. } | Does::Done { .. }));
            seen
        };
        assert_eq!(marked(&mut world), [Does::Acts { client, process, surface }]);
        // The words changed, and another card is out since.
        world.app_says(link, FromApp::Ready { call, shown: words("Pin Groceries") });
        let done = Does::Done { client, process, surface };
        assert_eq!(marked(&mut world), if named.is_none() { vec![done] } else { Vec::new() });
        world.person(Answer::Allowed);
        let heard = world.app_hears(link);
        let Some(ToApp::Call(again)) = heard.last() else { panic!("{heard:?}") };
        world.app_says(link, FromApp::Target { call: again.call, surface: 12 });
        let acts = Does::Acts { client, process, surface: 12 };
        assert_eq!(marked(&mut world), if named.is_none() { vec![acts] } else { Vec::new() });
    }
}

#[test]
fn sixty_four_clients_are_named_and_the_next_when_there_is_room() {
    let mut world = World::new("clients");
    let mut asked = Vec::new();
    for shell in 1..=65 {
        let client = world.person_with(shell, &[&notes()]);
        asked.push((client, world.call(client, &notes(), "note.list", &json!({}))));
    }
    let named =
        |seen: &[Does]| seen.iter().filter(|does| matches!(does, Does::Client { .. })).count();
    // Each client's own were cleared with what the first cards left.
    seen(&mut world);
    assert_eq!(world.calls.acting_named(), 64);
    let (first, asker) = asked[0];
    world.cancel(asker, first);
    let then = seen(&mut world);
    assert_eq!(then[0], Does::ClientGone { client: first });
    assert_eq!(named(&then), 1);
    assert_eq!(world.calls.acting_named(), 64);
}

#[test]
fn a_line_names_three_apps_and_counts_more_and_fits_its_place() {
    let mut world = World::new("line");
    let mut apps: Vec<App> = (0..5)
        .map(|number| {
            let list = [action("note.list", "query", "read", &json!({}))];
            crate::samples::app(&format!("a{number}"), &format!("App {number}"), false, &list)
        })
        .collect();
    apps[4].name = "n".repeat(500);
    for (at, app) in apps.iter_mut().enumerate() {
        app.actions.kinds = kinds(["notes", "mail", "chat", "maps", "music"][at]);
    }
    world.state.catalog = Catalog::of(apps.clone());
    let client = world.client(typing(5));
    for app in &apps {
        let words = app.actions.kinds[0].word().to_owned();
        world.wants(client, Wants::Access { words });
        while let Some(card) = world.card_out() {
            world.answer(card, Answer::Allowed);
        }
    }
    let mut lines = Vec::new();
    for app in &apps {
        world.call(client, app, "note.list", &json!({}));
        lines.extend(seen(&mut world));
    }
    let lines: Vec<String> = lines
        .into_iter()
        .map(|does| match does {
            Does::Client { doing, .. } => doing,
            other => panic!("{other:?}"),
        })
        .collect();
    let said = ["Using App 0", "Using App 0 and App 1", "Using App 0, App 1 and App 2"];
    assert_eq!(lines[..3], said);
    assert_eq!(lines[3], "Using App 0, App 1 and 2 more");
    assert_eq!(lines[4], "Using App 0, App 1 and 3 more");
    world.calls.taken_back(
        &mut world.state,
        client,
        Some(&apps[0].key),
        Canceler::Person,
        world.now,
    );
    world.calls.taken_back(
        &mut world.state,
        client,
        Some(&apps[1].key),
        Canceler::Person,
        world.now,
    );
    world.calls.taken_back(
        &mut world.state,
        client,
        Some(&apps[2].key),
        Canceler::Person,
        world.now,
    );
    let lines = seen(&mut world);
    let Some(Does::Client { doing, .. }) = lines.last() else { panic!("{lines:?}") };
    assert!(doing.len() <= 200 && doing.starts_with("Using App 3 and nnn"), "{doing}");
}
