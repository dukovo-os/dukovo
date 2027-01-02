// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the log has of a call.

use dukui_actions_protocol::{By as NotedBy, Noted, What as Chain};

use super::*;
use crate::log::{Answered, Argument, Canceler, End as Ended, Said};

#[test]
fn a_call_is_one_record_with_the_answer_the_items_and_the_names_they_had() {
    let mut world = World::new("record");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Allowed);
    let touched = |kind: &str, id: &str| Touched {
        kind: kind.into(),
        id: id.into(),
        before: Some("Plans".into()),
        after: Some("Plans".into()),
        changed: true,
    };
    // An app touches only what is of a type it has.
    let items =
        vec![touched("note-id", "7"), touched("mail-id", "7"), touched("note-id", &"7".repeat(65))];
    world.app_says(link, FromApp::Ended { call, end: done(), touched: items });
    let record = world.log().pop().unwrap();
    assert!(matches!(record.by, By::Client { .. }));
    assert_eq!(record.app.unwrap().name, "Notes");
    let named = Argument { name: "note".into(), value: "Plans".into() };
    let call = What::Call {
        action: PIN.into(),
        arguments: vec![named],
        targets: vec![touched("note-id", "7")],
        answer: Some(Answered::Allowed),
        end: Ended::Done { undo: None },
        said: Said::AtEnd,
    };
    assert_eq!(record.what, call);
    assert_eq!(world.logged().len(), 1);
}

#[test]
fn a_call_that_did_not_go_is_logged_with_why_and_who_gave_it_up() {
    let mut world = World::new("record-not");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    world.app_words(link, &words("Pin Plans"));
    world.cancel(asker, client);
    world.call(client, &notes(), "note.list", &json!({}));
    let heard = world.app_hears(link);
    let Some(ToApp::Call(Call { call, .. })) = heard.last() else { panic!("{heard:?}") };
    world.app_ends(link, *call, End::Stopped { why: Some("Newer.".into()) });
    world.call(client, &notes(), "note.show", &note("7"));
    world.calls.taken_back(
        &mut world.state,
        client,
        Some(&notes().key),
        Canceler::Person,
        world.now,
    );
    world.wait(10 * SECOND);
    world.call(client, &mail(), "message.list", &json!({}));
    let canceled = |by, why: Option<&str>| Ended::Canceled { by, why: why.map(Into::into) };
    let not = Ended::Not { why: Told::NoSuchAction.to_string() };
    assert_eq!(
        world.logged(),
        [
            (PIN.to_owned(), canceled(Canceler::Client, None)),
            ("note.list".to_owned(), canceled(Canceler::App, Some("Newer."))),
            ("note.show".to_owned(), canceled(Canceler::Person, None)),
            ("message.list".to_owned(), not),
        ]
    );
}

#[test]
fn calls_that_came_too_fast_are_one_record_a_minute_with_how_many() {
    let mut world = World::new("record-paced");
    let client = world.person_with(5, &[&notes()]);
    let before = world.log().len();
    let mut refused = 0;
    while refused < 40 {
        let asker = world.call(client, &notes(), "note.show", &note("7"));
        let came = world.came_for(asker);
        refused += usize::from(matches!(came[..], [Came::Told(Told::TooManyCalls)]));
    }
    let lost = |world: &World| -> Vec<(By, String)> {
        let records = world.log().split_off(before).into_iter();
        let lost = records.filter_map(|record| match record.what {
            What::Lost { what } => Some((record.by, what)),
            _ => None,
        });
        lost.collect()
    };
    assert_eq!(lost(&world), [], "more may come");
    world.wait(MINUTE);
    let [(By::Client { name, .. }, what)] = &lost(&world)[..] else { panic!("{:?}", lost(&world)) };
    assert_eq!(name, "What you type in Terminal window 1");
    assert_eq!(what, "40 calls, refused as too many came at once");
    world.wait(10 * MINUTE);
    assert_eq!(lost(&world).len(), 1, "none was since");
}

#[test]
fn what_a_command_changed_after_its_client_gave_it_up_is_known_all_the_same() {
    let mut world = World::new("record-late");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Allowed);
    world.cancel(asker, client);
    let renamed = Touched {
        kind: "note-id".into(),
        id: "7".into(),
        before: Some("Plans".into()),
        after: Some("Tax".into()),
        changed: true,
    };
    world.app_says(link, FromApp::Ended { call, end: done(), touched: vec![renamed] });
    // Its name on a later card says so.
    let known = world.state.log.items().known(&notes().key, "note-id", "7", world.now);
    assert!(matches!(known, crate::log::Known::Changed(_)));
    assert_eq!(world.logged(), [(PIN.to_owned(), Ended::Done { undo: None })]);
}

#[test]
fn a_chain_is_logged_as_the_client_s_only_if_the_app_ran_its_command() {
    let mut world = World::new("chain-noted");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), "note.show", &note("7"));
    let link = world.app_runs(&notes());
    world.app_runs_call(link);
    let name = "What you type in Terminal window 1";
    let noted = |name: &str, first: &str| {
        FromApp::Noted(Noted {
            by: NotedBy::Client { name: name.into() },
            first: first.into(),
            action: Some("note.erase".into()),
            what: Chain::NotScriptable,
        })
    };
    world.app_says(link, noted(name, "note.show"));
    world.app_says(link, noted("Somebody else", "note.show"));
    world.app_says(link, noted(name, "note.list"));
    let chains: Vec<bool> = world
        .log()
        .into_iter()
        .filter(|record| matches!(record.what, What::Chain { .. }))
        .map(|record| matches!(record.by, By::Client { .. }))
        .collect();
    assert_eq!(chains, [true, false, false]);
}

#[test]
fn a_chain_that_two_clients_of_one_name_may_have_begun_is_logged_as_neither_s() {
    let mut world = World::new("chain-two");
    let clients = [5, 6].map(|process| {
        // An hour has the first cards of one of them alone.
        world.wait(Duration::from_hours(1));
        world.client_with(program(process), &[&notes()])
    });
    let mut link = None;
    for client in clients {
        world.call(client, &notes(), "note.show", &note("7"));
        let link = *link.get_or_insert_with(|| world.app_runs(&notes()));
        let call = world.app_runs_call(link);
        world.app_ends(link, call, done());
    }
    let noted = Noted {
        by: NotedBy::Client { name: program(5).name },
        first: "note.show".into(),
        action: Some("note.erase".into()),
        what: Chain::NotScriptable,
    };
    world.app_says(link.unwrap(), FromApp::Noted(noted));
    let log = world.log();
    let chain = log.iter().find(|record| matches!(record.what, What::Chain { .. })).unwrap();
    assert_eq!(chain.by, By::App);
}

#[test]
fn an_app_has_so_many_notes_a_minute_a_count_of_the_rest_and_one_that_says_there_were_more() {
    let mut world = World::new("noted-most");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), "note.show", &note("7"));
    let link = world.app_runs(&notes());
    let before = world.log().len();
    let noted = || {
        FromApp::Noted(Noted {
            by: NotedBy::Page { site: "https://example.org".into() },
            first: "note.show".into(),
            action: None,
            what: Chain::NotCopied,
        })
    };
    for _ in 0..1500 {
        world.app_says(link, noted());
    }
    let log = world.log();
    // A chain that was not copied changed nothing, so a hundred are written.
    assert_eq!(log.len() - before, 101);
    assert!(matches!(log.last().unwrap().what, What::Lost { .. }));
    world.wait(MINUTE);
    world.app_says(link, noted());
    let log = world.log();
    let counts = |record: &Record| matches!(record.what, What::More { calls: 900, ran: 0 });
    assert_eq!(log.iter().filter(|record| counts(record)).count(), 1, "{:?}", log.last());
    assert!(matches!(log.last().unwrap().what, What::Chain { .. }));
}

#[test]
fn asking_for_an_app_is_logged_with_the_app_the_person_chose() {
    let mut world = World::new("record-access");
    world.person_with(5, &[&notes()]);
    let log = world.log();
    let [first, access] = &log[..] else { panic!("{log:?}") };
    let asked = "to use the person's apps".into();
    assert_eq!(first.what, What::Card { asked, answer: Answered::Allowed });
    assert_eq!(access.app.as_ref().unwrap().key, notes().key);
    let what = What::Access { words: "notes".into(), answer: Some(Answered::Allowed) };
    assert_eq!(access.what, what);
}

#[test]
fn a_record_a_mark_points_to_is_marked() {
    let mut world = World::new("record-marked");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.sync", &json!({}));
    let mark = super::apps::mark(1, "What you type in Terminal window 1", "note.sync", world.now);
    let link = world.app_runs_with(&board(), Vec::new(), vec![mark]);
    let call = world.app_words(link, &words("Sync"));
    world.person(Answer::Allowed);
    world.app_ends(link, call, done());
    let records = world.log();
    let marked: Vec<bool> = records.iter().map(|record| world.calls.is_marked(record)).collect();
    assert_eq!(marked, [false, false, true]);
    world.calls.app_gone(&mut world.state, link, world.now);
    assert!(world.calls.is_marked(&records[2]), "the mark is there though the app is not");
}
