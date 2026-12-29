// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the person is asked, and what each answer does.

use super::super::card;
use super::*;
use crate::log::{Canceler, End as Ended, InApp, Said};
use crate::samples::{declared, plugin, remote};
use crate::state::Happened;
use crate::who::Identity;

#[test]
fn a_first_call_asks_to_use_apps_and_then_for_the_app() {
    let mut world = World::new("first");
    let client = world.client(typing(5));
    let asker = world.wants(client, Wants::Access { words: "notes".into() });
    let (card, asks) = world.card();
    assert!(matches!(asks, consent::Asks::Use { .. }));
    world.answer(card, Answer::Allowed);
    let (card, asks) = world.card();
    let consent::Asks::Grant { query, apps } = asks else { panic!("{asks:?}") };
    assert_eq!((query.as_str(), apps[0].app.name.as_str()), ("notes", "Notes"));
    assert_eq!(world.came_for(asker), []);
    world.answer(card, Answer::Allowed);
    assert_eq!(world.came_for(asker), [Came::Has(notes().key)]);
    let happened = std::mem::take(&mut world.state.happened);
    assert_eq!(happened, [crate::state::Happened::Apps(client)]);
    world.is_at_rest();
}

#[test]
fn the_app_the_person_chose_of_the_list_is_the_one_the_client_has() {
    let mut world = World::new("choice");
    let mut apps = [mail(), notes()];
    for app in &mut apps {
        app.actions.kinds = kinds("notes");
    }
    world.state.catalog = Catalog::of(apps.to_vec());
    let client = world.client(typing(5));
    let asker = world.wants(client, Wants::Access { words: "notes".into() });
    world.person(Answer::Allowed);
    let (card, asks) = world.card();
    let consent::Asks::Grant { apps, .. } = asks else { panic!("{asks:?}") };
    assert_eq!(apps.len(), 2);
    let second = apps[1].app.id.clone();
    world.calls.answered(&mut world.state, card, Answer::Allowed, 1, world.now);
    let came = world.came_for(asker);
    assert!(matches!(&came[..], [Came::Has(app)] if app.id == second), "{came:?}");
}

#[test]
fn no_app_is_started_or_told_of_a_client_before_the_person_lets_it_use_the_app() {
    let mut world = World::new("ungranted");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &mail(), "message.list", &json!({}));
    world.told(asker, Told::NoSuchAction);
    let new = world.client(program(9));
    let asker = world.call(new, &notes(), "note.list", &json!({}));
    assert_eq!(world.reaches(), []);
    world.person(Answer::Allowed);
    // It may use apps, and this one is none of them.
    world.told(asker, Told::NoSuchAction);
    assert_eq!(world.reaches(), []);
}

#[test]
fn an_update_of_the_app_that_sends_more_is_asked_about_before_the_app_is_started() {
    let mut world = World::new("update");
    let client = world.person_with(5, &[&notes()]);
    let mut updated = notes();
    updated.actions.sends_out = true;
    world.state.catalog = catalog(vec![updated.clone()]);
    world.calls.apps_changed(&mut world.state, world.now);
    let asker = world.call(client, &notes(), "note.list", &json!({}));
    assert_eq!(world.reaches(), []);
    let (card, asks) = world.card();
    assert!(matches!(asks, consent::Asks::Grant { .. }));
    world.answer(card, Answer::Allowed);
    let link = world.app_runs(&updated);
    let call = world.app_runs_call(link);
    world.app_ends(link, call, End::Value { value: json!([]) });
    assert_eq!(world.came_for(asker), [Came::Value(json!([]))]);
}

#[test]
fn a_change_runs_only_after_a_yes_to_the_words_the_app_gave() {
    let mut world = World::new("change");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    let (card, asks) = world.card();
    let consent::Asks::Change(change) = asks else { panic!("{asks:?}") };
    assert_eq!(change.does, words("Pin Plans").says);
    assert!(change.relaxes && change.managed.is_empty() && !change.lasting);
    assert_eq!(world.app_hears(link), [], "nothing before the yes");
    world.answer(card, Answer::Allowed);
    let said_yes_to = words("Pin Plans").digest();
    assert_eq!(world.app_hears(link), [ToApp::Run { call, said_yes_to, may_act: None }]);
    world.app_ends(link, call, End::Done { undo: Some("Pin".into()) });
    assert_eq!(world.came_for(asker), [Came::Done { undo: Some("Pin".into()) }]);
    world.is_at_rest();
}

#[test]
fn each_answer_that_is_no_yes_takes_the_call_back_from_the_app() {
    let answers = [
        (Answer::Refused, Told::Declined),
        (Answer::Closed, Told::Declined),
        (Answer::Never, Told::NotAllowed),
        (Answer::AskManager, Told::NotAllowed),
        (Answer::Unanswered, Told::NotAnswered),
        (Answer::Waited, Told::NotAnswered),
        (Answer::Away, Told::Away),
    ];
    for (at, (answer, told)) in answers.into_iter().enumerate() {
        let mut world = World::new(&format!("no-{at}"));
        let client = world.person_with(5, &[&notes()]);
        let asker = world.call(client, &notes(), PIN, &note("7"));
        let link = world.app_runs(&notes());
        let call = world.app_words(link, &words("Pin Plans"));
        world.person(answer);
        world.told(asker, told);
        assert_eq!(world.app_hears(link), [ToApp::Cancel { call }], "{answer:?}");
        world.is_at_rest();
    }
}

#[test]
fn a_card_is_answered_once() {
    let mut world = World::new("once");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    let (card, _) = world.card();
    world.answer(card, Answer::Refused);
    world.answer(card, Answer::Allowed);
    world.told(asker, Told::Declined);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
}

#[test]
fn words_that_changed_after_the_yes_are_asked_about_in_place_of_the_first() {
    let mut world = World::new("follows");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Allowed);
    world.app_hears(link);
    world.app_says(link, FromApp::Ready { call, shown: words("Pin Groceries") });
    let cards = world.cards();
    let [(card, _, true)] = cards[..] else { panic!("{cards:?}") };
    assert_eq!(world.app_hears(link), []);
    world.answer(card, Answer::Allowed);
    let said_yes_to = words("Pin Groceries").digest();
    assert_eq!(world.app_hears(link), [ToApp::Run { call, said_yes_to, may_act: None }]);
    world.app_ends(link, call, done());
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);
}

#[test]
fn after_three_new_cards_the_call_ends_as_one_that_changes() {
    let mut world = World::new("rounds");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("0"));
    for round in 1..=3 {
        world.person(Answer::Allowed);
        world.app_hears(link);
        world.app_says(link, FromApp::Ready { call, shown: words(&round.to_string()) });
    }
    world.person(Answer::Allowed);
    world.app_hears(link);
    world.app_says(link, FromApp::Ready { call, shown: words("4") });
    assert!(world.cards().is_empty());
    world.told(asker, Told::Changed);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
}

/// Two commands of a client's that need a card each. The person says yes
/// to the first, and the second has its card out when the app finds that
/// the words of the first are others.
fn changed_behind_another(name: &str) -> (World, Link, [Asker; 2], CallNumber) {
    let mut world = World::new(name);
    let client = world.person_with(5, &[&notes()]);
    let first = world.call(client, &notes(), PIN, &note("7"));
    let second = world.call(client, &notes(), PIN, &note("8"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Allowed);
    let heard = world.app_hears(link);
    let [ToApp::Run { .. }, ToApp::Call(Call { call: next, go: Go::Ask, .. })] = heard[..] else {
        panic!("{heard:?}")
    };
    world.app_says(link, FromApp::Ready { call: next, shown: words("Pin Bo") });
    world.app_says(link, FromApp::Ready { call, shown: words("Pin Groceries") });
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }], "it is asked about anew");
    (world, link, [first, second], next)
}

#[test]
fn words_that_changed_wait_for_the_card_that_went_out_since() {
    let (mut world, link, [first, _], next) = changed_behind_another("changed-turn");
    world.person(Answer::Allowed);
    let heard = world.app_hears(link);
    let [ToApp::Run { call: ran, .. }, ToApp::Call(Call { call, go: Go::Ask, .. })] = heard[..]
    else {
        panic!("{heard:?}")
    };
    assert_eq!(ran, next);
    world.app_says(link, FromApp::Ready { call, shown: words("Pin Groceries") });
    world.person(Answer::Allowed);
    let said_yes_to = words("Pin Groceries").digest();
    assert_eq!(world.app_hears(link), [ToApp::Run { call, said_yes_to, may_act: None }]);
    world.app_ends(link, call, done());
    assert_eq!(world.came_for(first), [Came::Done { undo: None }]);
}

#[test]
fn words_that_changed_are_not_asked_about_after_a_no_for_good_to_another_card() {
    let (mut world, _, [first, second], _) = changed_behind_another("changed-never");
    world.person(Answer::Never);
    world.told(second, Told::NotAllowed);
    world.told(first, Told::NotAllowed);
    assert_eq!(world.cards(), []);
}

#[test]
fn words_that_changed_are_not_asked_about_once_the_client_is_paused() {
    let mut world = World::new("changed-paused");
    let client = world.person_with(5, &[&notes(), &mail()]);
    let first = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Allowed);
    world.app_hears(link);
    for _ in 0..3 {
        world.call(client, &mail(), "draft.set-subject", &json!({"to": "Bo"}));
        let other = match world.calls.links.iter().find(|(_, app)| **app == mail().key) {
            Some((other, _)) => *other,
            None => world.app_runs(&mail()),
        };
        world.app_words(other, &words("Call the draft Bo"));
        world.person(Answer::Refused);
        world.app_hears(other);
    }
    world.app_says(link, FromApp::Ready { call, shown: words("Pin Groceries") });
    assert_eq!(world.cards(), []);
    assert!(matches!(world.came_for(first)[..], [Came::Told(Told::Paused(_))]));
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
}

#[test]
fn a_relaxed_answer_covers_no_words_that_changed_after_it() {
    let mut world = World::new("changed-relaxed");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Relaxed);
    world.app_hears(link);
    world.app_says(link, FromApp::Ready { call, shown: words("Pin Groceries") });
    let cards = world.cards();
    assert!(matches!(cards[..], [(_, _, true)]), "{cards:?}");
    assert_eq!(world.app_hears(link), []);
}

#[test]
fn a_new_card_nobody_answers_says_that_the_request_changed() {
    let mut world = World::new("changed");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Allowed);
    world.app_says(link, FromApp::Ready { call, shown: words("Pin Groceries") });
    world.person(Answer::Unanswered);
    world.told(asker, Told::Changed);
}

#[test]
fn a_relaxed_answer_lets_the_calls_that_waited_go_with_no_card() {
    let mut world = World::new("relaxed");
    let client = world.person_with(5, &[&notes()]);
    let first = world.call(client, &notes(), PIN, &note("7"));
    let second = world.call(client, &notes(), PIN, &note("8"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    assert_eq!(world.app_hears(link), [], "the second waits");
    world.person(Answer::Relaxed);
    let heard = world.app_hears(link);
    let [ToApp::Run { .. }, ToApp::Call(Call { call: next, go: Go::Run, .. })] = heard[..] else {
        panic!("{heard:?}")
    };
    world.app_ends(link, next, done());
    world.app_ends(link, call, done());
    assert_eq!(world.came_for(first), [Came::Done { undo: None }]);
    assert_eq!(world.came_for(second), [Came::Done { undo: None }]);
}

#[test]
fn the_card_after_thirty_changes_says_first_why_it_is_there_and_offers_no_lasting_yes() {
    let mut world = World::new("often");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    world.app_words(link, &words("Pin Plans"));
    let (card, asks) = world.card();
    let consent::Asks::Change(first) = asks else { panic!("{asks:?}") };
    assert!(first.relaxes && first.notes.is_empty() && !first.briefly);
    world.answer(card, Answer::Relaxed);
    let heard = world.app_hears(link);
    let [ToApp::Run { call, .. }] = heard[..] else { panic!("{heard:?}") };
    world.app_ends(link, call, done());
    for _ in 0..30 {
        world.call(client, &notes(), PIN, &note("7"));
        let call = world.app_runs_call(link);
        world.app_ends(link, call, done());
    }
    world.call(client, &notes(), PIN, &note("7"));
    world.app_words(link, &words("Pin Plans"));
    let (_, asks) = world.card();
    let consent::Asks::Change(often) = asks else { panic!("{asks:?}") };
    assert_eq!(often.notes.first(), Some(&consent::Note::Often { changes: 30 }));
    assert!(!often.relaxes);
}

#[test]
fn while_a_card_is_out_every_other_call_that_is_no_query_is_held_in_order() {
    let mut world = World::new("held");
    let one = world.person_with(5, &[&notes()]);
    let other = world.person_with(6, &[&notes()]);
    world.call(one, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Plans"));
    let show = |world: &mut World, client, id| world.call(client, &notes(), "note.show", &note(id));
    let held =
        [show(&mut world, other, "1"), show(&mut world, one, "2"), show(&mut world, other, "3")];
    assert_eq!(world.app_hears(link), [], "each of them could change what the card says");
    let query = world.call(other, &notes(), "note.list", &json!({}));
    let list = world.app_runs_call(link);
    world.app_ends(link, list, End::Value { value: json!([]) });
    assert_eq!(world.came_for(query), [Came::Value(json!([]))]);
    world.person(Answer::Refused);
    let heard = world.app_hears(link);
    assert_eq!(heard[0], ToApp::Cancel { call });
    let went: Vec<&Value> = heard[1..]
        .iter()
        .map(|message| match message {
            ToApp::Call(Call { arguments, go: Go::Run, .. }) => &arguments["note"],
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(went, ["1", "2", "3"]);
    for asker in held {
        assert_eq!(world.came_for(asker), []);
    }
}

#[test]
fn a_call_is_held_while_the_app_makes_the_words_too() {
    let mut world = World::new("held-words");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    assert_eq!(world.app_gets(link).go, Go::Ask);
    world.call(client, &notes(), "note.show", &note("8"));
    assert_eq!(world.app_hears(link), []);
}

#[test]
fn a_held_call_that_waits_too_long_hears_that_nobody_answered() {
    for (locked, told) in [(false, Told::NotAnswered), (true, Told::Away)] {
        let mut world = World::new(&format!("held-long-{locked}"));
        let client = world.person_with(5, &[&notes()]);
        world.call(client, &notes(), PIN, &note("7"));
        let link = world.app_runs(&notes());
        world.app_words(link, &words("Pin Plans"));
        let held = world.call(client, &notes(), "note.show", &note("8"));
        world.wait(5 * MINUTE - SECOND);
        world.state.locked = locked;
        assert_eq!(world.waits(held), 19);
        assert_eq!(world.came_for(held), []);
        world.wait(SECOND);
        world.told(held, told);
    }
}

#[test]
fn a_client_hears_every_quarter_of_a_minute_that_its_calls_wait_for_the_person() {
    let mut world = World::new("waits");
    let client = world.person_with(5, &[&notes()]);
    let asked = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    world.app_words(link, &words("Pin Plans"));
    let (card, _) = world.card();
    let held = world.call(client, &notes(), "note.show", &note("8"));
    world.wait(14 * SECOND);
    assert_eq!((world.waits(asked), world.waits(held)), (0, 0));
    world.wait(31 * SECOND);
    assert_eq!((world.waits(asked), world.waits(held)), (3, 3));
    world.answer(card, Answer::Allowed);
    // The app works on it, which is no wait for the person.
    world.wait(MINUTE);
    assert_eq!((world.waits(asked), world.waits(held)), (0, 0));
    assert!(world.calls.next_tick().is_none_or(|at| at > world.now.tick + 15 * SECOND));
}

#[test]
fn a_client_has_one_card_out_and_the_next_asks_again_what_it_needs() {
    let mut world = World::new("turns");
    let client = world.client(typing(5));
    let first = world.wants(client, Wants::Access { words: "notes".into() });
    let second = world.wants(client, Wants::Access { words: "mail".into() });
    world.person(Answer::Allowed);
    // Whether it may use apps is not asked twice.
    let (card, asks) = world.card();
    assert!(matches!(asks, consent::Asks::Grant { .. }));
    world.answer(card, Answer::Allowed);
    assert_eq!(world.came_for(first), [Came::Has(notes().key)]);
    world.person(Answer::Allowed);
    assert_eq!(world.came_for(second), [Came::Has(mail().key)]);
}

#[test]
fn cards_of_two_clients_about_two_apps_are_out_at_once() {
    let mut world = World::new("two-clients");
    let one = world.person_with(5, &[&notes()]);
    let other = world.person_with(6, &[&mail()]);
    world.call(one, &notes(), PIN, &note("7"));
    let first = world.app_runs(&notes());
    world.app_words(first, &words("Pin Plans"));
    world.call(other, &mail(), "draft.set-subject", &json!({"to": "Bo"}));
    let second = world.app_runs(&mail());
    world.app_words(second, &words("Call the draft Bo"));
    assert_eq!(world.cards().len(), 2);
}

#[test]
fn a_no_for_good_is_heard_with_no_card_and_no_app() {
    let mut world = World::new("never");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    world.app_words(link, &words("Pin Plans"));
    world.person(Answer::Never);
    world.app_hears(link);
    let asker = world.call(client, &notes(), PIN, &note("8"));
    world.told(asker, Told::NotAllowed);
    assert_eq!(world.app_hears(link), []);
}

#[test]
fn whoever_asks_for_an_app_hears_the_same_for_every_no() {
    for (at, answer) in
        [Answer::Refused, Answer::Never, Answer::Unanswered, Answer::Away].into_iter().enumerate()
    {
        let mut world = World::new(&format!("access-no-{at}"));
        let client = world.person_with(5, &[&notes()]);
        let asker = world.wants(client, Wants::Access { words: "mail".into() });
        world.person(answer);
        world.told(asker, Told::Declined);
    }
}

#[test]
fn a_manager_s_yes_is_looked_for_once_a_minute_and_brings_the_first_card_back() {
    let mut world = World::new("manager");
    let client = world.client(typing(5));
    let asks = |world: &mut World| {
        world.state.grants.ruled(Rule::Ask, world.now);
        world.wants(client, Wants::Access { words: "notes".into() })
    };
    let looked = |world: &mut World| {
        world.take(|does| match does {
            Does::AskRule { serial, client } => Some((*serial, client.clone())),
            _ => None,
        })
    };
    let first = asks(&mut world);
    let (card, shows, _) = world.cards().pop().unwrap();
    world.answer(card, Answer::AskManager);
    world.told(first, Told::Declined);
    assert_eq!(looked(&mut world), []);

    let next = asks(&mut world);
    world.told(next, Told::Declined);
    let [(serial, name)] = &looked(&mut world)[..] else { panic!("nobody looked") };
    assert_eq!(*name, shows.name, "as the ask the manager sees names it");
    let next = asks(&mut world);
    world.told(next, Told::Declined);
    assert_eq!(looked(&mut world), [], "it is being looked for");
    world.calls.rule(&mut world.state, *serial, Rule::Ask, world.now);
    let next = asks(&mut world);
    world.told(next, Told::Declined);
    assert_eq!(looked(&mut world), [], "no manager answered yet");

    world.wait(MINUTE);
    let next = asks(&mut world);
    world.told(next, Told::Declined);
    let [(serial, _)] = &looked(&mut world)[..] else { panic!("nobody looked again") };
    world.calls.rule(&mut world.state, *serial, Rule::Allowed, world.now);
    asks(&mut world);
    let (_, card) = world.card();
    assert_eq!(card, consent::Asks::Use { rule: consent::Rule::Allowed }, "the person decides");
}

#[test]
fn a_manager_is_asked_about_a_client_by_its_name_and_what_tells_it_from_others() {
    let name = |who: &Named| card::managers_name(who);
    let assistant = "org.example.assistant";
    for (who, asked) in [
        (declared(), "Assistant (org.example.assistant)"),
        (plugin("search", 1), "search in Assistant (org.example.assistant)"),
        (program(1), "Terminal's client (org.dukovo.terminal)"),
        (typing(5), "What you type in Terminal window 1 (org.dukovo.terminal)"),
        (remote(1), "A client over SSH (remote)"),
        // An app that calls itself as another does.
        (
            Named { name: "Mail (org.example.mail)".into(), ..declared() },
            "Mail (org.example.mail) (org.example.assistant)",
        ),
        (Named { name: "a\nb\u{7}".into(), ..declared() }, "a b\\u{7} (org.example.assistant)"),
    ] {
        assert_eq!(name(&who).unwrap(), asked);
    }
    // What authd takes: 200 bytes, of which the ID is always whole.
    let long = name(&Named { name: "é".repeat(500), ..declared() }).unwrap();
    assert!(long.len() <= 200 && long.ends_with(&format!("… ({assistant})")), "{long}");
    let id = |length: usize| AppKey { id: "i".repeat(length), key: "K".into() };
    let of = |length| Named { identity: Identity::App(id(length)), ..declared() };
    assert_eq!(name(&of(150)).unwrap(), format!("Assistant ({})", "i".repeat(150)));
    assert_eq!(name(&of(180)), None, "no yes is looked up by a part of an ID");
}

#[test]
fn a_client_whose_older_grant_of_a_refused_app_goes_is_told_that_its_apps_changed() {
    let mut world = World::new("refused-app");
    let clients = [1, 2].map(|process| {
        world.wait(HOUR);
        world.client_with(program(process), &[&notes()])
    });
    let mut update = notes();
    update.actions.sends_out = true;
    world.state.catalog = catalog(vec![update]);
    world.call(clients[0], &notes(), "note.list", &json!({}));
    world.person(Answer::Never);
    world.state.happened.clear();
    let asker = world.call(clients[1], &notes(), "note.list", &json!({}));
    world.told(asker, Told::NotAllowed);
    assert!(world.state.happened.contains(&Happened::Apps(clients[1])));
}

#[test]
fn the_next_card_names_the_actions_that_an_update_added() {
    let mut world = World::new("added");
    let client = world.person_with(5, &[&notes()]);
    let mut update = notes();
    update.actions.list.extend(
        board()
            .actions
            .list
            .into_iter()
            .filter(|one| ["note.export", "note.purge"].contains(&one.id.0.as_str())),
    );
    world.state.catalog = catalog(vec![update]);
    let added = consent::Note::Offers { app: "Notes".into(), added: vec!["note.export".into()] };
    world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    for notes_ in [vec![added], vec![]] {
        world.app_words(link, &words("Pin Plans"));
        let (card, asks) = world.card();
        let consent::Asks::Change(change) = asks else { panic!("{asks:?}") };
        assert_eq!(change.notes, notes_);
        world.answer(card, Answer::Allowed);
        world.app_hears(link);
        world.call(client, &notes(), PIN, &note("7"));
    }
}

#[test]
fn every_item_of_a_card_is_looked_up_also_when_clients_changed_more_than_is_remembered() {
    let mut world = World::new("many-items");
    let touched = |id: usize, before: &str| Touched {
        kind: "note-id".into(),
        id: id.to_string(),
        before: Some(before.into()),
        after: Some("Scratch".into()),
        changed: true,
    };
    let mut writes = |targets: Vec<Touched>| {
        let what = What::Call {
            action: PIN.into(),
            arguments: vec![],
            targets,
            answer: None,
            end: Ended::Gave,
            said: Said::AtEnd,
        };
        let by =
            By::Client { name: "A client".into(), owner: program(1).owner, key: String::new() };
        let app = InApp { key: notes().key, name: "Notes".into() };
        world.state.log.write(Record { at: NOW.wall, by, app: Some(app), what }).unwrap();
    };
    writes((1000..26_000).map(|id| touched(id, "Scratch")).collect());
    writes((26_000..51_000).map(|id| touched(id, "Scratch")).collect());
    writes((0..100).map(|id| touched(id, "Tax")).collect());
    let shown = |count: usize| {
        let items: Vec<Value> = (0..count)
            .map(|id| json!({"kind": "note-id", "id": id.to_string(), "name": "Scratch"}))
            .collect();
        let says = json!([{"words": "Erase them"}]);
        serde_json::from_value::<Shown>(json!({"says": says, "items": items})).unwrap()
    };
    let notes_ = |shown: &Shown| card::notes(&world.state.log, &notes().key, &[], shown, NOW);
    assert_eq!(notes_(&shown(20)).unwrap().len(), 20);
    assert!(notes_(&shown(129)).is_err(), "more than a person reads");
}

#[test]
fn the_rule_of_the_account_is_asked_for_once_and_waited_for() {
    let mut world = World::new("rule");
    let client = world.client(typing(5));
    world.now = world.now.after(2 * MINUTE);
    let first = world.wants(client, Wants::Access { words: "notes".into() });
    let second = world.wants(client, Wants::Access { words: "mail".into() });
    let serials = world.take(|does| match does {
        Does::AskRule { serial, .. } => Some(*serial),
        _ => None,
    });
    let [serial] = serials[..] else { panic!("{serials:?}") };
    let (calls, state, now) = (&mut world.calls, &mut world.state, world.now);
    calls.rule(state, serial + 1, Rule::Allowed, now);
    assert!(world.cards().is_empty(), "that answers another question");
    let (calls, state) = (&mut world.calls, &mut world.state);
    calls.rule(state, serial, Rule::Never, now);
    let (card, asks) = world.card();
    assert_eq!(asks, consent::Asks::Use { rule: consent::Rule::Never });
    world.answer(card, Answer::Closed);
    world.told(first, Told::Declined);
    world.told(second, Told::Declined);
}

#[test]
fn nobody_who_says_the_rule_is_an_app_that_is_not_there_now() {
    let mut world = World::new("no-rule");
    let client = world.client(typing(5));
    world.now = world.now.after(2 * MINUTE);
    let asker = world.wants(client, Wants::Access { words: "notes".into() });
    world.wait(10 * SECOND);
    world.told(asker, Told::NotNow);
    world.is_at_rest();
}

#[test]
fn a_card_the_window_server_forgot_counts_as_one_nobody_answered() {
    let mut world = World::new("forgotten");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    world.app_words(link, &words("Pin Plans"));
    let (card, _) = world.card();
    world.calls.shown(&mut world.state, card, world.now);
    world.wait(9 * MINUTE);
    assert_eq!(world.withdrawn(), [card]);
    assert!(world.waits(asker) > 0);
    world.told(asker, Told::NotAnswered);
    world.is_at_rest();
}

#[test]
fn a_card_its_client_takes_back_counts_as_unanswered_once_it_could_be_answered() {
    let sees = |name: &str, time| {
        let mut world = World::new(name);
        let client = world.person_with(5, &[&notes()]);
        let mut link = None;
        for _ in 0..3 {
            let asker = world.call(client, &notes(), PIN, &note("7"));
            let link = *link.get_or_insert_with(|| world.app_runs(&notes()));
            world.app_words(link, &words("Pin Plans"));
            let card = world.card_shows(time);
            world.cancel(asker, client);
            assert_eq!(world.withdrawn(), [card]);
            assert_eq!(world.app_hears(link).len(), 1);
        }
        let asker = world.call(client, &notes(), PIN, &note("7"));
        (world, asker)
    };
    let (mut world, asker) = sees("back-late", 3 * SECOND);
    world.told(asker, Told::Paused(MINUTE));
    let (mut world, asker) = sees("back-soon", 2 * SECOND);
    assert_eq!(world.came_for(asker), []);
}

#[test]
fn a_card_its_app_takes_back_counts_as_one_its_client_does() {
    let mut world = World::new("back-app");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let mut call = world.app_words(link, &words("Pin Plans"));
    for _ in 0..3 {
        world.card_shows(3 * SECOND);
        world.app_ends(link, call, End::NotNow);
        let asker = world.call(client, &notes(), PIN, &note("7"));
        match world.app_hears(link).pop() {
            Some(ToApp::Call(next)) => call = next.call,
            _ => return world.told(asker, Told::Paused(MINUTE)),
        }
        world.app_says(link, FromApp::Ready { call, shown: words("Pin Plans") });
    }
    panic!("it is not paused");
}

#[test]
fn a_card_that_went_with_the_lock_or_by_the_person_s_own_act_counts_for_nothing() {
    let mut world = World::new("back-person");
    let client = world.person_with(5, &[&notes(), &board()]);
    let mut link = None;
    for turn in 0..3 {
        let asker = world.call(client, &notes(), PIN, &note("7"));
        let link = *link.get_or_insert_with(|| world.app_runs(&notes()));
        world.app_words(link, &words("Pin Plans"));
        world.card_shows(MINUTE);
        if turn == 0 {
            world.locks(true);
            world.cancel(asker, client);
            world.locks(false);
        } else {
            let (state, app) = (&mut world.state, notes().key);
            world.calls.taken_back(state, client, Some(&app), Canceler::Person, world.now);
        }
        world.app_hears(link);
    }
    let asker = world.call(client, &notes(), PIN, &note("7"));
    assert_eq!(world.came_for(asker), []);
}

#[test]
fn a_card_with_more_than_fits_is_not_shown_cut() {
    let mut world = World::new("long");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words(&"x".repeat(consent::VALUE_MOST + 1)));
    assert!(world.cards().is_empty());
    let why = "The person cannot be asked about this: a sentence is too long.";
    world.told(asker, Told::Arguments(why.into()));
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
    let asker = world.call(client, &notes(), PIN, &note("7"));
    world.app_words(link, &words(" "));
    let why = "The person cannot be asked about this: a sentence is empty.";
    world.told(asker, Told::Arguments(why.into()));
}

#[test]
fn a_card_says_when_a_client_gave_an_item_its_name() {
    let mut world = World::new("renamed");
    let client = world.person_with(5, &[&notes()]);
    world.call(client, &notes(), PIN, &note("7"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Rename Tax"));
    world.person(Answer::Allowed);
    world.app_hears(link);
    let renamed = Touched {
        kind: "note-id".into(),
        id: "7".into(),
        before: Some("Tax".into()),
        after: Some("Scratch".into()),
        changed: true,
    };
    world.app_says(link, FromApp::Ended { call, end: done(), touched: vec![renamed] });
    world.wait(MINUTE);
    world.call(client, &notes(), "note.erase", &note("7"));
    let shown: Shown = serde_json::from_value(json!({
        "says": [{"words": "Erase "}, {"name": "Scratch"}],
        "items": [{"kind": "note-id", "id": "7", "name": "Scratch"}],
    }))
    .unwrap();
    world.app_words(link, &shown);
    let (_, asks) = world.card();
    let consent::Asks::Change(change) = asks else { panic!("{asks:?}") };
    let client = "What you type in Terminal window 1".to_owned();
    let renamed = consent::Note::Renamed {
        client: client.clone(),
        item: "Scratch".into(),
        was: "Tax".into(),
        ago: 60,
    };
    let changed = consent::Note::Changed { client, item: "Scratch".into(), ago: 60 };
    assert_eq!(change.notes, [changed, renamed]);
    assert!(change.lasting && !change.relaxes);
}

#[test]
fn a_command_someone_else_set_shows_a_card_with_no_yes() {
    let managed = |why: &str| End::Managed {
        why: "It is set.".into(),
        managed: why.into(),
        shown: words("Pin Plans"),
    };
    // An app that gives no reason must not get a card that offers a yes.
    for (at, why) in ["Set by your school", " "].into_iter().enumerate() {
        let mut world = World::new(&format!("managed-{at}"));
        let client = world.person_with(5, &[&notes()]);
        let asker = world.call(client, &notes(), PIN, &note("7"));
        let link = world.app_runs(&notes());
        let call = world.app_gets(link).call;
        world.app_ends(link, call, managed(why));
        let (card, asks) = world.card();
        let consent::Asks::Change(change) = asks else { panic!("{asks:?}") };
        assert!(!change.managed.trim().is_empty());
        world.answer(card, Answer::Allowed);
        world.told(asker, Told::Declined);
        assert_eq!(world.app_hears(link), []);
        world.is_at_rest();
    }
}

#[test]
fn only_a_listed_command_of_the_system_is_said_to_be_set_by_someone_else_at_once() {
    for (sealed, listed) in [(true, true), (true, false), (false, true)] {
        let mut world = World::new(&format!("listed-{sealed}-{listed}"));
        let mut app = notes();
        if sealed {
            app.from = crate::catalog::From::Sealed;
        }
        world.state.catalog = catalog(vec![app.clone()]);
        if listed {
            world.calls.knows_managed([(app.key.id.clone(), "note.show".into())]);
        }
        let client = world.person_with(5, &[&app]);
        let asker = world.call(client, &app, "note.show", &note("7"));
        let link = world.app_runs(&app);
        let call = world.app_runs_call(link);
        let shown = words("Show Plans");
        let end = End::Managed { why: "Set.".into(), managed: "Set by Ann".into(), shown };
        world.app_ends(link, call, end);
        if sealed && listed {
            world.told(asker, Told::SomeoneElseSetThis);
        } else {
            world.person(Answer::Closed);
            world.told(asker, Told::Declined);
        }
    }
}

/// The board, a client that read from it, and the prompt with a note that
/// the client asks for next, which could be what it read.
fn prompted(name: &str) -> (World, Link, Asker) {
    let mut world = World::new(name);
    let mut app = board();
    app.actions.sends_out = true;
    world.state.catalog = catalog(vec![app.clone()]);
    let client = world.person_with(5, &[&app]);
    let ask = |world: &mut World, note: &str| {
        let arguments = json!({ "note": note }).as_object().unwrap().clone();
        let prompt = ActionId("note.sum-up".into());
        world.wants(client, Wants::Prompt { app: app.key.clone(), prompt, arguments })
    };
    let first = ask(&mut world, "a");
    let link = world.app_runs(&app);
    world.app_answers_prompt(link);
    assert_eq!(world.came_for(first), [Came::Prompted(sum_up())]);
    let second = ask(&mut world, "b");
    (world, link, second)
}

fn sum_up() -> Vec<dukui_actions_protocol::Message> {
    vec![dukui_actions_protocol::Message::Text { assistant: false, text: "Sum it up.".into() }]
}

impl World {
    /// The app gets a prompt and answers it.
    #[track_caller]
    fn app_answers_prompt(&mut self, link: Link) {
        let heard = self.app_hears(link);
        let [ToApp::Prompt { ask, .. }] = heard[..] else { panic!("{heard:?}") };
        self.app_says(link, FromApp::Prompted { ask, messages: Ok(sum_up()) });
    }
}

#[test]
fn a_yes_to_a_prompt_whose_app_ended_waits_for_the_app_to_be_there_again() {
    let (mut world, link, asker) = prompted("prompt-ended");
    let (card, _) = world.card();
    world.calls.app_gone(&mut world.state, link, world.now);
    assert_eq!(world.withdrawn(), [], "the card says nothing of the app's own");
    world.answer(card, Answer::Allowed);
    let link = world.app_runs(&board());
    world.app_answers_prompt(link);
    assert_eq!(world.came_for(asker), [Came::Prompted(sum_up())]);
    assert!(world.cards().is_empty(), "the person said yes to it once");
    world.is_at_rest();
}

#[test]
fn a_yes_to_a_prompt_whose_app_does_not_come_is_told_so() {
    // The app starts again for another call, and has not said hello.
    let (mut world, link, asker) = prompted("prompt-greets");
    let (card, _) = world.card();
    world.calls.app_gone(&mut world.state, link, world.now);
    let other = world.person_with(6, &[&board()]);
    world.call(other, &board(), "note.list", &json!({}));
    let link = world.app_is_reached(&board());
    world.answer(card, Answer::Allowed);
    assert_eq!(world.app_hears(link), []);
    world.wait(10 * SECOND);
    world.told(asker, Told::NotNow);
    // It is left alone for a while.
    let (mut world, link, asker) = prompted("prompt-rests");
    let (card, _) = world.card();
    let hello = FromApp::Hello {
        version: VERSION,
        windows: Vec::new(),
        documents: Vec::new(),
        marks: Vec::new(),
    };
    world.app_says(link, hello);
    assert!(world.is_left(link), "it said hello twice");
    world.answer(card, Answer::Allowed);
    world.told(asker, Told::NotNow);
    world.is_at_rest();
}

#[test]
fn a_prompt_that_carries_data_shows_its_title_and_arguments() {
    let (mut world, link, second) = prompted("prompt");
    let (card, asks) = world.card();
    let consent::Asks::Read(read) = asks else { panic!("{asks:?}") };
    assert_eq!((read.lines[0].label.as_str(), read.lines[0].value.as_str()), ("note", "b"));
    assert_eq!(world.app_hears(link), []);
    world.answer(card, Answer::Refused);
    world.told(second, Told::Declined);
}

#[test]
fn an_app_that_went_while_its_card_shows_is_offered_no_more() {
    let mut world = World::new("offered");
    let client = world.person_with(5, &[&mail()]);
    let asker = world.wants(client, Wants::Access { words: "notes".into() });
    let (card, _) = world.card();
    world.state.catalog = catalog(vec![mail()]);
    world.calls.apps_changed(&mut world.state, world.now);
    assert_eq!(world.withdrawn(), [card]);
    let (card, asks) = world.card();
    assert!(matches!(asks, consent::Asks::NoMatch { .. }));
    world.answer(card, Answer::Closed);
    world.told(asker, Told::Declined);
}

#[test]
fn a_client_the_person_refused_three_times_is_paused_before_a_card() {
    let mut world = World::new("paused");
    let client = world.person_with(5, &[&notes()]);
    let link = {
        world.call(client, &notes(), PIN, &note("1"));
        let link = world.app_runs(&notes());
        world.app_words(link, &words("Pin Plans"));
        world.person(Answer::Refused);
        world.app_hears(link);
        link
    };
    for _ in 0..2 {
        world.call(client, &notes(), PIN, &note("1"));
        world.app_words(link, &words("Pin Plans"));
        world.person(Answer::Refused);
        world.app_hears(link);
    }
    let asker = world.call(client, &notes(), PIN, &note("1"));
    world.told(asker, Told::Paused(MINUTE));
    assert_eq!(world.app_hears(link), []);
}
