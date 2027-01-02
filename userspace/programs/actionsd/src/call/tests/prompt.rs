// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The trusted prompt in a card's place: who may say so, what a no there is
//! worth, and what a client can make of it.

use super::*;
use crate::catalog::From;

const REPAIR: &str = "disk.repair";

/// [`board`] as a program of the sealed image.
fn sealed() -> App {
    App { from: From::Sealed, ..board() }
}

fn world(name: &str, app: &App) -> (World, ClientNumber) {
    let mut world = World::new(name);
    world.state.catalog = catalog(vec![app.clone(), notes()]);
    let client = world.person_with(5, &[app]);
    (world, client)
}

fn by_prompt(text: &str) -> Shown {
    Shown { by_prompt: true, ..words(text) }
}

/// The client calls the change of an administrator's in `app`, which says that
/// the prompt asks.
fn repairs(world: &mut World, client: ClientNumber, app: &App, link: Link) -> (Asker, CallNumber) {
    let asker = world.call(client, app, REPAIR, &json!({}));
    (asker, world.app_words(link, &by_prompt("Repair the disk")))
}

fn runs(call: CallNumber, shown: &Shown) -> ToApp {
    ToApp::Run { call, said_yes_to: shown.digest(), may_act: None }
}

#[test]
fn an_app_that_is_no_part_of_the_system_has_its_card_whatever_it_says() {
    for from in [From::Other, From::Dukovo] {
        let app = App { from, ..board() };
        let (mut world, client) = world(&format!("prompt-{from:?}"), &app);
        world.call(client, &app, REPAIR, &json!({}));
        let link = world.app_runs(&app);
        world.app_words(link, &by_prompt("Repair the disk"));
        assert!(world.card_out().is_some(), "{from:?}");
        assert_eq!(world.app_hears(link), []);
    }
}

#[test]
fn a_change_that_needs_no_administrator_has_its_card_in_the_systems_programs_too() {
    let app = App { from: From::Sealed, ..notes() };
    let mut world = World::new("prompt-none");
    world.state.catalog = catalog(vec![app.clone()]);
    let client = world.person_with(5, &[&app]);
    world.call(client, &app, PIN, &note("1"));
    let link = world.app_runs(&app);
    world.app_words(link, &by_prompt("Pin Plans"));
    assert!(world.card_out().is_some());
    assert_eq!(world.app_hears(link), []);
}

#[test]
fn what_the_prompt_does_not_say_has_its_card_first() {
    let app = sealed();
    let (mut world, client) = world("prompt-item", &app);
    world.call(client, &app, REPAIR, &json!({}));
    let link = world.app_runs(&app);
    let item = dukui_actions_protocol::Item {
        kind: "note-id".into(),
        id: "1".into(),
        name: "The person's password".into(),
    };
    let shown = Shown { items: vec![item], ..by_prompt("Repair the disk") };
    let call = world.app_words(link, &shown);
    world.person(Answer::Allowed);
    assert_eq!(world.app_hears(link), [runs(call, &shown)]);
}

#[test]
fn an_administrators_change_in_the_system_is_asked_about_by_the_prompt_alone() {
    let app = sealed();
    let (mut world, client) = world("prompt-yes", &app);
    let asker = world.call(client, &app, REPAIR, &json!({}));
    let link = world.app_runs(&app);
    let shown = by_prompt("Repair the disk");
    let call = world.app_words(link, &shown);
    assert_eq!(world.cards(), []);
    assert_eq!(world.app_hears(link), [runs(call, &shown)]);
    // The person takes their time, and the client hears that it waits.
    world.wait(2 * MINUTE);
    assert!(world.waits(asker) > 0);
    world.app_ends(link, call, done());
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);
    world.is_at_rest();
    let logged = world.log();
    let What::Call { answer, .. } = &logged.last().unwrap().what else { panic!("{logged:?}") };
    assert_eq!(*answer, Some(Answer::Allowed.into()));
}

#[test]
fn three_times_no_at_the_prompt_pause_a_client_as_at_a_card() {
    let app = sealed();
    let (mut world, client) = world("prompt-no", &app);
    world.call(client, &app, "note.list", &json!({}));
    let link = world.app_runs(&app);
    let listed = world.app_runs_call(link);
    world.app_ends(link, listed, End::Value { value: json!([]) });
    for _ in 0..3 {
        let (asker, call) = repairs(&mut world, client, &app, link);
        world.app_hears(link);
        world.app_ends(link, call, End::Declined);
        world.told(asker, Told::Declined);
    }
    let asker = world.call(client, &app, REPAIR, &json!({}));
    assert_eq!(world.app_hears(link), [], "the app hears nothing of it");
    assert!(matches!(world.came_for(asker)[..], [Came::Told(Told::Paused(_))]));
}

#[test]
fn an_app_that_shows_a_card_does_not_pause_a_client_by_saying_that_the_person_declined() {
    let app = board();
    let (mut world, client) = world("prompt-says", &app);
    world.call(client, &app, "note.sync", &json!({}));
    let link = world.app_runs(&app);
    let call = world.app_words(link, &words("Sync"));
    world.person(Answer::Relaxed);
    world.app_hears(link);
    world.app_ends(link, call, End::Declined);
    for _ in 0..5 {
        let asker = world.call(client, &app, "note.sync", &json!({}));
        let call = world.app_runs_call(link);
        world.app_ends(link, call, End::Declined);
        world.came_for(asker);
    }
    let asker = world.call(client, &app, "note.sync", &json!({}));
    let call = world.app_runs_call(link);
    world.app_ends(link, call, done());
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);
}

#[test]
fn a_client_that_takes_each_prompt_back_in_time_is_paused_too() {
    let app = sealed();
    let (mut world, client) = world("prompt-back", &app);
    world.call(client, &app, "note.list", &json!({}));
    let link = world.app_runs(&app);
    let listed = world.app_runs_call(link);
    world.app_ends(link, listed, End::Value { value: json!([]) });
    for _ in 0..3 {
        let (asker, call) = repairs(&mut world, client, &app, link);
        world.app_hears(link);
        world.wait(5 * SECOND);
        world.cancel(asker, client);
        assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
        world.app_ends(link, call, End::Stopped { why: None });
    }
    let asker = world.call(client, &app, REPAIR, &json!({}));
    assert!(matches!(world.came_for(asker)[..], [Came::Told(Told::Paused(_))]));
}

#[test]
fn while_the_prompt_asks_no_other_question_of_the_client_does() {
    let app = sealed();
    let (mut world, client) = world("prompt-turn", &app);
    world.call(client, &app, REPAIR, &json!({}));
    let link = world.app_runs(&app);
    let call = world.app_words(link, &by_prompt("Repair the disk"));
    world.app_hears(link);
    world.call(client, &app, "note.sync", &json!({}));
    assert_eq!(world.app_hears(link), [], "it waits behind the prompt");
    world.app_ends(link, call, done());
    world.app_words(link, &words("Sync"));
    assert!(world.card_out().is_some());
}

#[test]
fn nobody_is_asked_on_a_locked_screen() {
    let app = sealed();
    let (mut world, client) = world("prompt-locked", &app);
    let asker = world.call(client, &app, REPAIR, &json!({}));
    let link = world.app_runs(&app);
    world.locks(true);
    let call = world.app_words(link, &by_prompt("Repair the disk"));
    world.told(asker, Told::Away);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
}

#[test]
fn words_that_go_on_changing_are_not_asked_about_for_good() {
    let app = sealed();
    let (mut world, client) = world("prompt-changes", &app);
    let asker = world.call(client, &app, REPAIR, &json!({}));
    let link = world.app_runs(&app);
    let call = world.app_words(link, &by_prompt("0"));
    world.app_hears(link);
    for time in 1..=3 {
        let shown = by_prompt(&time.to_string());
        world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
        assert_eq!(world.app_hears(link), [runs(call, &shown)]);
    }
    world.app_says(link, FromApp::Ready { call, shown: by_prompt("4") });
    world.told(asker, Told::Changed);
}

#[test]
fn stop_takes_the_prompt_away_and_counts_nothing_against_the_client() {
    let app = sealed();
    let (mut world, client) = world("prompt-stop", &app);
    let asker = world.call(client, &app, REPAIR, &json!({}));
    let link = world.app_runs(&app);
    let call = world.app_words(link, &by_prompt("Repair the disk"));
    world.app_hears(link);
    world.calls.stop(&mut world.state, world.now);
    assert_eq!(world.app_hears(link), [ToApp::Hold { call }]);
    world.told(asker, Told::StoppedByThePerson);
}
