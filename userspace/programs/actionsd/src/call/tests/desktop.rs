// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a client has the desktop do: whose acts count, and under which
//! serial.

use std::num::NonZeroU32;

use consent::{Act, Asks, DESKTOP};

use super::*;

const SHOW: Act = Act::Show { window: 7 };
const CLOSE: Act = Act::Close { window: 7 };

fn serial(number: u32) -> Option<NonZeroU32> {
    NonZeroU32::new(number)
}

/// The desktop's own app.
fn desktop() -> App {
    let mut picture = action("desktop.ask-for-picture", "command", "change", &json!({}));
    picture["output_schema"] = json!({"type": "string"});
    picture["output_wrapped"] = true.into();
    picture["long"] = true.into();
    let list = [
        picture,
        action("window.list", "query", "read", &json!({})),
        action("window.show", "command", "view", &json!({})),
        action("window.move", "command", "change", &json!({})),
        action("window.close", "command", "destructive", &json!({})),
    ];
    let key = AppKey { id: DESKTOP.into(), key: String::new() };
    App { key, ..app("desktop", "Desktop", false, &list) }
}

fn with_acts(acts: &[Act]) -> Shown {
    Shown { acts: acts.to_vec(), ..words("Do it") }
}

/// A client that the person let use the desktop.
fn world(name: &str, others: Vec<App>) -> (World, ClientNumber) {
    let mut world = World::new(name);
    let mut all = others;
    all.push(desktop());
    world.state.catalog = catalog(all);
    let client = world.person_with(5, &[&desktop()]);
    (world, client)
}

impl World {
    /// The window server hands over the desktop's app, which says hello.
    fn desktop_comes(&mut self) -> Link {
        self.links += 1;
        let link = Link(self.links);
        self.calls.desktop_came(&mut self.state, link, self.now);
        let (windows, documents, marks) = (Vec::new(), Vec::new(), Vec::new());
        self.app_says(link, FromApp::Hello { version: VERSION, windows, documents, marks });
        assert_eq!(self.app_hears(link), [ToApp::Hello { version: VERSION }]);
        link
    }

    /// The questions for a serial without a card.
    fn loosened(&mut self) -> Vec<(u32, Vec<Act>)> {
        self.take(|does| match does {
            Does::Loosened { request, acts, .. } => Some((*request, acts.clone())),
            _ => None,
        })
    }

    fn may_act_loosened(&mut self, request: u32, serial: Option<NonZeroU32>) {
        self.calls.may_act_loosened(&mut self.state, request, serial, self.now);
    }

    fn do_window(&mut self, client: ClientNumber, action: &str) -> Asker {
        self.call(client, &desktop(), action, &json!({}))
    }
}

#[test]
fn acts_of_any_other_app_end_its_connection_and_no_card_has_them() {
    // Also one that somebody signed with the desktop's ID.
    let mut signed = desktop();
    signed.key.key = "K".into();
    let others = [(board(), "note.export"), (signed, "window.close")];
    for (at, (other, action)) in others.into_iter().enumerate() {
        let mut world = World::new(&format!("acts-other-{at}"));
        world.state.catalog = catalog(vec![other.clone()]);
        let client = world.person_with(5, &[&other]);
        let asker = world.call(client, &other, action, &json!({}));
        let link = world.app_runs(&other);
        let call = world.app_gets(link).call;
        world.app_says(link, FromApp::Ready { call, shown: with_acts(&[SHOW]) });
        assert!(world.is_left(link));
        assert_eq!((world.cards(), world.loosened()), (Vec::new(), Vec::new()));
        world.told(asker, Told::AppStopped);
    }
}

#[test]
fn nobody_is_asked_to_reach_or_to_start_the_desktop() {
    let (mut world, client) = world("desktop-reach", Vec::new());
    let asker = world.do_window(client, "window.show");
    world.told(asker, Told::NotNow);
    assert_eq!(world.reaches(), []);
    assert_eq!(world.starts(), []);
    world.is_at_rest();

    // It is kept with no window and nothing to do, for it comes only once.
    let link = world.desktop_comes();
    world.wait(Duration::from_hours(3));
    assert!(!world.is_left(link));
    world.do_window(client, "window.list");
    assert_eq!(world.app_runs_call(link), 1);
}

#[test]
fn the_desktop_s_app_that_comes_anew_takes_the_place_of_the_one_before() {
    let (mut world, client) = world("desktop-anew", Vec::new());
    let before = world.desktop_comes();
    let asker = world.do_window(client, "window.show");
    let call = world.app_runs_call(before);
    world.app_says(before, FromApp::Ready { call, shown: with_acts(&[SHOW]) });
    let [(request, _)] = world.loosened()[..] else { panic!("nothing is asked for") };
    let link = world.desktop_comes();
    assert!(world.is_left(before));
    world.told(asker, Told::AppStopped);
    // The serial for the one before is nobody's, and nothing it says counts.
    world.may_act_loosened(request, serial(3));
    world.app_says(before, FromApp::Ready { call, shown: with_acts(&[CLOSE]) });
    assert_eq!((world.app_hears(before), world.app_hears(link)), (Vec::new(), Vec::new()));
    assert_eq!(world.cards(), []);
    world.is_at_rest();
}

#[test]
fn an_act_that_needs_a_card_has_one_whatever_the_action_says() {
    // The desktop says of its harmless action that it closes a window.
    let (mut world, client) = world("desktop-close", Vec::new());
    let link = world.desktop_comes();
    let asker = world.do_window(client, "window.show");
    let call = world.app_runs_call(link);
    let shown = with_acts(&[SHOW, CLOSE]);
    world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
    assert_eq!(world.loosened(), []);
    let heard = world.app_hears(link);
    let [ToApp::Cancel { call: gone }, ToApp::Call(Call { call: next, go: Go::Ask, .. })] =
        heard[..]
    else {
        panic!("{heard:?}")
    };
    assert_eq!(gone, call);
    let call = next;
    world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
    let (card, asks) = world.card();
    let Asks::Change(change) = asks else { panic!("{asks:?}") };
    assert_eq!((change.acts, change.relaxes), (vec![SHOW, CLOSE], false));

    // The yes brings the serial, and goes to the app with it.
    world.calls.may_act(card, serial(9).unwrap());
    world.answer(card, Answer::Allowed);
    let run = ToApp::Run { call, said_yes_to: shown.digest(), may_act: serial(9) };
    assert_eq!(world.app_hears(link), [run]);
    world.app_ends(link, call, done());
    world.waits(asker);
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);
    world.is_at_rest();
}

#[test]
fn a_serial_is_for_its_card_alone() {
    let (mut world, client) = world("desktop-serial", Vec::new());
    let link = world.desktop_comes();
    world.do_window(client, "window.close");
    let first = with_acts(&[CLOSE]);
    let call = world.app_words(link, &first);
    let (card, _) = world.card();
    world.calls.may_act(card, serial(9).unwrap());
    world.answer(card, Answer::Allowed);
    assert_eq!(world.app_hears(link).len(), 1);
    // The window it is for is another by now, so the card is another too.
    let other = with_acts(&[Act::Close { window: 8 }]);
    assert_ne!(first.digest(), other.digest());
    world.app_says(link, FromApp::Ready { call, shown: other.clone() });
    let (second, _) = world.card();
    // A serial for a card that is out no more is for nobody.
    world.calls.may_act(card, serial(9).unwrap());
    world.answer(second, Answer::Allowed);
    let run = ToApp::Run { call, said_yes_to: other.digest(), may_act: None };
    assert_eq!(world.app_hears(link), [run]);
}

#[test]
fn what_needs_no_card_is_asked_of_the_window_server_and_may_be_refused() {
    let (mut world, client) = world("desktop-loosened", Vec::new());
    let link = world.desktop_comes();
    for allowed in [serial(4), None] {
        let asker = world.do_window(client, "window.show");
        let call = world.app_runs_call(link);
        let shown = with_acts(&[SHOW]);
        world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
        let [(request, acts)] = &world.loosened()[..] else { panic!("nothing is asked for") };
        assert_eq!((world.cards(), &acts[..]), (Vec::new(), &[SHOW][..]));
        // The app runs nothing before the answer, and another's is not its.
        world.may_act_loosened(request + 1, serial(5));
        assert_eq!(world.app_hears(link), []);
        world.may_act_loosened(*request, allowed);
        if allowed.is_some() {
            let run = ToApp::Run { call, said_yes_to: shown.digest(), may_act: allowed };
            assert_eq!(world.app_hears(link), [run]);
            // It comes once.
            world.may_act_loosened(*request, serial(5));
            assert_eq!(world.app_hears(link), []);
            world.app_ends(link, call, done());
            assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);
        } else {
            assert_eq!(world.app_hears(link), [ToApp::Cancel { call }]);
            world.told(asker, Told::TheSystemDoesNot);
            world.app_ends(link, call, End::Stopped { why: None });
        }
        world.is_at_rest();
    }
}

#[test]
fn a_change_of_the_desktop_has_a_card_until_the_person_relaxes_it() {
    let (mut world, client) = world("desktop-relaxed", Vec::new());
    let link = world.desktop_comes();
    let shown = with_acts(&[Act::Minimize { window: 7 }]);
    let asker = world.do_window(client, "window.move");
    let call = world.app_words(link, &shown);
    let (card, asks) = world.card();
    assert!(matches!(asks, Asks::Change(change) if change.relaxes));
    world.calls.may_act(card, serial(1).unwrap());
    world.answer(card, Answer::Relaxed);
    assert_eq!(world.app_hears(link).len(), 1);
    world.app_ends(link, call, done());
    world.waits(asker);
    assert_eq!(world.came_for(asker), [Came::Done { undo: None }]);

    // From here on the window server is asked in the person's place, for
    // each of the thirty changes a minute that every other app has.
    for _ in 0..30 {
        world.do_window(client, "window.move");
        let call = world.app_runs_call(link);
        world.app_says(link, FromApp::Ready { call, shown: shown.clone() });
        let [(request, _)] = world.loosened()[..] else { panic!("the person is asked") };
        world.may_act_loosened(request, serial(2));
        assert_eq!(world.app_hears(link).len(), 1);
        world.app_ends(link, call, done());
    }
    world.do_window(client, "window.move");
    world.app_words(link, &shown);
    let (_, asks) = world.card();
    let Asks::Change(often) = asks else { panic!("{asks:?}") };
    assert_eq!(often.notes.first(), Some(&consent::Note::Often { changes: 30 }));
}

/// What the desktop answers once the person sent a picture.
const SENT: &str = "The person sent a picture.";

/// Two clients that ask for a picture at a time, and the person says yes to
/// the first under the serial 9 and to the second under 10.
fn two_ask_for_a_picture(name: &str) -> (World, Link, [(Asker, CallNumber); 2]) {
    let (mut world, first) = world(name, Vec::new());
    let second = world.person_with(6, &[&desktop()]);
    let link = world.desktop_comes();
    let mut asked = Vec::new();
    for (client, worth) in [(first, serial(9)), (second, serial(10))] {
        let asker = world.do_window(client, "desktop.ask-for-picture");
        let act = Act::ChoosePicture { reason: "To see the error".into() };
        let call = world.app_words(link, &with_acts(&[act]));
        let (card, _) = world.card();
        world.calls.may_act(card, worth.unwrap());
        world.answer(card, Answer::Allowed);
        assert_eq!(world.app_hears(link).len(), 1);
        asked.push((asker, call));
    }
    (world, link, asked.try_into().unwrap())
}

fn png(byte: u8) -> std::sync::Arc<[u8]> {
    vec![byte; 3].into()
}

#[test]
fn the_picture_that_the_person_sent_goes_with_the_end_of_its_own_call() {
    let (mut world, link, [(first, call), (second, other)]) = two_ask_for_a_picture("picture");
    world.calls.pictured(10, png(2));
    world.calls.pictured(9, png(1));
    // A serial that no yes was worth.
    world.calls.pictured(11, png(3));
    assert_eq!(world.came_for(first), [], "nothing is told before the desktop answers");
    world.app_ends(link, call, End::Value { value: json!(SENT) });
    world.app_ends(link, other, End::Value { value: json!(SENT) });
    assert_eq!(world.came_for(first), [Came::Pictured(json!(SENT), png(1))]);
    assert_eq!(world.came_for(second), [Came::Pictured(json!(SENT), png(2))]);
    world.is_at_rest();
}

#[test]
fn a_picture_that_was_lost_is_not_told_as_sent() {
    let (mut world, link, [(first, call), (second, other)]) = two_ask_for_a_picture("lost");
    world.app_ends(link, call, End::Value { value: json!(SENT) });
    let lost = "The picture that the person sent was lost. Ask them again.";
    world.told(first, Told::App(lost.into()));
    // The picture of a call that is over goes with no other's end.
    world.calls.pictured(9, png(1));
    world.app_ends(link, other, End::Value { value: json!(SENT) });
    world.told(second, Told::App(lost.into()));
    world.is_at_rest();
}

#[test]
fn a_client_whose_person_sent_no_picture_gets_none() {
    let (mut world, link, [(first, call), _]) = two_ask_for_a_picture("no-picture");
    world.calls.pictured(9, png(1));
    world.app_ends(link, call, End::Failed { why: "The person gave no picture.".into() });
    world.told(first, Told::App("The person gave no picture.".into()));
}
