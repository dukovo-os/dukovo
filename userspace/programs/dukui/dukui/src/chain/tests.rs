// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of chains and their marks.

#[cfg(feature = "testing")]
use super::WorkOf;
use super::{
    Chain, MOST_ALIKE, MOST_ASKED, MOST_NAMED, Mark, Refusal, SavedMark, Terms, add_mark, age_now,
    window_marks,
};
use dukui_actions_protocol::By;

use crate::command::uses;
use crate::ids::ModelId;
use crate::key::ModelKey;
use crate::{Attributes, Commands, DateTime, Origin};

const SEND: Attributes = Attributes::new().uses(&[uses::MAIL_SEND]);
const PLAIN: Attributes = Attributes::new();

/// A command of an ID and attributes, which says nothing of its arguments.
#[derive(Clone, Debug, PartialEq)]
struct Do(&'static str, Attributes);

impl Commands for Do {
    fn id(&self) -> &'static str {
        self.0
    }

    fn attributes(&self) -> Attributes {
        self.1
    }
}

/// The one mark a client's `chain` leaves.
fn mark_of(chain: &Chain, command: &'static str, at: DateTime) -> Mark {
    let mut marks = chain.leaves(command, at);
    assert_eq!(marks.len(), 1);
    marks.remove(0)
}

#[test]
fn a_client_reaches_only_what_its_first_command_declared() {
    let declared = Chain::new(Origin::client("Terminal"), "mail.send", &SEND);
    assert_eq!(declared.refusal(&Terms::of_attributes(&SEND)), None);
    let undeclared = Chain::new(Origin::client("Terminal"), "mail.set-subject", &Attributes::new());
    assert_eq!(
        undeclared.refusal(&Terms::of_attributes(&SEND)),
        Some(Refusal::Undeclared(uses::MAIL_SEND))
    );
    assert_eq!(
        undeclared.refusal(&Terms::of_attributes(&Attributes::new().not_scriptable())),
        Some(Refusal::NotScriptable)
    );
    let person = Chain::new(Origin::Person, "mail.set-subject", &Attributes::new());
    assert_eq!(person.refusal(&Terms::of_attributes(&SEND.not_scriptable())), None);
}

#[test]
fn a_mark_holds_other_chains_until_allowed() {
    let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
    let later = Chain::of_app("timer");
    let mut mark = mark_of(&client, "outbox.add", "2026-12-12T11:00:00Z".parse().unwrap());
    assert!(mark.holds(uses::MAIL_SEND, &later));
    assert!(!mark.holds(uses::MAIL_SEND, &client), "a chain is never held by its own mark");
    mark.allow(uses::MAIL_SEND);
    assert!(!mark.holds(uses::MAIL_SEND, &later));
    assert!(mark.holds(uses::SHARE, &later));
}

#[test]
fn a_chain_s_change_is_marked_once_and_never_replaced() {
    let at = |text: &str| text.parse().unwrap();
    let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
    let mut marks = Vec::new();
    add_mark(&mut marks, mark_of(&client, "outbox.add", at("2026-12-12T11:00:00Z")));
    add_mark(&mut marks, mark_of(&client, "outbox.add", at("2026-12-12T12:00:00Z")));
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].at.to_string(), "2026-12-12T11:00:00Z");
    // The same client's next call is a chain of its own: its own mark.
    let next = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
    add_mark(&mut marks, mark_of(&next, "outbox.add", at("2026-12-12T13:00:00Z")));
    assert_eq!(marks.len(), 2);
}

#[test]
fn a_change_after_an_allowing_is_marked_anew() {
    let at = |text: &str| text.parse().unwrap();
    let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
    let later = Chain::of_app("timer");
    let mut marks = Vec::new();
    add_mark(&mut marks, mark_of(&client, "outbox.add", at("2026-12-12T11:00:00Z")));
    marks[0].allow(uses::MAIL_SEND);
    add_mark(&mut marks, mark_of(&client, "outbox.add", at("2026-12-12T12:00:00Z")));
    assert_eq!(marks.len(), 2);
    assert!(marks.iter().any(|mark| mark.holds(uses::MAIL_SEND, &later)));
}

#[test]
fn the_marks_of_one_command_said_over_and_over_are_a_few() {
    let mut marks = Vec::new();
    for minute in 0..40 {
        let at = format!("2026-12-12T11:{minute:02}:00Z").parse().unwrap();
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
        add_mark(&mut marks, mark_of(&client, "outbox.add", at));
    }
    assert_eq!(marks.len(), MOST_ALIKE);
    assert_eq!(marks[0].at.to_string(), "2026-12-12T11:00:00Z");
    assert_eq!(marks[MOST_ALIKE - 1].at.to_string(), "2026-12-12T11:39:00Z");
    let other = Chain::new(Origin::client("Editor"), "outbox.add", &Attributes::new());
    add_mark(&mut marks, mark_of(&other, "outbox.add", DateTime::UNIX_EPOCH));
    assert_eq!(marks.len(), MOST_ALIKE + 1, "another client's is its own");
}

#[test]
fn a_chain_set_going_apart_carries_the_mark_of_the_one_that_set_it_going() {
    let at = DateTime::UNIX_EPOCH;
    let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
    let apart = client.apart(&Do("outbox.flush", SEND), "outbox.add", at);
    assert_eq!(*apart.origin(), Origin::App);
    assert!(apart.may_meet_marks() && apart.leaves_marks());
    let carried = apart.carried();
    assert!(carried[0].holds(uses::MAIL_SEND, &apart), "whatever its own command declares");
    let left = mark_of(&apart, "outbox.flush", at);
    assert_eq!((&*left.first, &*left.command), ("outbox.add", "outbox.flush"));
    let further = apart.apart(&Do("outbox.again", SEND), "outbox.flush", at);
    assert_eq!(further.carried(), [left]);

    let person = Chain::new(Origin::Person, "outbox.add", &Attributes::new());
    let apart = person.apart(&Do("outbox.flush", SEND), "outbox.add", at);
    assert!(!apart.may_meet_marks() && !apart.leaves_marks());
}

#[test]
fn a_chain_set_going_apart_has_met_what_the_one_before_it_had() {
    let (read, named, own) = (ModelId::new(), ModelId::new(), ModelId::new());
    let timer = Chain::of_app("tick");
    timer.note_model(read);
    timer.name_key(named, ModelKey::of_item(3_u64));
    let apart = timer.apart(&Do("send", SEND), "tick", DateTime::UNIX_EPOCH);
    apart.note_model(own);
    let met = apart.met();
    assert_eq!(met.keys, [(named, ModelKey::of_item(3_u64))], "it named a key, and no others");
    assert_eq!(met.models, [own]);
}

/// A command that has no arguments.
#[derive(Clone, Debug, PartialEq)]
struct Try;

impl Commands for Try {
    fn id(&self) -> &'static str {
        "outbox.try"
    }

    fn attributes(&self) -> Attributes {
        SEND
    }

    fn has_args(&self) -> bool {
        false
    }
}

#[test]
fn a_command_with_no_arguments_takes_nothing_along_but_a_client_s_mark() {
    let timer = Chain::of_app("tick");
    timer.note_model(ModelId::new());
    timer.name_key(ModelId::new(), ModelKey::of_item(3_u64));
    let apart = timer.apart(&Try, "tick", DateTime::UNIX_EPOCH);
    assert!(!apart.may_meet_marks());
    let client = Chain::new(Origin::client("Terminal"), "outbox.add", &PLAIN);
    let apart = client.apart(&Try, "outbox.add", DateTime::UNIX_EPOCH);
    assert_eq!(apart.carried().len(), 1);
    let further = apart.apart(&Try, "outbox.try", DateTime::UNIX_EPOCH);
    assert_eq!(further.carried().len(), 1);
}

#[test]
fn a_chain_held_to_more_answers_than_are_told_apart_is_held_to_none() {
    let destructive = PLAIN.destructive();
    let asks = Terms::of_attributes(&destructive);
    let mut held = Chain::of_app("tick");
    for call in 0..=MOST_ASKED {
        // Each call's first command declares something else.
        let first = uses::SENDING.into_iter().chain(uses::ALWAYS_ASKED).nth(call).unwrap();
        let first = destructive.uses(Vec::leak(vec![first]));
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", &first);
        let apart = client.apart(&Do("tick", PLAIN), "outbox.add", DateTime::UNIX_EPOCH);
        held = held.joined(&apart);
        assert!(held.covers(&apart));
        assert_eq!(held.refusal(&asks).is_some(), call == MOST_ASKED, "call {call}");
    }
}

#[test]
fn a_mark_that_stands_for_another_allows_no_more_than_that_did() {
    let later = Chain::of_app("tick");
    let mut marks = Vec::new();
    for call in 0..=MOST_ALIKE {
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", &PLAIN);
        let mut mark = mark_of(&client, "outbox.add", DateTime::UNIX_EPOCH);
        // The last is a copy of one that the person allowed.
        if call == MOST_ALIKE {
            mark.allow(uses::MAIL_SEND);
        }
        add_mark(&mut marks, mark);
    }
    assert_eq!(marks.len(), MOST_ALIKE);
    assert!(marks.iter().all(|mark| mark.holds(uses::MAIL_SEND, &later)));
}

#[test]
fn keys_named_without_end_stand_for_their_model() {
    let model = ModelId::new();
    let timer = Chain::of_app("tick");
    for key in 0..=MOST_NAMED as u64 {
        timer.name_key(model, ModelKey::of_item(key));
    }
    let met = timer.met();
    assert_eq!((met.models, met.keys.len()), (vec![model], 0));
}

#[test]
fn a_joined_chain_meets_what_both_met() {
    let (first, second) = (ModelId::new(), ModelId::new());
    let (one, two) = (Chain::of_app("tick"), Chain::of_app("tick"));
    one.note_model(first);
    assert!(one.covers(&two) && !two.covers(&one));
    two.note_model(second);
    let joined = one.joined(&two);
    #[cfg(feature = "testing")]
    {
        joined.note_use(WorkOf::command("mail.send", &SEND), uses::MAIL_SEND);
        assert!(joined.seen().faults.is_empty(), "no script can begin the timer's chain");
    }
    assert!(joined.covers(&one) && joined.covers(&two));
    let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
    let apart = client.apart(&Do("tick", PLAIN), "outbox.add", DateTime::UNIX_EPOCH);
    assert!(!joined.covers(&apart) && joined.joined(&apart).covers(&apart));
}

#[test]
fn a_chain_held_for_a_client_that_calls_again_and_again_stops_growing() {
    let mut held = Chain::of_app("tick");
    for call in 0..3 * MOST_ALIKE {
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
        let apart = client.apart(&Do("tick", PLAIN), "outbox.add", DateTime::UNIX_EPOCH);
        assert_eq!(held.covers(&apart), call >= MOST_ALIKE, "call {call}");
        held = held.joined(&apart);
        assert!(held.covers(&apart));
    }
    assert_eq!(held.carried().len(), MOST_ALIKE);
}

#[test]
fn a_chain_met_what_the_oldest_one_before_it_did() {
    let model = ModelId::new();
    let timer = Chain::of_app("tick");
    timer.note_model(model);
    let removed = age_now();
    let later = Chain::of_app("tick");
    assert!(timer.met().began_before(removed));
    assert!(!later.met().began_before(removed), "the key was gone before it began");
    let apart = timer.apart(&Do("send", SEND), "tick", DateTime::UNIX_EPOCH);
    assert!(apart.met().began_before(removed), "it may hold what the timer read");
    assert!(!later.covers(&apart) && later.joined(&apart).met().began_before(removed));
}

#[test]
fn a_mark_that_comes_back_is_alike_whatever_order_its_uses_had() {
    const ONE: Attributes = Attributes::new().uses(&[uses::MAIL_SEND, uses::NETWORK_OUTBOUND]);
    const OTHER: Attributes = Attributes::new().uses(&[uses::NETWORK_OUTBOUND, uses::MAIL_SEND]);
    let mut marks = Vec::new();
    for minute in 0..3 * MOST_ALIKE {
        let first = if minute % 2 == 0 { &ONE } else { &OTHER };
        let at = format!("2026-12-12T11:{minute:02}:00Z").parse().unwrap();
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", first);
        // Every other one is of an earlier run.
        let mark = mark_of(&client, "outbox.add", at);
        let mark = if minute % 3 == 0 { SavedMark::of(&mark, None).into_mark().1 } else { mark };
        add_mark(&mut marks, mark);
    }
    assert_eq!(marks.len(), MOST_ALIKE);
}

#[test]
fn each_call_of_an_earlier_run_keeps_its_mark_and_its_place() {
    let mut marks = Vec::new();
    for minute in 0..MOST_ALIKE {
        let at = format!("2026-12-12T11:{minute:02}:00Z").parse().unwrap();
        let client = Chain::new(Origin::client("Terminal"), "outbox.add", &Attributes::new());
        add_mark(&mut marks, mark_of(&client, "outbox.add", at));
    }
    let saved: Vec<SavedMark> = marks.iter().map(|mark| SavedMark::of(mark, None)).collect();
    let back = window_marks(saved.clone());
    let instants = |marks: &[Mark]| marks.iter().map(|mark| mark.at).collect::<Vec<_>>();
    assert_eq!(instants(&back), instants(&marks));
    // The next run says the same of them again.
    let again: Vec<SavedMark> = back.iter().map(|mark| SavedMark::of(mark, None)).collect();
    assert_eq!(again, saved);
    // One mark stands for all that other programs changed.
    let foreign = |minute| {
        let at = format!("2026-12-12T12:{minute:02}:00Z").parse().unwrap();
        SavedMark::of_another_program("outbox", Some(at))
    };
    assert_eq!(window_marks((0..4).map(foreign).collect()).len(), 1);
}

#[test]
fn a_mark_that_joined_chains_carry_has_one_number() {
    let client = Chain::new(Origin::client("Terminal"), "outbox.add", &PLAIN);
    let apart = |id| client.apart(&Do(id, SEND), "outbox.add", DateTime::UNIX_EPOCH);
    let (one, other) = (apart("tick"), Chain::of_app("tock"));
    let joined = one.joined(&other);
    let numbers = |chain: &Chain| -> Vec<Option<u64>> {
        chain.carried_numbered().iter().map(Mark::known_by).collect()
    };
    assert_eq!(numbers(&joined).len(), 1);
    assert_eq!(numbers(&joined), numbers(&one));
    // What it sets going apart carries a mark of its own.
    let next = joined.apart(&Do("tick", SEND), "tick", DateTime::UNIX_EPOCH);
    assert_ne!(numbers(&next), numbers(&one));
}

#[test]
fn the_service_is_told_who_left_a_mark() {
    let begun = |origin| Chain::new(origin, "outbox.add", &PLAIN);
    let page = Origin::page(&"https://learn.example.org/a?b".parse().unwrap());
    let of_program = SavedMark::of_another_program("outbox", None).into_mark().1;
    let client = Origin::client("Terminal");
    let now = "2026-12-12T11:32:00Z".parse().unwrap();
    for (mark, by) in [
        (mark_of(&begun(client), "outbox.put", now), By::Client { name: "Terminal".into() }),
        (
            mark_of(&begun(page), "outbox.put", now),
            By::Page { site: "https://learn.example.org".into() },
        ),
        (of_program, By::Program { program: super::saved::ANOTHER_PROGRAM.into() }),
    ] {
        assert_eq!(mark.told("The outbox".into()), None, "it is on nothing yet");
        let mark = mark.numbered();
        let told = mark.told("The outbox".into()).unwrap();
        assert_eq!((Some(told.number), told.by), (mark.known_by(), by));
        assert_eq!(&*told.item, "The outbox");
        assert!(["outbox.add", "outbox"].contains(&&*told.action));
        assert_eq!(told.at, mark.at.unix_seconds());
    }
}
