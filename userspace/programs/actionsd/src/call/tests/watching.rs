// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Subscriptions to what queries answer.

use dukui_actions_protocol::Watched;

use manifest::bundle::actions::Risk;

use super::*;
use crate::log::Canceler;

const HOUR: Duration = Duration::from_hours(1);

fn watch(app: &App, query: &str, args: &Value) -> Wants {
    Wants::Watch { order: order(app, query, args), address: format!("dukovo://notes/{query}") }
}

/// A subscription that stands, to a query of the person's own content if
/// `personal`.
fn standing(name: &str, personal: bool) -> (World, ClientNumber, Link, Asker, u32) {
    let mut world = World::new(name);
    let client = world.person_with(5, &[&notes()]);
    let wants = if personal {
        watch(&notes(), "note.text", &note("7"))
    } else {
        watch(&notes(), "note.list", &json!({}))
    };
    let asker = world.wants(client, wants);
    let link = world.app_runs(&notes());
    if personal {
        let call = world.app_words(link, &words("Plans"));
        world.person(Answer::Allowed);
        assert_eq!(world.app_hears_first(link), ToApp::Cancel { call });
    }
    let watched = world.app_watches(link);
    assert_eq!(watched.len(), 1);
    assert_eq!(world.came_for(asker), [Came::Watching]);
    (world, client, link, asker, watched[0].number)
}

impl World {
    fn app_hears_first(&mut self, link: Link) -> ToApp {
        let mut heard = self.app_hears(link);
        let first = heard.remove(0);
        self.does.extend(heard.into_iter().map(|message| Does::Tell { link, message }));
        first
    }

    #[track_caller]
    fn app_watches(&mut self, link: Link) -> Vec<Watched> {
        match &self.app_hears(link)[..] {
            [ToApp::Watch { queries }] => queries.clone(),
            other => panic!("the app heard {other:?}"),
        }
    }

    fn app_changes(&mut self, link: Link, queries: &[u32]) {
        self.app_says(link, FromApp::Changed { queries: queries.to_vec() });
    }
}

#[test]
fn a_subscription_hears_of_changes_once_a_second_and_misses_none() {
    let (mut world, _, link, asker, number) = standing("second", false);
    world.app_changes(link, &[number, number, 99]);
    assert_eq!(world.came_for(asker), [Came::Changed]);
    for _ in 0..5 {
        world.app_changes(link, &[number]);
    }
    assert_eq!(world.came_for(asker), []);
    world.wait(SECOND);
    assert_eq!(world.came_for(asker), [Came::Changed], "the last of them is told");
    world.wait(MINUTE);
    assert_eq!(world.came_for(asker), []);
}

#[test]
fn a_subscription_that_ends_is_taken_from_the_app() {
    let (mut world, client, link, asker, number) = standing("cancel-watch", false);
    world.cancel(asker, client);
    assert_eq!(world.app_watches(link), []);
    world.app_changes(link, &[number]);
    assert_eq!(world.came_for(asker), []);
    world.is_at_rest();
}

#[test]
fn a_subscription_to_what_is_the_person_s_says_that_it_goes_on() {
    let mut world = World::new("stays");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.wants(client, watch(&notes(), "note.text", &note("7")));
    let link = world.app_runs(&notes());
    world.app_words(link, &words("Plans"));
    let (card, asks) = world.card();
    let consent::Asks::Read(read) = asks else { panic!("{asks:?}") };
    assert!(read.stays && read.relaxes);
    world.answer(card, Answer::Refused);
    world.told(asker, Told::Declined);
    assert!(!world.app_hears(link).iter().any(|said| matches!(said, ToApp::Watch { .. })));
}

#[test]
fn a_yes_to_a_subscription_ends_as_the_session_locks_and_the_next_change_asks_again() {
    let (mut world, _, link, asker, number) = standing("locks", true);
    world.locks(true);
    world.app_changes(link, &[number]);
    world.wait(MINUTE);
    assert_eq!(world.came_for(asker), []);
    assert!(world.cards().is_empty(), "nobody is there");
    assert_eq!(world.app_hears(link), []);
    world.locks(false);
    world.wait(5 * SECOND);
    let heard = world.app_hears(link);
    let [ToApp::Call(Call { call, go: Go::Ask, .. }), ToApp::Watch { .. }] = heard[..] else {
        panic!("{heard:?}")
    };
    world.app_says(link, FromApp::Ready { call, shown: words("Plans") });
    assert_eq!(world.came_for(asker), []);
    world.person(Answer::Allowed);
    assert_eq!(world.came_for(asker), [Came::Changed], "it stood before");
}

#[test]
fn a_yes_to_a_subscription_holds_for_eight_hours() {
    let (mut world, _, link, asker, number) = standing("hours", true);
    world.wait(8 * HOUR - SECOND);
    world.app_changes(link, &[number]);
    assert_eq!(world.came_for(asker), [Came::Changed]);
    world.wait(2 * SECOND);
    assert!(world.cards().is_empty(), "the time alone asks nobody");
    world.app_changes(link, &[number]);
    let heard = world.app_hears_first(link);
    let ToApp::Call(Call { call, .. }) = heard else { panic!("{heard:?}") };
    world.app_says(link, FromApp::Ready { call, shown: words("Plans") });
    world.person(Answer::Refused);
    world.told(asker, Told::Declined);
    world.is_at_rest();
}

/// A subscription to a document that is open in the board.
fn document_watched(name: &str) -> (World, ClientNumber, Link, Asker) {
    let mut world = World::new(name);
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "note.list", &json!({}));
    let link = world.app_runs(&board());
    world.app_gets(link);
    let document = Document { id: "d1".into(), group: "page".into(), name: "Plan".into() };
    world.app_says(link, FromApp::Documents { documents: vec![document] });
    let asker = world.wants(client, watch(&board(), "page.text", &json!({"document": "d1"})));
    world.app_words(link, &words("the text of Plan"));
    world.person(Answer::Allowed);
    assert_eq!(world.came_for(asker), [Came::Watching]);
    (world, client, link, asker)
}

#[test]
fn a_subscription_to_a_document_ends_when_it_closes() {
    let (mut world, _, link, asker) = document_watched("closes");
    world.app_says(link, FromApp::Documents { documents: Vec::new() });
    world.told(asker, Told::NoWindow);
}

impl World {
    /// The app is reached for another call, says hello, and hears of the
    /// subscriptions before that call.
    #[track_caller]
    fn app_comes_back(&mut self, client: ClientNumber) -> (Link, Vec<Watched>, CallNumber) {
        assert_eq!(self.reaches(), [], "it is not started for a subscription");
        self.call(client, &notes(), "note.list", &json!({}));
        let link = self.app_runs(&notes());
        match &self.app_hears(link)[..] {
            [ToApp::Watch { queries }, ToApp::Call(call)] => (link, queries.clone(), call.call),
            other => panic!("the app heard {other:?}"),
        }
    }
}

#[test]
fn a_subscription_outlives_the_app_and_its_client_hears_of_a_change_when_that_is_back() {
    for personal in [false, true] {
        let (mut world, client, link, asker, _) = standing(&format!("gone-{personal}"), personal);
        world.calls.app_gone(&mut world.state, link, world.now);
        world.wait(MINUTE);
        assert_eq!(world.came_for(asker), []);
        let (link, watched, call) = world.app_comes_back(client);
        assert_eq!(watched.len(), 1);
        assert_eq!(world.came_for(asker), [Came::Changed]);
        world.app_ends(link, call, End::Value { value: json!([]) });
        world.wait(SECOND);
        world.app_changes(link, &[watched[0].number]);
        assert_eq!(world.came_for(asker), [Came::Changed]);
        assert!(world.cards().is_empty(), "the yes to it holds");
        world.cancel(asker, client);
        world.is_at_rest();
    }
}

#[test]
fn a_subscription_whose_yes_ended_is_asked_about_once_its_app_is_back() {
    let (mut world, client, link, asker, _) = standing("gone-locked", true);
    world.calls.app_gone(&mut world.state, link, world.now);
    world.locks(true);
    world.locks(false);
    for ends in [true, false] {
        let list = world.call(client, &notes(), "note.list", &json!({}));
        let link = world.app_runs(&notes());
        let heard = world.app_hears(link);
        let [ToApp::Call(Call { call, go: Go::Ask, .. }), ToApp::Call(_)] = heard[..] else {
            panic!("{heard:?}")
        };
        world.app_says(link, FromApp::Ready { call, shown: words("Plans") });
        let (card, _) = world.card();
        assert_eq!(world.came_for(asker), [], "nothing is told before the person says yes");
        if ends {
            // It ends while the person is asked: the subscription waits
            // for it as before.
            world.calls.app_gone(&mut world.state, link, world.now);
            assert_eq!(world.withdrawn(), [card]);
            world.told(list, Told::AppStopped);
            assert_eq!(world.reaches(), []);
        } else {
            world.answer(card, Answer::Allowed);
            assert_eq!(world.came_for(asker), [Came::Changed]);
        }
    }
}

#[test]
fn an_update_that_makes_a_query_the_person_s_own_has_its_subscriptions_asked_about() {
    let (mut world, client, link, asker, _) = standing("gone-updated", false);
    world.calls.app_gone(&mut world.state, link, world.now);
    let mut updated = notes();
    for action in &mut updated.actions.list {
        if action.id.0 == "note.list" {
            action.risk = Risk::Sensitive;
        }
    }
    world.state.catalog = catalog(vec![updated]);
    world.calls.apps_changed(&mut world.state, world.now);
    world.call(client, &notes(), "note.show", &note("7"));
    let link = world.app_runs(&notes());
    let heard = world.app_hears(link);
    let asks = heard.iter().filter_map(|said| match said {
        ToApp::Call(Call { action, go, .. }) => Some((action.as_str(), *go)),
        _ => None,
    });
    assert!(asks.collect::<Vec<_>>().contains(&("note.list", Go::Ask)), "{heard:?}");
    assert_eq!(world.came_for(asker), []);
}

#[test]
fn a_subscription_to_a_document_ends_with_the_app_that_had_it_open() {
    let (mut world, _, link, asker) = document_watched("gone-document");
    world.calls.app_gone(&mut world.state, link, world.now);
    world.told(asker, Told::AppStopped);
    world.is_at_rest();
}

#[test]
fn a_subscription_that_needed_no_yes_is_looked_at_again_once_managers_allow_no_client() {
    let (mut world, _, link, asker, number) = standing("ruled-out", false);
    world.now = world.now.after(2 * MINUTE);
    world.app_changes(link, &[number]);
    assert_eq!(world.came_for(asker), [Came::Changed], "by what was said last");
    let serials = world.take(|does| match does {
        Does::AskRule { serial, .. } => Some(*serial),
        _ => None,
    });
    let [serial] = serials[..] else { panic!("{serials:?}") };
    world.calls.rule(&mut world.state, serial, Rule::Never, world.now);
    assert!(world.cards().is_empty(), "the rule alone asks nobody");
    world.now = world.now.after(SECOND);
    world.app_changes(link, &[number]);
    assert_eq!(world.came_for(asker), []);
    let (card, asks) = world.card();
    assert_eq!(asks, consent::Asks::Use { rule: consent::Rule::Never });
    world.answer(card, Answer::Closed);
    world.told(asker, Told::NotAllowed);
    world.is_at_rest();
}

#[test]
fn an_app_that_takes_nothing_is_told_its_subscriptions_once_and_as_they_are_then() {
    let mut world = World::new("watch-untaken");
    let client = world.person_with(5, &[&notes()]);
    let long = "7".repeat(4000);
    let mut askers = Vec::new();
    world.call(client, &notes(), "note.show", &note(&"7".repeat(3 << 20)));
    let link = world.app_runs(&notes());
    world.app_hears(link);
    for _ in 0..250 {
        world.now = world.now.after(SECOND);
        world.state.grants.ruled(Rule::Allowed, world.now);
        askers.push(world.wants(client, watch(&notes(), "note.list", &note(&long))));
    }
    let bytes: usize = world
        .app_hears(link)
        .iter()
        .map(|message| serde_json::to_vec(message).unwrap().len())
        .sum();
    assert!(bytes < 2 << 20, "{bytes} bytes wait for it");
    world.calls.app_took(&mut world.state, link, world.now);
    let watched = world.app_watches(link);
    assert_eq!(watched.len(), 250);
}

#[test]
fn a_subscription_ends_with_the_grant() {
    let (mut world, client, link, asker, _) = standing("back", false);
    world.calls.taken_back(
        &mut world.state,
        client,
        Some(&notes().key),
        Canceler::Person,
        world.now,
    );
    world.told(asker, Told::TakenBack);
    assert_eq!(world.app_watches(link), []);
}

#[test]
fn an_app_is_told_of_so_many_subscriptions_with_so_long_arguments() {
    let mut world = World::new("many");
    let client = world.person_with(5, &[&notes()]);
    let long = world.wants(client, watch(&notes(), "note.text", &note(&"7".repeat(5000))));
    let link = world.app_runs(&notes());
    let why = "The arguments are too long for a subscription.";
    world.told(long, Told::Arguments(why.into()));
    let mut asker = long;
    for _ in 0..257 {
        world.wait(SECOND);
        asker = world.wants(client, watch(&notes(), "note.list", &json!({})));
    }
    world.told(asker, Told::TooManyCalls);
    let heard = world.app_hears(link);
    let Some(ToApp::Watch { queries }) = heard.last() else { panic!() };
    assert_eq!(queries.len(), 256);
}

#[test]
fn only_a_query_can_be_subscribed_to() {
    let mut world = World::new("query");
    let client = world.person_with(5, &[&notes()]);
    let asker = world.wants(client, watch(&notes(), "note.show", &note("7")));
    world.told(asker, Told::NoSuchAction);
    assert_eq!(world.reaches(), []);
}

#[test]
fn each_change_of_what_is_the_person_s_is_logged_as_a_read() {
    let reads = |world: &World| {
        world.log().iter().filter(|record| matches!(record.what, What::Read { .. })).count()
    };
    for personal in [true, false] {
        let (mut world, _, link, _, number) = standing(&format!("log-{personal}"), personal);
        for _ in 0..3 {
            world.app_changes(link, &[number]);
            world.wait(SECOND);
        }
        assert_eq!(reads(&world), if personal { 3 } else { 0 });
        assert_eq!(world.logged().len(), 1, "that it stands, once");
    }
}
