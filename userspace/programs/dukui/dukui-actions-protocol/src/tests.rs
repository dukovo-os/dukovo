// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::collections::BTreeSet;

use consent::Act;
use serde_json::json;

use crate::frame::{FRAME_MAX, Fault, Frames, frame};
use crate::shown::Item;
use crate::{Call, Client, Digest, Go, Line, Piece, Shown, ToApp};

fn call(number: u64) -> ToApp {
    ToApp::Call(Call {
        call: number,
        client: Client { number: 1, name: "Terminal's client".into(), app: None, key: "7f".into() },
        action: "note.set-pinned".into(),
        arguments: json!({ "note": "7", "pinned": true }).as_object().unwrap().clone(),
        window: None,
        target: None,
        go: Go::Ask,
    })
}

#[test]
fn messages_are_read_wherever_the_stream_is_cut() {
    let sent = [call(1), ToApp::Cancel { call: 1 }, ToApp::EndMarks { marks: vec![3, 7] }, call(2)];
    let bytes: Vec<u8> = sent.iter().flat_map(|message| frame(message).unwrap()).collect();
    for step in [1, 3, 4, 5, 64, bytes.len()] {
        let mut frames = Frames::<ToApp>::default();
        let mut read = Vec::new();
        for part in bytes.chunks(step) {
            frames.take(part);
            while let Some(message) = frames.message().unwrap() {
                read.push(message);
            }
        }
        assert_eq!(read, sent, "in parts of {step}");
    }
}

#[test]
fn a_message_too_long_is_refused_before_it_is_kept() {
    let mut frames = Frames::<ToApp>::default();
    frames.take(&u32::try_from(FRAME_MAX + 1).unwrap().to_le_bytes());
    assert_eq!(frames.message(), Err(Fault::Long(FRAME_MAX + 1)));
    let long = ToApp::Complete {
        ask: 1,
        action: "note.text".into(),
        argument: "note".into(),
        typed: "x".repeat(FRAME_MAX),
    };
    assert!(matches!(frame(&long), Err(Fault::Long(_))));
}

#[test]
fn a_message_with_more_than_the_protocol_has_does_not_read() {
    for text in [r#"{"say":"cancel","call":1,"loud":true}"#, r#"{"say":"shout"}"#, "{"] {
        let mut frames = Frames::<ToApp>::default();
        frames.take(&u32::try_from(text.len()).unwrap().to_le_bytes());
        frames.take(text.as_bytes());
        assert!(matches!(frames.message(), Err(Fault::Unread(_))), "{text}");
    }
}

fn shown() -> Shown {
    Shown {
        says: vec![Piece::Words("Send ".into()), Piece::Name("Draft 3".into())],
        lines: vec![Line { label: "To".into(), value: "Bo".into() }],
        question: String::new(),
        items: vec![Item { kind: "DraftId".into(), id: "3".into(), name: "Draft 3".into() }],
        acts_on: None,
        stricter: None,
        acts: Vec::new(),
        by_prompt: false,
    }
}

#[test]
fn a_yes_is_to_what_the_card_said_and_to_nothing_near_it() {
    let said = shown().digest();
    assert_eq!(said, shown().digest());
    type Edit = fn(&mut Shown);
    let edits: [(&str, Edit); 10] = [
        ("a name that ends the words", |shown| {
            shown.says = vec![Piece::Words("Send Draft ".into()), Piece::Name("3".into())];
        }),
        ("a name written as words", |shown| {
            shown.says = vec![Piece::Words("Send ".into()), Piece::Words("Draft 3".into())];
        }),
        ("another value", |shown| shown.lines[0].value = "Al".into()),
        ("the line's label and value run together", |shown| {
            shown.lines[0] = Line { label: "ToB".into(), value: "o".into() };
        }),
        ("a question", |shown| shown.question = "Send it?".into()),
        ("another item of the same name", |shown| shown.items[0].id = "4".into()),
        ("another text of the draft", |shown| {
            shown.acts_on = Some(Digest::of(sha2::Sha256::default()));
        }),
        ("an act of the desktop's", |shown| shown.acts = vec![Act::Show { window: 1 }]),
        ("the same act for another window", |shown| shown.acts = vec![Act::Show { window: 2 }]),
        ("the trusted prompt in the card's place", |shown| shown.by_prompt = true),
    ];
    let mut digests = BTreeSet::from([said]);
    for (what, edit) in edits {
        let mut other = shown();
        edit(&mut other);
        assert!(digests.insert(other.digest()), "{what}");
    }
}

#[test]
fn a_yes_to_marks_is_to_those_marks_on_those_items() {
    let of = |marks: &[(u64, &str)]| Digest::of_marks(None, marks.iter().copied());
    let yes = of(&[(1, "Milk"), (2, "Bread")]);
    assert_eq!(of(&[(1, "Milk"), (2, "Bread")]), yes);
    for other in [&[(1, "Milk")][..], &[(1, "Milk"), (3, "Bread")], &[(1, "Milk"), (2, "Rye")]] {
        assert_ne!(of(other), yes, "{other:?}");
    }
    let opens = |address| Digest::of_marks(Some(address), [(1, "Milk"), (2, "Bread")]);
    assert_ne!(opens("https://example.org/a"), yes);
    assert_ne!(opens("https://example.org/a"), opens("https://example.org/b"));
    assert_ne!(Digest::of_link("https://example.org/a"), Digest::of_link("https://example.org/b"));
}
