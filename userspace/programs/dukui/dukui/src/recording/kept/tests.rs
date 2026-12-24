// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What each kind of field of an internal command is in a recording, and
//! that the command is the same again.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use super::{Unfit, Unkept};
use crate::document::{Edit, EditKind};
use crate::image::{Alpha, Image};
use crate::task::TaskEnd;
use crate::{
    Carried, Commands, DateTime, FileError, FileRef, Keys, NotificationEvent, PermissionState,
    Secret, SystemEvent, Text, Url,
};

/// A type of an app's, which serde writes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Note {
    title: String,
    pinned: bool,
}

/// Another, which nothing writes.
#[derive(Clone, Debug, PartialEq)]
struct Handle(u32);

/// An app's own name for the results of its files.
mod files {
    pub(super) type Result<T> = std::result::Result<T, crate::FileError>;
}

#[derive(Commands)]
#[commands(prefix = "kept")]
enum Kept {
    #[command(internal)]
    Nothing,
    #[command(internal)]
    Loaded(Result<Vec<Note>, FileError>),
    #[command(internal)]
    Named { note: Note, shared: Arc<Note>, boxed: Box<Note>, maybe: Option<Option<Note>> },
    #[command(internal)]
    ByAlias(files::Result<(Note, u32)>),
    #[command(internal)]
    Typed(Edit),
    #[command(internal)]
    Ended(TaskEnd),
    #[command(internal)]
    Heard(SystemEvent, PermissionState),
    #[command(internal)]
    Answered(NotificationEvent),
    #[command(internal)]
    Values { keys: Keys<u32>, url: Url, at: DateTime, wait: Duration, all: BTreeMap<String, u32> },
    #[command(internal)]
    File(Option<FileRef>),
    #[command(internal)]
    Bytes(Vec<u8>),
    #[command(internal)]
    Drawn(Carried<Result<(String, Image), Text>>),
    #[command(internal)]
    Failed(Carried<std::io::Error>),
    #[command(internal)]
    Said(Text),
    #[command(internal)]
    Hidden(Secret),
    #[command(internal)]
    Moved(Carried<Vec<Note>>),
    #[command(internal)]
    Held(Handle),
    #[command(internal)]
    HeldOr(Result<Handle, String>),
}

fn note(title: &str) -> Note {
    Note { title: title.to_owned(), pinned: true }
}

/// The command as it comes out of a recording's text.
fn again(command: &Kept) -> Kept {
    let text = command.write_down().unwrap().to_string();
    let form: Json = serde_json::from_str(&text).unwrap();
    Kept::read_down(command.id(), &form).unwrap()
}

#[test]
fn each_kind_of_field_comes_back_as_it_was() {
    let refused = || FileError::from(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    let commands = [
        Kept::Nothing,
        Kept::Loaded(Ok(vec![note("one"), note("two")])),
        Kept::Loaded(Err(refused())),
        Kept::Named {
            note: note("one"),
            shared: Arc::new(note("two")),
            boxed: Box::new(note("three")),
            maybe: Some(None),
        },
        Kept::Named {
            note: note("one"),
            shared: Arc::new(note("two")),
            boxed: Box::new(note("three")),
            maybe: None,
        },
        Kept::ByAlias(Ok((note("one"), 3))),
        Kept::Typed(Edit::new(vec![(1..4, "a\u{e9}".to_owned())], EditKind::Typing, true)),
        Kept::Ended(TaskEnd::Replaced),
        Kept::Ended(TaskEnd::Canceled(Text::data("Enough."))),
        Kept::Heard(SystemEvent::Sleep, PermissionState::GrantedOnce),
        Kept::Answered(NotificationEvent::Pressed {
            id: Some(("message", 7_u32).into()),
            action: Some("mail.read".to_owned()),
        }),
        Kept::Answered(NotificationEvent::Pressed { id: None, action: None }),
        Kept::Answered(NotificationEvent::Replied { id: None, text: "Yes.".to_owned() }),
        Kept::Answered(NotificationEvent::Closed { id: "backup".into() }),
        Kept::Answered(NotificationEvent::Refused {
            id: Some("backup".into()),
            error: crate::Error::new("It has too many buttons.", "InvalidArgs"),
        }),
        Kept::Values {
            keys: [3, 1, 2].into_iter().collect(),
            url: "https://example.org/a?b=c".parse().unwrap(),
            at: "2026-12-24T10:20:30.123456789Z".parse().unwrap(),
            wait: Duration::from_millis(1500),
            all: BTreeMap::from([("one".to_owned(), 1)]),
        },
        Kept::File(Some(FileRef::chosen("/users/ann/Plan.txt".into()))),
        Kept::File(None),
        Kept::Bytes(vec![0, 15, 16, 255]),
        Kept::Said(Text::message("kept-said").arg("count", 3).arg("name", "Ann")),
    ];
    for command in commands {
        assert_eq!(again(&command), command);
    }
}

#[test]
fn a_picture_keeps_its_pixels_unless_it_is_a_huge_one() {
    let drawn = |width: u16, height: u16| {
        let pixels = [200, 100, 50, 255, 0, 0, 0, 0].repeat(usize::from(width / 2));
        let image = Image::new(width, height, pixels.repeat(height.into()), Alpha::Straight);
        Kept::Drawn(Carried::new(Ok(("red.png".to_owned(), image.unwrap()))))
    };
    let taken = |command: Kept| {
        let Kept::Drawn(drawn) = command else { panic!() };
        drawn.into_inner().unwrap()
    };
    let (name, image) = taken(again(&drawn(4, 3)));
    assert_eq!((name.as_str(), image.width(), image.height()), ("red.png", 4, 3));
    assert_eq!(image.drawn_pixels(), taken(drawn(4, 3)).1.drawn_pixels());
    let Unkept(kind) = drawn(4098, 4096).write_down().unwrap_err();
    assert_eq!(kind, "a picture of more than 16 million pixels");
}

#[test]
fn an_error_of_the_system_s_keeps_its_kind() {
    let refused = std::io::Error::from_raw_os_error(13);
    let Kept::Failed(error) = again(&Kept::Failed(refused.into())) else { panic!() };
    assert_eq!(error.into_inner().kind(), std::io::ErrorKind::PermissionDenied);
    let ours = std::io::Error::other("the line broke");
    let Kept::Failed(error) = again(&Kept::Failed(ours.into())) else { panic!() };
    assert_eq!(error.into_inner().to_string(), "the line broke");
}

#[test]
fn a_secret_is_kept_as_an_empty_one() {
    let hidden = Kept::Hidden(Secret::new("hunter2"));
    assert!(!hidden.write_down().unwrap().to_string().contains("hunter2"));
    let Kept::Hidden(secret) = again(&hidden) else { panic!() };
    assert!(secret.is_empty());
}

#[test]
fn what_is_carried_is_looked_at_and_not_taken() {
    let carried = Carried::new(vec![note("one")]);
    let moved = Kept::Moved(carried.clone());
    let Kept::Moved(twin) = again(&moved) else { panic!() };
    assert_eq!(twin.into_inner(), [note("one")]);
    assert_eq!(carried.into_inner(), [note("one")]);
    assert_eq!(moved.write_down(), Err(Unkept("a value that was taken already")));
}

#[test]
fn a_type_with_no_form_is_named() {
    let Unkept(kind) = Kept::Held(Handle(3)).write_down().unwrap_err();
    assert!(kind.ends_with("::Handle"), "{kind}");
    assert!(Kept::HeldOr(Ok(Handle(3))).write_down().is_err());
    // Only what the field holds counts.
    let failed = Kept::HeldOr(Err("gone".to_owned()));
    assert_eq!(again(&failed), failed);
}

#[test]
fn what_does_not_fit_the_command_says_why() {
    let named = |form: Json| Kept::read_down("kept.named", &form).unwrap_err();
    let one = json!({ "title": "one", "pinned": true });
    let more = named(json!({ "note": one, "shared": one, "maybe": null }));
    assert_eq!(more, Unfit::Missing("boxed".to_owned()));
    let other = named(json!({ "note": 3, "shared": one, "boxed": one, "maybe": null }));
    assert_eq!(other, Unfit::Other);
    assert_eq!(Kept::read_down("kept.renamed", &Json::Null), Err(Unfit::NoCommand));
    // What the command takes no more is passed over.
    let less = Kept::read_down("kept.nothing", &json!({ "was": 3 }));
    assert_eq!(less, Ok(Kept::Nothing));
}
