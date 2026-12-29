// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a stop does to what is open: each call ends, each card closes as a
//! no, and what an app does for a client is told to hold still.

use dukui_actions_protocol::Wants as Uses;

use super::*;
use crate::log::{Canceler, End as Ends};

impl World {
    /// The person stops every client.
    pub(super) fn stops(&mut self) {
        self.state.stopped = true;
        self.calls.stop(&mut self.state, self.now);
    }
}

#[test]
fn a_stop_closes_each_card_and_ends_each_call_that_waits() {
    let mut world = World::new("stop-waits");
    let client = world.person_with(5, &[&notes(), &mail()]);
    let other = world.client(program(9));
    let pins = world.call(client, &notes(), PIN, &note("1"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Bo"));
    let (card, _) = world.card();
    let behind = world.call(client, &notes(), PIN, &note("2"));
    let asks = world.wants(other, Wants::Access { words: "mail".into() });
    let (first, _) = world.card();
    let starts = world.call(client, &mail(), "draft.send", &json!({"to": "Bo"}));
    world.look();
    world.came.clear();

    world.stops();
    assert_eq!(world.withdrawn(), [card, first]);
    for asker in [pins, behind, asks, starts] {
        world.told(asker, Told::StoppedByThePerson);
    }
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }], "it was never run");
    // A yes that was on its way is to nothing.
    world.answer(card, Answer::Allowed);
    assert_eq!(world.app_hears(link), []);
    // And it counts as no refusal of the person's to any client.
    world.state.stopped = false;
    let again = world.call(client, &notes(), PIN, &note("1"));
    world.app_words(link, &words("Pin Bo"));
    assert_eq!(world.came_for(again), []);
    assert!(world.card_out().is_some());
}

#[test]
fn what_a_client_has_running_is_told_to_hold_still_and_is_not_only_ended() {
    let mut world = World::new("stop-runs");
    let client = world.person_with(5, &[&notes()]);
    let pins = world.call(client, &notes(), PIN, &note("1"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Bo"));
    world.person(Answer::Allowed);
    world.app_hears(link);
    world.stops();
    world.told(pins, Told::StoppedByThePerson);
    assert_eq!(world.app_hears(link), [ToApp::Hold { call }]);
    world.app_ends(link, call, End::Stopped { why: None });
    let end = Ends::Canceled { by: Canceler::Stop, why: None };
    assert_eq!(world.logged(), [(PIN.to_owned(), end)]);
}

#[test]
fn nothing_opens_while_clients_are_stopped_and_an_app_s_card_is_a_no() {
    let mut world = World::new("stop-opens");
    let client = world.person_with(5, &[&notes()]);
    let lists = world.call(client, &notes(), "note.list", &json!({}));
    let link = world.app_runs(&notes());
    let call = world.app_runs_call(link);
    world.app_ends(link, call, End::Value { value: json!([]) });
    world.came_for(lists);
    world.stops();
    let again = world.call(client, &notes(), "note.list", &json!({}));
    world.told(again, Told::StoppedByThePerson);

    let address = "https://notes.example.org/".to_owned();
    let opens = Held::Marked { wants: Uses::Open, address: Some(address), marks: Vec::new() };
    world.app_says(link, FromApp::Ask(Ask { ask: 1, held: opens, follows: None }));
    let why = Told::StoppedByThePerson.to_string();
    let answer = ToldApp::No { why };
    assert_eq!(world.app_hears(link), [ToApp::Answered { ask: 1, answer }]);
    assert!(world.card_out().is_none());
}
