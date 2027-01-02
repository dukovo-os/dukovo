// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::num::NonZeroU32;

use consent::Act;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Digest, End, FromApp, Go, Held, Shown, Stricter, ToApp, VERSION};

/// What the crate of version 1 wrote, a message on each line.
const TO_APP: &str = include_str!("../recorded/version-1/to-app.jsonl");
const FROM_APP: &str = include_str!("../recorded/version-1/from-app.jsonl");

/// The recorded messages of `text`, each with its line.
fn recorded<T: DeserializeOwned>(text: &str) -> Vec<(T, &str)> {
    let read =
        |line| (serde_json::from_str(line).unwrap_or_else(|why| panic!("{why}: {line}")), line);
    text.lines().map(read).collect()
}

fn written(message: &impl Serialize) -> String {
    serde_json::to_string(message).unwrap()
}

/// Words that only version 2 has, added to `shown`.
fn with_more(shown: Shown) -> Shown {
    let acts = vec![Act::Show { window: 1 }];
    Shown { stricter: Some(Stricter::AlwaysAsked), acts, by_prompt: true, ..shown }
}

#[test]
fn what_a_peer_of_version_1_says_is_read_and_said_back_as_it_wrote_it() {
    for (message, line) in recorded::<ToApp>(TO_APP) {
        assert_eq!(written(&message.in_version(1)), line);
    }
    for (message, line) in recorded::<FromApp>(FROM_APP) {
        assert_eq!(written(&message.in_version(1)), line);
    }
}

#[test]
fn an_app_of_version_1_is_told_nothing_that_it_does_not_know() {
    let mut met = 0;
    for (message, line) in recorded::<ToApp>(TO_APP) {
        let newer = match message {
            ToApp::Call(mut call) => {
                call.client.key = "7f".into();
                ToApp::Call(call)
            }
            ToApp::Run { call, said_yes_to, .. } => {
                ToApp::Run { call, said_yes_to, may_act: NonZeroU32::new(5) }
            }
            // The least that the person's stop asks of it.
            ToApp::Cancel { call } => ToApp::Hold { call },
            _ => continue,
        };
        met += 1;
        assert_eq!(newer.clone().in_version(VERSION), newer, "a newer app is told all of it");
        assert_eq!(written(&newer.in_version(1)), line);
    }
    assert_eq!(met, 4);
}

#[test]
fn a_service_of_version_1_is_told_nothing_that_it_does_not_know() {
    let mut met = 0;
    for (message, line) in recorded::<FromApp>(FROM_APP) {
        let newer = match message {
            FromApp::Ready { call, shown } => FromApp::Ready { call, shown: with_more(shown) },
            FromApp::Ended { call, end: End::Refused { .. }, touched } => {
                FromApp::Ended { call, end: End::Declined, touched }
            }
            FromApp::Ended { call, end: End::Managed { why, managed, shown }, touched } => {
                let end = End::Managed { why, managed, shown: with_more(shown) };
                FromApp::Ended { call, end, touched }
            }
            FromApp::Ask(mut ask) => {
                match &mut ask.held {
                    Held::Command { client, shown, .. } => {
                        client.key = "7f".into();
                        *shown = with_more(shown.clone());
                    }
                    Held::Link { client, .. } => client.key = "7f".into(),
                    Held::Marked { .. } => continue,
                    held => panic!("version 1 has no word for {held:?}"),
                }
                FromApp::Ask(ask)
            }
            _ => continue,
        };
        met += 1;
        assert_eq!(newer.clone().in_version(VERSION), newer, "a newer service is told all of it");
        assert_eq!(written(&newer.in_version(1)), line);
    }
    assert_eq!(met, 6);
}

#[test]
fn both_versions_count_the_same_digest_of_the_same_words() {
    let shown = recorded::<FromApp>(FROM_APP).into_iter().find_map(|(message, _)| match message {
        FromApp::Ready { call: 2, shown } => Some(shown),
        _ => None,
    });
    let yes: Option<Digest> =
        recorded::<ToApp>(TO_APP).into_iter().find_map(|(message, _)| match message {
            ToApp::Run { call: 2, said_yes_to, .. } => Some(said_yes_to),
            _ => None,
        });
    let (shown, yes) = (shown.unwrap(), yes.unwrap());
    assert_eq!(shown.digest(), yes);
    let newer = with_more(shown);
    assert_ne!(newer.digest(), yes);
    assert_eq!(newer.in_version(1).digest(), yes, "its card said no more than that");
}

#[test]
fn no_word_of_how_strict_a_call_is_means_what_the_manifest_says() {
    for (message, _) in recorded::<FromApp>(FROM_APP) {
        if let FromApp::Ready { shown, .. } = message {
            assert_eq!((shown.stricter, shown.by_prompt), (None, false));
            assert!(shown.acts.is_empty());
            assert!(shown.is_asked_whole(1, Go::Run));
        }
    }
}

#[test]
fn a_service_of_version_1_has_a_stricter_call_asked_about_only_where_it_shows_a_card() {
    let (shown, _) = recorded::<FromApp>(FROM_APP)
        .into_iter()
        .find_map(|(message, line)| match message {
            FromApp::Ready { shown, .. } => Some((shown, line)),
            _ => None,
        })
        .unwrap();
    let stricter = Shown { stricter: Some(Stricter::Reads), ..shown.clone() };
    let prompted = Shown { by_prompt: true, ..shown.clone() };
    let acts = Shown { acts: vec![Act::Show { window: 1 }], ..shown };
    for (shown, with_a_card) in [(stricter, true), (prompted, true), (acts, false)] {
        assert!(!shown.is_asked_whole(1, Go::Run), "{shown:?}");
        assert_eq!(shown.is_asked_whole(1, Go::Ask), with_a_card, "{shown:?}");
        assert!(shown.is_asked_whole(VERSION, Go::Run), "{shown:?}");
    }
}

#[test]
fn a_call_without_a_key_is_of_a_client_that_is_not_known_for_good() {
    let calls = recorded::<ToApp>(TO_APP);
    let ToApp::Call(call) = &calls[1].0 else { panic!("{:?}", calls[1]) };
    assert_eq!((call.client.key.as_str(), call.go), ("", Go::Run));
}
