// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a client hears of each way a call can go in its app.

use std::collections::BTreeSet;

use super::*;
use crate::log::Canceler;
use crate::samples::{declared, plugin};
use crate::state::Happened;

/// A client with a call of `action` that runs in the board.
fn running(name: &str, action: &str) -> (World, ClientNumber, Link, CallNumber, Asker) {
    let mut world = World::new(name);
    let client = world.person_with(5, &[&board()]);
    let asker = world.call(client, &board(), action, &json!({}));
    let link = world.app_runs_with(&board(), vec![window(1)], Vec::new());
    let heard = world.app_gets(link);
    if heard.go == Go::Ask {
        let shown = words("Do it");
        world.app_says(link, FromApp::Ready { call: heard.call, shown });
        world.person(Answer::Allowed);
        assert_eq!(world.app_hears(link).len(), 1);
    }
    (world, client, link, heard.call, asker)
}

#[test]
fn each_end_a_call_can_have_is_told_in_its_words() {
    let ends = [
        (End::Refused { why: "It is locked.".into() }, Told::App("It is locked.".into())),
        (End::Failed { why: "It broke.".into() }, Told::App("It broke.".into())),
        (End::Stopped { why: None }, Told::Stopped(None)),
        (End::Stopped { why: Some("Newer.".into()) }, Told::Stopped(Some("Newer.".into()))),
        (End::Ambiguous { targets: Vec::new() }, Told::NoWindow),
        (End::NoTarget, Told::NoWindow),
        (End::Loading, Told::Loading),
        (End::TookTooLong, Told::TookTooLong),
        (End::NotNow, Told::NotNow),
    ];
    for (at, (end, told)) in ends.into_iter().enumerate() {
        let (mut world, _, link, call, asker) = running(&format!("end-{at}"), "list.select");
        world.app_ends(link, call, end);
        world.told(asker, told);
        assert_eq!(world.app_hears(link), []);
        world.is_at_rest();
    }
}

#[test]
fn several_targets_are_the_client_s_to_choose_from() {
    let (mut world, client, link, call, asker) = running("targets", "list.select");
    let target = |number| Target { number, window: 1, role: format!("list {number}") };
    world.app_ends(link, call, End::Ambiguous { targets: (0..200).map(target).collect() });
    let came = world.came_for(asker);
    let [Came::Choose(targets)] = &came[..] else { panic!("{came:?}") };
    assert_eq!(targets.len(), 100, "more than a client chooses among");
    let mut order = order(&board(), "list.select", &json!({}));
    (order.window, order.target) = (Some(1), Some(7));
    world.wants(client, Wants::Call(order));
    let call = world.app_gets(link);
    assert_eq!((call.window, call.target), (Some(1), Some(7)));
}

#[test]
fn a_window_the_app_does_not_have_takes_no_call() {
    let (mut world, client, link, ..) = running("no-window", "list.select");
    let mut order = order(&board(), "list.select", &json!({}));
    order.window = Some(2);
    let asker = world.wants(client, Wants::Call(order));
    world.told(asker, Told::NoWindow);
    assert_eq!(world.app_hears(link), []);
}

#[test]
fn a_document_that_is_not_open_is_no_window() {
    let (mut world, client, link, ..) = running("document", "note.list");
    let read = json!({"document": "d1"});
    let asker = world.call(client, &board(), "page.text", &read);
    world.told(asker, Told::NoWindow);
    let document = Document { id: "d1".into(), group: "page".into(), name: "Plan.md".into() };
    world.app_says(link, FromApp::Documents { documents: vec![document] });
    world.call(client, &board(), "page.text", &read);
    assert_eq!(world.app_gets(link).go, Go::Ask, "what a document says is the person's own");
}

#[test]
fn a_command_that_replies_gives_its_value_and_any_other_that_it_ran() {
    let value = End::Value { value: json!("text") };
    let (mut world, _, link, call, asker) = running("replies", "note.export");
    world.app_ends(link, call, value.clone());
    assert_eq!(world.came_for(asker), [Came::Value(json!("text"))]);
    let (mut world, _, link, call, asker) = running("replies-not", "note.export");
    world.app_ends(link, call, done());
    world.told(asker, Told::NoReply);
    let (mut world, _, link, call, asker) = running("no-reply", "list.select");
    world.app_ends(link, call, value);
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);
}

#[test]
fn a_query_with_no_answer_took_too_long_and_a_late_one_is_passed_over() {
    let (mut world, _, link, call, asker) = running("late-query", "note.list");
    world.wait(45 * SECOND);
    world.told(asker, Told::TookTooLong);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
    world.app_ends(link, call, End::Value { value: json!([]) });
    assert_eq!(world.came_for(asker), []);
    assert!(!world.is_left(link));
}

#[test]
fn a_command_that_replies_has_ten_minutes() {
    let (mut world, _, link, call, asker) = running("late-reply", "note.export");
    world.wait(10 * MINUTE - SECOND);
    assert_eq!(world.came_for(asker), []);
    world.wait(SECOND);
    world.told(asker, Told::NoReply);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
    world.wait(10 * SECOND);
    world.is_at_rest();
}

#[test]
fn a_long_command_works_on_after_ten_minutes_and_its_end_is_logged() {
    let (mut world, _, link, call, asker) = running("long", "note.sync");
    world.wait(10 * MINUTE);
    world.told(asker, Told::StillWorking);
    assert_eq!(world.app_hears(link), [], "it is not taken back");
    assert_eq!(world.logged(), []);
    world.wait(60 * MINUTE);
    world.app_ends(link, call, End::Done { undo: Some("Sync".into()) });
    assert_eq!(world.came_for(asker), []);
    let end = crate::log::End::Done { undo: Some("Sync".into()) };
    assert_eq!(world.logged(), [("note.sync".to_owned(), end)]);
    world.is_at_rest();
}

#[test]
fn a_long_command_that_was_said_to_go_on_outlives_its_client_and_not_the_grant() {
    for by in [Canceler::Client, Canceler::Person] {
        let (mut world, client, link, call, asker) = running(&format!("long-{by:?}"), "note.sync");
        world.wait(10 * MINUTE);
        world.told(asker, Told::StillWorking);
        world.calls.taken_back(&mut world.state, client, None, by, world.now);
        let who = world.calls.who_left(&world.state, &board().key, world.now);
        assert_eq!(who.and_then(|left| left.who), Some(typing(5)), "it may ask for rights still");
        if by == Canceler::Person {
            assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
            continue;
        }
        assert_eq!(world.app_hears(link), []);
        world.wait(60 * MINUTE);
        world.app_ends(link, call, done());
        let end = crate::log::End::Done { undo: None };
        assert_eq!(world.logged(), [("note.sync".to_owned(), end)]);
        world.is_at_rest();
    }
}

#[test]
fn a_call_that_is_canceled_is_taken_back_from_the_app_and_not_answered() {
    let (mut world, client, link, call, asker) = running("cancel", "note.list");
    world.cancel(asker, client);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
    assert_eq!(world.came_for(asker), []);
    world.is_at_rest();
}

#[test]
fn a_call_that_is_canceled_while_its_card_shows_takes_the_card_back() {
    let mut world = World::new("cancel-card");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    let (card, _) = world.card();
    world.cancel(asker, client);
    assert_eq!(world.withdrawn(), [card]);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
    world.answer(card, Answer::Allowed);
    assert_eq!(world.app_hears(link), [], "a yes to it comes too late");
    world.is_at_rest();
}

#[test]
fn everything_a_connection_waited_for_ends_with_it() {
    let mut world = World::new("left");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    world.call(client, &notes(), "note.show", &note("7"));
    let list = order(&notes(), "note.list", &json!({}));
    let stays = world.wants_on(99, client, Wants::Call(list));
    let link = world.app_runs(&notes());
    let asked = world.app_hears(link);
    assert_eq!(asked.len(), 2);
    world.calls.left(&mut world.state, Conn(u64::from(client)), world.now);
    let heard = world.app_hears(link);
    assert!(matches!(heard[..], [ToApp::Cancel { .. }]), "{heard:?}");
    let ToApp::Call(Call { call, .. }) = asked[1] else { panic!("{asked:?}") };
    world.app_ends(link, call, End::Value { value: json!([]) });
    assert_eq!(world.came_for(stays), [Came::Value(json!([]))]);
    world.is_at_rest();
}

#[test]
fn progress_only_rises_and_comes_no_faster_than_a_bar_moves() {
    let (mut world, _, link, call, asker) = running("progress", "note.sync");
    let says = |world: &mut World, part, text: &str| {
        world.app_says(link, FromApp::Progress { call, part, text: text.into() });
    };
    says(&mut world, Some(0.5), "Half");
    says(&mut world, Some(0.6), "Too soon");
    world.wait(SECOND);
    says(&mut world, Some(0.2), "Back");
    world.wait(SECOND);
    says(&mut world, Some(7.0), "");
    let progress = |part, text: &str| Came::Progress { part, text: text.into() };
    let came = world.came_for(asker);
    assert_eq!(
        came,
        [progress(Some(0.5), "Half"), progress(None, "Back"), progress(Some(1.0), "")]
    );
}

#[test]
fn what_an_app_says_of_a_call_it_was_not_given_is_passed_over() {
    let (mut world, _, link, call, asker) = running("not-given", "note.list");
    for number in [call + 1, 0, u64::MAX] {
        world.app_ends(link, number, End::Value { value: json!("no") });
        world.app_says(link, FromApp::Ready { call: number, shown: words("no") });
        world.app_says(link, FromApp::Target { call: number, surface: 11 });
        world.app_says(link, FromApp::Progress { call: number, part: None, text: "no".into() });
        let values = vec!["no".into()];
        world.app_says(link, FromApp::Completed { ask: number, values, more: false });
        world.app_says(link, FromApp::Prompted { ask: number, messages: Ok(Vec::new()) });
    }
    // Nor does an answer of another kind end it.
    world.app_says(link, FromApp::Prompted { ask: call, messages: Ok(Vec::new()) });
    world.app_says(link, FromApp::Ready { call, shown: words("no card") });
    assert_eq!(world.came_for(asker), []);
    assert!(world.cards().is_empty());
    world.app_ends(link, call, End::Value { value: json!(1) });
    world.app_ends(link, call, End::Value { value: json!(2) });
    assert_eq!(world.came_for(asker), [Came::Value(json!(1))], "it ends once");
    assert!(!world.is_left(link));
}

#[test]
fn an_app_that_ran_a_call_before_the_yes_is_left_and_its_answer_goes_nowhere() {
    let ran = [End::Value { value: json!("secret") }, done(), End::Failed { why: "secret".into() }];
    for (at, end) in ran.into_iter().enumerate() {
        for ready in [false, true] {
            let mut world = World::new(&format!("ran-{at}-{ready}"));
            let client = world.person_with(5, &[&notes()]);
            let asker = world.call(client, &notes(), "note.text", &note("7"));
            let link = world.app_runs(&notes());
            let call = world.app_gets(link).call;
            if ready {
                world.app_says(link, FromApp::Ready { call, shown: words("Read Plans") });
            }
            world.app_ends(link, call, end.clone());
            assert!(world.is_left(link));
            assert_eq!(world.withdrawn().len(), usize::from(ready));
            world.told(asker, Told::AppStopped);
            world.is_at_rest();
        }
    }
}

#[test]
fn everything_an_app_gives_a_client_counts_as_read() {
    type Gives = fn(CallNumber) -> FromApp;
    let gives: [(&str, Gives); 6] = [
        ("note.list", |call| ended(call, End::Value { value: json!([]) })),
        ("note.list", |call| ended(call, End::Refused { why: "Bo has it.".into() })),
        ("list.select", |call| ended(call, End::Done { undo: Some("Select Bo".into()) })),
        ("list.select", |call| ended(call, End::Stopped { why: Some("Bo.".into()) })),
        ("list.select", |call| {
            let targets = vec![Target { number: 1, window: 1, role: "list 1".into() }];
            ended(call, End::Ambiguous { targets })
        }),
        ("list.select", |call| FromApp::Progress { call, part: None, text: "Bo".into() }),
    ];
    for (at, (action, gives)) in gives.into_iter().enumerate() {
        let (mut world, client, link, call, _) = running(&format!("read-{at}"), action);
        assert!(!has_read(&mut world, client), "{at}");
        world.app_says(link, gives(call));
        assert!(has_read(&mut world, client), "{at}");
    }
    let (mut world, client, link, call, _) = running("read-not", "list.select");
    world.app_ends(link, call, done());
    assert!(!has_read(&mut world, client), "that it ran is the service's own word");
}

fn ended(call: CallNumber, end: End) -> FromApp {
    FromApp::Ended { call, end, touched: Vec::new() }
}

/// Whether the client is held to have read something: only then does what
/// it passes to an app that sends need a card.
fn has_read(world: &mut World, client: ClientNumber) -> bool {
    use crate::carried::Carries;
    use crate::grants::{Asks, Before, Keeps, Request};
    let app = mail();
    let who = world.state.clients.get(client).unwrap().named.clone();
    let grants = &mut world.state.grants;
    if !grants.granted(&who).contains(&app.key) {
        let asks = Asks::Access { words: "mail", folded: "mail", matches: &[&app] };
        let request = Request { who: &who, own: None, asks, number: 0 };
        let Before::Card(needs) = grants.before(&request, world.now) else { panic!() };
        grants.answered(&request, &needs, Answer::Allowed, 0, world.now).unwrap();
    }
    let action = app.action("message.list").unwrap();
    let carries = Carries { data: true, notes: Vec::new() };
    let asks = Asks::Call { app: &app, action, carries: &carries, keeps: Keeps::Once };
    grants.before(&Request { who: &who, own: None, asks, number: 0 }, world.now) != Before::Go
}

#[test]
fn an_id_the_app_answered_with_is_one_it_handed_out() {
    let mut world = World::new("handed");
    let mut app = board();
    app.actions.sends_out = true;
    for action in &mut app.actions.list {
        if action.id.0 == "note.list" {
            let mut with = serde_json::to_value(action.input_schema.json()).unwrap();
            with["properties"] = json!({"first": {"$ref": "#/$defs/note-id"}});
            action.output_schema = Some(serde_json::from_value(with).unwrap());
        }
    }
    world.state.catalog = catalog(vec![app.clone()]);
    let client = world.person_with(5, &[&app]);
    world.call(client, &app, "note.list", &json!({}));
    let link = world.app_runs(&app);
    let call = world.app_runs_call(link);
    world.app_ends(link, call, End::Value { value: json!({"first": "7"}) });
    world.call(client, &app, "note.choose", &note("7"));
    assert_eq!(world.app_gets(link).go, Go::Run, "it names what it was given");
    world.call(client, &app, "note.choose", &note("8"));
    assert_eq!(world.app_gets(link).go, Go::Ask, "that number is the client's own");
}

#[test]
fn a_completion_gives_what_the_app_knows_and_hands_out_its_ids() {
    let mut world = World::new("complete");
    let client = world.person_with(5, &[&board()]);
    let complete = |typed: &str| Wants::Complete {
        app: board().key,
        action: "note.choose".into(),
        argument: "note".into(),
        typed: typed.into(),
    };
    let asker = world.wants(client, complete("7"));
    let link = world.app_runs(&board());
    let heard = world.app_hears(link);
    let [ToApp::Complete { ask, .. }] = heard[..] else { panic!("{heard:?}") };
    let values: Vec<String> = (0..150).map(|number| number.to_string()).collect();
    world.app_says(link, FromApp::Completed { ask, values, more: false });
    let came = world.came_for(asker);
    let [Came::Completed { values, more: true }] = &came[..] else { panic!("{came:?}") };
    assert_eq!(values.len(), 100);
    assert!(has_read(&mut world, client));
    world.is_at_rest();
}

#[test]
fn a_completion_that_would_need_a_card_gives_nothing() {
    let mut world = World::new("complete-card");
    let mut app = board();
    for action in &mut app.actions.list {
        if action.id.0 == "note.choose" {
            action.choices = serde_json::from_value(json!({"note": "note.names"})).unwrap();
        }
    }
    let names = crate::samples::action("note.names", "query", "sensitive", &json!({}));
    app.actions.list.push(serde_json::from_value(names).unwrap());
    world.state.catalog = catalog(vec![app.clone()]);
    let client = world.person_with(5, &[&app]);
    let asker = world.wants(
        client,
        Wants::Complete {
            app: app.key.clone(),
            action: "note.choose".into(),
            argument: "note".into(),
            typed: String::new(),
        },
    );
    let link = world.app_runs(&app);
    let nothing = Came::Completed { values: Vec::new(), more: false };
    assert_eq!(world.came_for(asker), [nothing]);
    assert!(world.cards().is_empty());
    assert_eq!(world.app_hears(link), []);
    assert!(!world.log().iter().any(|record| matches!(record.what, What::Read { .. })));
}

#[test]
fn what_the_person_took_back_ends_at_once_and_a_command_has_a_while_to_say_what_it_did() {
    let (mut world, client, link, call, asker) = running("taken", "note.export");
    let waits = world.call(client, &board(), "note.sync", &json!({}));
    let words_for = world.app_gets(link).call;
    world.calls.taken_back(
        &mut world.state,
        client,
        Some(&board().key),
        Canceler::Person,
        world.now,
    );
    world.told(asker, Told::TakenBack);
    world.told(waits, Told::TakenBack);
    let canceled = [ToApp::Cancel { call }, ToApp::Cancel { call: words_for }];
    assert_eq!(world.app_hears(link), canceled);
    assert!(world.state.happened.contains(&Happened::Apps(client)));
    world.app_ends(link, call, End::Value { value: json!("too late") });
    assert_eq!(world.came_for(asker), []);
    let mut logged = world.logged();
    logged.retain(|(action, _)| action == "note.export");
    assert_eq!(logged, [("note.export".to_owned(), crate::log::End::Gave)], "it did run");
    world.is_at_rest();
}

#[test]
fn an_action_an_update_dropped_ends_the_calls_that_wait_for_it() {
    let mut world = World::new("dropped");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    let (card, _) = world.card();
    let mut updated = notes();
    updated.actions.list.retain(|action| action.id.0 != PIN);
    world.state.catalog = catalog(vec![updated]);
    world.calls.apps_changed(&mut world.state, world.now);
    assert_eq!(world.withdrawn(), [card]);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
    world.told(asker, Told::NoSuchAction);
}

#[test]
fn nothing_that_changes_goes_while_the_log_takes_no_record_and_reads_go_on() {
    let mut world = World::new("full");
    let client = world.person_with(5, &[&notes()]);
    let waits = world.call(client, &notes(), PIN, &note("6"));
    let link = world.app_runs(&notes());
    let waiting = world.app_words(link, &words("Pin Plans"));
    let (card, _) = world.card();
    // Nothing can be made in a folder that is a file.
    let folder = world.scratch.path.join("log");
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "").unwrap();
    world.now = world.now.after(Duration::from_hours(24));
    world.state.grants.ruled(Rule::Allowed, world.now);
    let list = world.call(client, &notes(), "note.list", &json!({}));
    let call = world.app_runs_call(link);
    world.app_ends(link, call, End::Value { value: json!([]) });
    assert_eq!(world.came_for(list), [Came::Value(json!([]))]);
    world.answer(card, Answer::Allowed);
    world.told(waits, Told::NotNow);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call: waiting }]);
    for action in ["note.show", PIN] {
        let asker = world.call(client, &notes(), action, &note("7"));
        world.told(asker, Told::NotNow);
        assert_eq!(world.app_hears(link), []);
    }
    let reports = world.take(|does| matches!(does, Does::Report { .. }).then_some(()));
    assert_eq!(reports.len(), 1, "said once");
}

#[test]
fn a_client_that_calls_without_a_pause_is_told_to_slow_down() {
    let mut world = World::new("pace");
    let client = world.person_with(5, &[&notes()]);
    let askers: Vec<Asker> =
        (0..101).map(|_| world.call(client, &notes(), "note.list", &json!({}))).collect();
    world.told(askers[100], Told::TooManyCalls);
    assert_eq!(world.came_for(askers[99]), []);
}

#[test]
fn a_connection_has_so_many_calls_open_and_so_many_bytes_in_them() {
    let mut world = World::new("load");
    let client = world.person_with(5, &[&notes()]);
    let mut asker = world.call(client, &notes(), PIN, &note("7"));
    for _ in 0..512 {
        // As fast as the pace lets it.
        world.wait(Duration::from_millis(19));
        asker = world.call(client, &notes(), PIN, &note("7"));
    }
    world.told(asker, Told::TooManyCalls);
    let mut world = World::new("load-bytes");
    let client = world.person_with(5, &[&notes()]);
    for _ in 0..2 {
        let asker = world.call(client, &notes(), PIN, &note(&"7".repeat(3 << 20)));
        assert_eq!(world.came_for(asker), []);
    }
    let asker = world.call(client, &notes(), PIN, &note(&"7".repeat(3 << 20)));
    world.told(asker, Told::TooManyCalls);
}

#[test]
fn arguments_that_no_message_to_an_app_holds_are_refused() {
    let mut world = World::new("load-frame");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note(&"7".repeat(4 << 20)));
    world.told(asker, Told::Arguments("The arguments are too long for an app.".into()));
    world.is_at_rest();
}

#[test]
fn what_an_app_has_not_taken_yet_holds_back_the_next_calls_and_not_the_app() {
    let mut world = World::new("untaken");
    let client = world.person_with(5, &[&notes()]);
    let other = world.person_with(6, &[&notes()]);
    let long = note(&"7".repeat(5 << 19));
    world.call(client, &notes(), "note.show", &long);
    let link = world.app_runs(&notes());
    let first = world.app_runs_call(link);
    world.calls.app_took(&mut world.state, link, world.now);
    // The first of these goes, as the app took all there was.
    let second = world.call(client, &notes(), "note.show", &long);
    let taken = world.app_runs_call(link);
    let third = world.call(client, &notes(), "note.show", &long);
    assert_eq!(world.app_hears(link), []);
    world.call(other, &notes(), "note.show", &note("8"));
    let short = world.app_runs_call(link);
    // One that is given up is over for its client, and still to be taken.
    world.cancel(second, client);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call: taken }]);
    for call in [first, short] {
        world.app_ends(link, call, done());
    }
    assert_eq!(world.app_hears(link), []);
    assert_eq!(world.came_for(third), []);
    world.calls.app_took(&mut world.state, link, world.now);
    world.app_runs_call(link);
}

#[test]
fn one_client_does_not_take_all_the_room_in_an_app() {
    let mut world = World::new("room");
    let client = world.person_with(5, &[&notes()]);
    let other = world.person_with(6, &[&notes()]);
    let askers: Vec<Asker> =
        (0..65).map(|_| world.call(client, &notes(), "note.list", &json!({}))).collect();
    let link = world.app_runs(&notes());
    assert_eq!(world.app_hears(link).len(), 64);
    world.call(other, &notes(), "note.list", &json!({}));
    let call = world.app_runs_call(link);
    assert_eq!(call, 65);
    world.app_ends(link, 3, End::Value { value: json!([]) });
    assert_eq!(world.app_runs_call(link), 66, "the one that waited goes");
    assert_eq!(world.came_for(askers[64]), []);
}

#[test]
fn a_long_command_run_as_a_task_has_no_time_limit() {
    let (mut world, client, link, call, asker) = running("long-task", "note.sync");
    world.calls.wants(&mut world.state, asker, client, Wants::Task, world.now);
    world.wait(600 * MINUTE);
    assert_eq!(world.came_for(asker), []);
    world.app_ends(link, call, End::Done { undo: Some("Sync".into()) });
    assert_eq!(world.came_for(asker), [Came::Done { undo: Some("Sync".into()) }]);
    world.is_at_rest();
}

#[test]
fn a_command_that_replies_keeps_its_ten_minutes_as_a_task() {
    let (mut world, client, _, _, asker) = running("reply-task", "note.export");
    world.calls.wants(&mut world.state, asker, client, Wants::Task, world.now);
    world.wait(10 * MINUTE);
    world.told(asker, Told::NoReply);
}

#[test]
fn an_app_can_tell_clients_apart_for_good_though_names_and_numbers_come_again() {
    let mut world = World::new("keys");
    // Programs in the terminal have one name between them.
    let named = [declared(), typing(5), typing(6), plugin("one", 9), plugin("two", 9)];
    let keys =
        |world: &World| named.each_ref().map(|named| world.state.clients.key(&named.identity));
    let first = keys(&world);
    assert_eq!(first.iter().collect::<BTreeSet<_>>().len(), named.len());
    assert_eq!(keys(&world), first);

    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "list.select", &json!({}));
    let link = world.app_runs_with(&board(), vec![window(1)], Vec::new());
    assert_eq!(world.app_gets(link).client.key, first[1]);

    // Another run: an app is who it was, and a shell of the same number is
    // another one.
    world.state.clients.run = [1; 16];
    let second = keys(&world);
    assert_eq!(second[0], first[0]);
    assert!(second[1..].iter().zip(&first[1..]).all(|(second, first)| second != first));
}
