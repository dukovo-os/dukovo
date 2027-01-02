// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Calls whose arguments make them stricter than their action, as the app
//! says: none runs on an answer that was given to less, and no app can make
//! one less strict than its manifest does.

use dukui_actions_protocol::Stricter;

use super::*;

fn strict(text: &str, stricter: Stricter) -> Shown {
    Shown { stricter: Some(stricter), ..words(text) }
}

/// Whether the card that is out offers not to be asked again.
#[track_caller]
fn relaxes(world: &mut World) -> (CardNumber, bool) {
    match world.card() {
        (card, consent::Asks::Change(change)) => (card, change.relaxes),
        (card, consent::Asks::Read(read)) => (card, read.relaxes),
        other => panic!("{other:?}"),
    }
}

/// A client whose changes by [`PIN`] the person does not want to be asked
/// about, with the app it did one in.
fn relaxed(name: &str) -> (World, ClientNumber, Link) {
    let mut world = World::new(name);
    let client = world.person_with(5, &[&notes()]);
    let asker = world.call(client, &notes(), PIN, &note("1"));
    let link = world.app_runs(&notes());
    let call = world.app_words(link, &words("Pin Bo"));
    world.person(Answer::Relaxed);
    world.app_hears(link);
    world.app_ends(link, call, done());
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);
    (world, client, link)
}

#[test]
fn a_call_that_is_always_asked_about_does_not_run_on_a_relaxed_answer() {
    let (mut world, client, link) = relaxed("strict-relaxed");
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let call = world.app_runs_call(link);
    let shown = strict("Pin Plans", Stricter::AlwaysAsked);
    world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
    let heard = world.app_hears(link);
    let [ToApp::Cancel { call: gone }, ToApp::Call(Call { call: next, go: Go::Ask, .. })] =
        heard[..]
    else {
        panic!("{heard:?}")
    };
    assert_eq!(gone, call);
    world.app_says(link, FromApp::Ready { call: next, shown: shown.clone() });
    let (card, relaxes) = relaxes(&mut world);
    assert!(!relaxes, "the card offers no answer for good");
    world.answer(card, Answer::Relaxed);
    let said_yes_to = shown.digest();
    assert_eq!(world.app_hears(link), [ToApp::Run { call: next, said_yes_to, may_act: None }]);
    world.app_ends(link, next, done());
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);

    // And it kept none: the next such call is asked about like the first.
    world.call(client, &notes(), PIN, &note("7"));
    let call = world.app_runs_call(link);
    world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
    world.app_hears(link);
    world.app_says(link, FromApp::Ready { call: call + 1, shown });
    assert!(world.card_out().is_some());
}

#[test]
fn a_no_to_the_stricter_card_ends_the_call_and_nothing_ran() {
    let (mut world, client, link) = relaxed("strict-no");
    let asker = world.call(client, &notes(), PIN, &note("7"));
    let call = world.app_runs_call(link);
    let shown = strict("Pin Plans", Stricter::AlwaysAsked);
    world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
    world.app_hears(link);
    world.app_says(link, FromApp::Ready { call: call + 1, shown });
    world.person(Answer::Refused);
    world.told(asker, Told::Declined);
    assert_eq!(world.app_hears(link), [ToApp::Cancel { call: call + 1 }]);
    world.is_at_rest();
}

#[test]
fn an_app_cannot_say_that_a_call_is_less_than_its_action_is() {
    let mut world = World::new("strict-less");
    let client = world.person_with(5, &[&board()]);
    world.call(client, &board(), "disk.repair", &json!({}));
    let link = world.app_runs(&board());
    world.app_words(link, &strict("Repair the disk", Stricter::Reads));
    assert!(!relaxes(&mut world).1, "what needs an administrator is asked about each time");
}

#[test]
fn a_call_that_was_strict_once_stays_so() {
    let (mut world, client, link) = relaxed("strict-stays");
    world.call(client, &notes(), PIN, &note("7"));
    let call = world.app_runs_call(link);
    world.app_says(link, FromApp::Ready { call, shown: strict("Pin", Stricter::AlwaysAsked) });
    world.app_hears(link);
    // By the time it is asked for the words, the reader says nothing more.
    world.app_says(link, FromApp::Ready { call: call + 1, shown: words("Pin") });
    assert!(!relaxes(&mut world).1);
}

#[test]
fn a_look_that_reads_the_person_s_own_is_asked_about_and_can_be_relaxed_as_that() {
    let mut world = World::new("strict-look");
    let client = world.person_with(5, &[&board()]);
    let first = world.call(client, &board(), "note.choose", &note("1"));
    let link = world.app_runs(&board());
    let call = world.app_runs_call(link);
    let shown = strict("Read where you live", Stricter::Reads);
    world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
    world.app_hears(link);
    let next = call + 1;
    world.app_says(link, FromApp::Ready { call: next, shown: shown.clone() });
    let (card, relaxes) = relaxes(&mut world);
    assert!(relaxes);
    world.answer(card, Answer::Relaxed);
    let said_yes_to = shown.digest();
    assert_eq!(world.app_hears(link), [ToApp::Run { call: next, said_yes_to, may_act: None }]);
    world.app_ends(link, next, End::Value { value: json!("Prague") });
    assert_eq!(world.came_for(first), [Came::Value(json!("Prague"))]);

    // From then on such a look goes with no card, on the yes to these words.
    let second = world.call(client, &board(), "note.choose", &note("1"));
    let call = world.app_runs_call(link);
    world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
    assert_eq!(
        world.app_hears(link),
        [ToApp::Run { call, said_yes_to: shown.digest(), may_act: None }]
    );
    assert_eq!(world.cards(), []);
    world.app_ends(link, call, End::Value { value: json!("Prague") });
    assert_eq!(world.came_for(second), [Came::Value(json!("Prague"))]);
    world.is_at_rest();
}

#[test]
fn a_call_that_waits_for_its_stricter_card_is_none_that_an_app_ran() {
    let (mut world, client, link) = relaxed("strict-chain");
    world.call(client, &notes(), PIN, &note("7"));
    let call = world.app_runs_call(link);
    world.app_says(link, FromApp::Ready { call, shown: strict("Pin", Stricter::AlwaysAsked) });
    world.app_hears(link);
    // Work of that call's chain is not there, as nothing of it ran.
    let held = Held::Command {
        client: dukui_actions_protocol::Client {
            number: client,
            name: "Terminal's".into(),
            app: None,
            key: String::new(),
        },
        call,
        action: PIN.into(),
        shown: words("Pin Bo"),
    };
    world.app_says(link, FromApp::Ask(dukui_actions_protocol::Ask { ask: 1, follows: None, held }));
    let heard = world.app_hears(link);
    let is_no = |answer: &dukui_actions_protocol::Answer| {
        matches!(answer, dukui_actions_protocol::Answer::No { .. })
    };
    let answered = |heard: &ToApp| matches!(heard, ToApp::Answered { answer, .. } if is_no(answer));
    assert!(heard.iter().any(answered), "{heard:?}");
}
