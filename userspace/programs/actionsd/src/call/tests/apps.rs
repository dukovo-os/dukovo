// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How an app is started, reached and left.

use super::*;
use crate::state::Happened;

#[test]
fn an_app_that_does_not_run_is_started_quietly_for_a_model_and_shown_for_a_component() {
    for (action, how) in [("note.list", How::Quiet), ("list.select", How::Shown)] {
        let mut world = World::new(&format!("start-{action}"));
        let client = world.person_with(5, &[&board()]);
        world.call(client, &board(), action, &json!({}));
        world.app_is_not_there(&board());
        let starts = world.starts();
        let [(serial, asked)] = starts[..] else { panic!("{starts:?}") };
        assert_eq!(asked, how);
        world.calls.started(&mut world.state, serial, Ok(70), world.now);
        // It takes a moment to listen.
        world.app_is_not_there(&board());
        assert_eq!(world.reaches(), []);
        world.wait(SECOND / 10);
        let link = world.app_runs(&board());
        assert_eq!(world.app_gets(link).action, action);
        assert_eq!(world.starts(), []);
    }
}

#[test]
fn an_app_is_started_once_for_all_that_wait_for_it() {
    let mut world = World::new("start-once");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.list", &json!({}));
    world.call(client, &board(), "list.select", &json!({}));
    world.app_is_not_there(&board());
    let starts = world.starts();
    assert!(matches!(starts[..], [(_, How::Shown)]), "{starts:?}");
}

#[test]
fn an_app_that_runs_not_has_no_document_open_and_is_not_started_for_one() {
    let mut world = World::new("start-document");
    let client = world.person_with(5, &[&board()]);
    let asker = world.call(client, &board(), "page.text", &json!({"document": "d1"}));
    world.app_is_not_there(&board());
    assert_eq!(world.starts(), []);
    world.told(asker, Told::NoWindow);
    world.is_at_rest();
}

#[test]
fn an_app_that_does_not_come_in_ten_seconds_is_not_available_and_left_alone_a_while() {
    let mut world = World::new("slow");
    let client = world.person_with(5, &[&board()]);
    let asker = world.call(client, &board(), "note.list", &json!({}));
    world.app_is_not_there(&board());
    let serial = world.starts()[0].0;
    world.calls.started(&mut world.state, serial, Ok(70), world.now);
    let link = world.app_is_reached(&board());
    world.wait(10 * SECOND - SECOND / 10);
    assert_eq!(world.came_for(asker), []);
    world.wait(SECOND / 10);
    world.told(asker, Told::NotNow);
    assert!(world.is_left(link), "it never said hello");
    let asker = world.call(client, &board(), "note.list", &json!({}));
    world.told(asker, Told::NotNow);
    assert_eq!(world.reaches(), []);
    world.wait(5 * SECOND);
    world.call(client, &board(), "note.list", &json!({}));
    assert_eq!(world.reaches(), [board().key]);
}

#[test]
fn an_app_that_cannot_be_started_is_not_available_at_once() {
    let mut world = World::new("start-fails");
    let client = world.person_with(5, &[&board()]);
    let asker = world.call(client, &board(), "note.list", &json!({}));
    world.app_is_not_there(&board());
    let serial = world.starts()[0].0;
    world.calls.started(&mut world.state, serial + 1, Err("another".into()), world.now);
    assert_eq!(world.came_for(asker), []);
    world.calls.started(&mut world.state, serial, Err("no room".into()), world.now);
    world.told(asker, Told::NotNow);
    world.is_at_rest();
}

#[test]
fn an_id_longer_than_the_window_server_takes_starts_nothing() {
    let mut world = World::new("long-id");
    let mut app = board();
    app.key.id = "x".repeat(201);
    world.state.catalog = catalog(vec![app.clone()]);
    let client = world.person_with(5, &[&app]);
    let asker = world.call(client, &app, "note.list", &json!({}));
    world.app_is_not_there(&app);
    assert_eq!(world.starts(), []);
    world.told(asker, Told::NotNow);
}

#[test]
fn a_program_that_was_not_opened_from_the_desktop_is_not_started_again() {
    let mut world = World::new("refused");
    let client = world.person_with(5, &[&board()]);
    let refused = |world: &mut World| {
        let call = world.call(client, &board(), "note.list", &json!({}));
        assert_eq!(world.reaches(), [board().key]);
        let why = "Close Atlas, and open it from the desktop.".to_owned();
        let link = Err(Unreached::Refused(why.clone()));
        world.calls.reached(&mut world.state, &board().key, link, world.now);
        assert_eq!(world.starts(), []);
        world.told(call, Told::NotSoOpened(why));
    };
    refused(&mut world);
    // The person may have done it by the next call.
    refused(&mut world);
    world.call(client, &board(), "note.list", &json!({}));
    world.app_is_reached(&board());
}

#[test]
fn an_app_reached_after_everybody_gave_up_is_left() {
    let mut world = World::new("reached-late");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.list", &json!({}));
    world.wait(10 * SECOND);
    world.calls.reached(&mut world.state, &board().key, Ok(Link(9)), world.now);
    assert!(world.is_left(Link(9)));
}

#[test]
fn an_app_started_for_a_client_is_left_a_minute_after_its_last_call() {
    let mut world = World::new("kept");
    let client = world.person_with(5, &[&board()]);
    let link = started(&mut world, client);
    let call = world.app_runs_call(link);
    world.wait(30 * SECOND);
    world.app_ends(link, call, End::Value { value: json!([]) });
    world.wait(50 * SECOND);
    world.call(client, &board(), "note.list", &json!({}));
    let call = world.app_runs_call(link);
    world.wait(20 * SECOND);
    assert!(!world.is_left(link), "a call is open");
    world.app_ends(link, call, End::Value { value: json!([]) });
    world.wait(MINUTE - SECOND);
    assert!(!world.is_left(link));
    world.wait(SECOND);
    assert!(world.is_left(link));
    assert!(world.calls.apps.is_empty() && world.calls.links.is_empty());
}

/// The board, started for a call of its list.
fn started(world: &mut World, client: ClientNumber) -> Link {
    world.call(client, &board(), "note.list", &json!({}));
    world.app_is_not_there(&board());
    let serial = world.starts()[0].0;
    world.calls.started(&mut world.state, serial, Ok(70), world.now);
    world.app_runs(&board())
}

#[test]
fn an_app_with_a_window_or_one_the_person_started_is_not_left() {
    let mut world = World::new("stays");
    let client = world.person_with(5, &[&board()]);
    let link = started(&mut world, client);
    let call = world.app_runs_call(link);
    world.app_says(link, FromApp::Windows { windows: vec![window(1)] });
    world.app_ends(link, call, End::Value { value: json!([]) });
    world.wait(5 * MINUTE);
    assert!(!world.is_left(link));
    let mut world = World::new("stays-person");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.list", &json!({}));
    let link = world.app_runs(&board());
    let call = world.app_runs_call(link);
    world.app_ends(link, call, End::Value { value: json!([]) });
    world.wait(5 * MINUTE);
    assert!(!world.is_left(link));
}

/// An app that holds work and asks for the service, and one work of its.
fn wants(world: &mut World, app: &App) -> Ask {
    world.calls.app_wants(&mut world.state, &app.key, world.now);
    let held = Held::Marked { wants: consent::Wants::Send, address: None, marks: vec![1] };
    Ask { ask: 1, follows: None, held }
}

#[test]
fn an_app_that_asks_is_connected_and_kept_while_it_holds_work() {
    let mut world = World::new("wants");
    let ask = wants(&mut world, &board());
    let mark = Mark {
        number: 1,
        item: "Milk".into(),
        action: "note.set-pinned".into(),
        by: dukui_actions_protocol::By::Client { name: "Assistant".into() },
        at: world.now.wall - 60,
    };
    let link = world.app_runs_with(&board(), Vec::new(), vec![mark]);
    world.app_says(link, FromApp::Ask(ask));
    let card = world.card_shows(MINUTE - SECOND);
    assert!(!world.is_left(link), "the person has not answered");
    world.answer(card, Answer::Allowed);
    world.wait(MINUTE - SECOND);
    assert!(!world.is_left(link));
    world.wait(SECOND);
    assert!(world.is_left(link), "it has no window and nothing to ask");
    world.is_at_rest();
}

#[test]
fn an_app_that_is_connected_or_has_no_actions_is_not_reached_for_asking() {
    let mut world = World::new("wants-again");
    wants(&mut world, &board());
    wants(&mut world, &board());
    let link = world.app_runs_with(&board(), vec![window(1)], Vec::new());
    wants(&mut world, &board());
    let mut other = board();
    other.key.id = "org.example.unknown".into();
    wants(&mut world, &other);
    assert_eq!(world.reaches(), []);
    world.wait(5 * MINUTE);
    assert!(!world.is_left(link), "it has a window");
}

#[test]
fn an_app_that_asks_and_does_not_answer_is_neither_started_nor_waited_for() {
    let mut world = World::new("wants-gone");
    wants(&mut world, &board());
    world.app_is_not_there(&board());
    assert_eq!(world.starts(), [], "it does not run any more");
    world.is_at_rest();
    wants(&mut world, &board());
    let link = world.app_is_reached(&board());
    world.wait(10 * SECOND);
    assert!(world.is_left(link), "it never said hello");
}

#[test]
fn an_app_that_ends_ends_its_calls_and_those_that_waited_start_it_again() {
    let mut world = World::new("ends");
    let client = world.person_with(5, &[&notes()]);
    let runs = world.call(client, &notes(), "note.list", &json!({}));
    let asks = world.call(client, &notes(), PIN, &note("7"));
    let waits = world.call(client, &notes(), "note.show", &note("7"));
    let link = world.app_runs(&notes());
    let call = match &world.app_hears(link)[..] {
        [ToApp::Call(_), ToApp::Call(Call { call, go: Go::Ask, .. })] => *call,
        other => panic!("{other:?}"),
    };
    world.app_says(link, FromApp::Ready { call, shown: words("Pin Plans") });
    let (card, _) = world.card();
    world.calls.app_gone(&mut world.state, link, world.now);
    world.told(runs, Told::AppStopped);
    world.told(asks, Told::AppStopped);
    assert_eq!(world.withdrawn(), [card]);
    assert_eq!(world.came_for(waits), []);
    let again = world.app_runs(&notes());
    assert_eq!(world.app_gets(again).action, "note.show");
    // What the old connection says still is nobody's.
    world.app_ends(link, 1, done());
    assert_eq!(world.came_for(waits), []);
}

#[test]
fn an_app_that_breaks_the_protocol_is_left_and_its_calls_end() {
    let hello = || FromApp::Hello {
        version: VERSION,
        windows: Vec::new(),
        documents: Vec::new(),
        marks: Vec::new(),
    };
    let link_ask = |ask| {
        FromApp::Ask(Ask {
            ask,
            follows: None,
            held: Held::Marked { wants: consent::Wants::Send, address: None, marks: vec![1] },
        })
    };
    let breaks: Vec<(&str, Vec<FromApp>)> = vec![
        ("twice", vec![hello()]),
        ("same-ask", vec![link_ask(1), link_ask(1)]),
        ("asks", (0..33).map(link_ask).collect()),
    ];
    for (name, says) in breaks {
        let mut world = World::new(&format!("breaks-{name}"));
        let client = world.person_with(5, &[&board()]);
        let asker = world.call(client, &board(), "note.list", &json!({}));
        let mark = mark(1, "Terminal's client", "note.export", world.now);
        let link = world.app_runs_with(&board(), Vec::new(), vec![mark]);
        for message in says {
            world.app_says(link, message);
        }
        assert!(world.is_left(link), "{name}");
        world.told(asker, Told::AppStopped);
        assert_eq!(world.withdrawn().len(), world.cards().len(), "{name}");
        world.is_at_rest();
        world.call(client, &board(), "note.list", &json!({}));
        assert_eq!(world.reaches(), [], "it is left alone for a while");
    }
}

pub(super) fn mark(number: u64, client: &str, action: &str, now: Now) -> Mark {
    Mark {
        number,
        by: dukui_actions_protocol::By::Client { name: client.into() },
        action: action.into(),
        item: format!("Draft {number}"),
        at: now.wall,
    }
}

#[test]
fn the_first_word_of_an_app_is_its_hello_in_a_version_there_is() {
    let nothing = |version| FromApp::Hello {
        version,
        windows: Vec::new(),
        documents: Vec::new(),
        marks: Vec::new(),
    };
    for (name, says) in
        [("version", nothing(0)), ("early", FromApp::Windows { windows: Vec::new() })]
    {
        let mut world = World::new(&format!("hello-{name}"));
        let client = world.person_with(5, &[&board()]);
        let asker = world.call(client, &board(), "note.list", &json!({}));
        let link = world.app_is_reached(&board());
        world.app_says(link, says);
        assert!(world.is_left(link));
        world.told(asker, Told::NotNow);
    }
    let mut world = World::new("hello-later");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.list", &json!({}));
    let link = world.app_is_reached(&board());
    world.app_says(link, nothing(9));
    assert_eq!(world.app_hears(link)[0], ToApp::Hello { version: VERSION });
}

#[test]
fn what_an_app_has_open_is_told_to_the_others_and_bounded() {
    let mut world = World::new("open");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.list", &json!({}));
    let link = world.app_runs(&board());
    let document = |id: String| Document { id, group: "page".into(), name: "Plan".into() };
    assert!(!world.state.happened.contains(&Happened::Open(board().key)), "it has none open");
    world.state.happened.clear();
    world.app_says(link, FromApp::Windows { windows: (1..=1000).map(window).collect() });
    assert_eq!(world.state.happened, [], "nobody is told of a window that came to the front");
    let documents = (0..2000).map(|id| document(id.to_string()));
    let documents: Vec<Document> =
        [document("x".repeat(65))].into_iter().chain(documents).collect();
    let open = Happened::Open(board().key);
    for _ in 0..2 {
        let documents = documents.clone();
        world.app_says(link, FromApp::Documents { documents });
        assert_eq!(world.state.happened, std::slice::from_ref(&open), "once for the same");
    }
    assert_eq!(world.calls.windows(&board().key).len(), 256);
    assert_eq!(world.calls.documents(&board().key).len(), 1000);
    assert_eq!(world.calls.documents(&board().key)[0].id, "0");
    world.calls.app_gone(&mut world.state, link, world.now);
    assert_eq!(world.state.happened, [open.clone(), open], "they closed with it");
    assert_eq!(world.calls.windows(&board().key), []);
}

#[test]
fn an_app_that_was_removed_is_left_and_its_calls_are_taken_back() {
    let mut world = World::new("removed");
    let client = world.person_with(5, &[&board()]);
    let asker = world.call(client, &board(), "note.list", &json!({}));
    let link = world.app_runs(&board());
    world.state.catalog = catalog(vec![notes()]);
    world.calls.apps_changed(&mut world.state, world.now);
    assert!(world.is_left(link));
    world.told(asker, Told::AppStopped);
    world.is_at_rest();
}

#[test]
fn a_program_of_the_system_is_told_which_app_a_client_is() {
    let told = |named: Named, sealed: bool| {
        let mut world = World::new("told-which-app");
        let mut app = notes();
        if sealed {
            app.from = crate::catalog::From::Sealed;
        }
        world.state.catalog = catalog(vec![app.clone(), assistant()]);
        world.state.grants.allow_remotes(true);
        let client = world.client_with(named, &[&app]);
        world.call(client, &app, "note.show", &note("7"));
        let link = world.app_runs(&app);
        world.app_gets(link).client.app.map(|app| (app.id, app.key))
    };
    let assistant = || Some((assistant().key.id, assistant().key.key));
    assert_eq!(told(declared(), true), assistant());
    // What runs in an app has no more than it has.
    assert_eq!(told(plugin("Web search", 9), true), assistant());
    let inside = Named { owner: declared().owner, ..program(9) };
    assert_eq!(told(inside, true), assistant());
    let elsewhere = Named { inside: Some(crate::samples::assistant().key), ..remote(9) };
    assert_eq!(told(elsewhere, true), assistant());
    assert_eq!(told(typing(5), true), None);
    // Another app does nothing for it that the app could not.
    assert_eq!(told(declared(), false), None);
}
