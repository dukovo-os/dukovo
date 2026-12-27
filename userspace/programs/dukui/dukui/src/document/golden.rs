// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures of what DukUI puts around a document: its messages, the sheet of
//! its title, the question before it closes, its earlier versions and the
//! page an app starts with.

use std::time::Duration;

use super::tests_letter::{app, press, write};
use crate::StartPage;
use crate::access::Role;
use crate::prelude::Scheme;
use crate::testing::{Direction, Ending, TestApp, TestFile, Variants};

/// The three schemes, large text, and from right to left.
fn looks() -> Variants {
    Variants::SCHEMES
        .union(Variants::one(Scheme::Dark, 200, Direction::LeftToRight))
        .union(Variants::one(Scheme::Dark, 100, Direction::RightToLeft))
}

/// The app with a file of this name open, in a window of this size.
fn open(name: &str, bytes: &[u8], width: u32, height: u32) -> (TestApp, TestFile) {
    let mut app = TestApp::new(app());
    let file = app.open_document(name, bytes);
    app.resize(width, height);
    app.settle();
    (app, file)
}

#[test]
fn a_change_of_each_side() {
    let (mut app, trip) = open("Trip.letter", b"Leave Friday after four.", 640, 320);
    write(&mut app, "!");
    trip.write("Leave Saturday.");
    app.advance(Duration::from_secs(3));
    app.settle();
    app.snapshot_in("document_conflict", looks());
}

#[test]
fn the_other_messages() {
    let words = b"Leave Friday after four.";
    let (mut app, trip) = open("Trip.letter", words, 640, 160);
    trip.write("Leave Saturday.");
    app.settle();
    app.snapshot("document_reloaded");
    trip.remove();
    app.settle();
    app.snapshot("document_gone");
    drop(app);

    let (mut app, _notes) = open("old notes.letter", b"Leave \xff Friday", 640, 160);
    app.snapshot("document_letters");
    drop(app);

    let (mut app, _sign) = open("sign.txt", words, 640, 160);
    write(&mut app, "*now*");
    app.advance(Duration::from_secs(3));
    app.settle();
    app.snapshot("document_kind");
}

#[test]
fn the_sheet_of_the_title() {
    let (mut app, _trip) = open("Trip.letter", b"Leave Friday after four.", 640, 360);
    app.window(0).press_title();
    app.settle();
    app.snapshot_in("document_title", looks());
}

#[test]
fn the_question_before_it_closes() {
    let mut app = TestApp::new(app());
    app.resize(640, 360);
    write(&mut app, "Things to ask the ferry company");
    app.window(0).close();
    app.settle();
    app.snapshot_in("document_closing", looks());
}

#[test]
fn the_earlier_versions() {
    let (mut app, trip) = open("Trip.letter", b"Leave Friday after four.", 900, 480);
    app.keep_hourly_version(&trip);
    for words in [" Bring the blue tent.", " And Duke's bed.", " Dana drives."] {
        write(&mut app, words);
        press(&mut app, "Ctrl+S");
        app.advance(Duration::from_hours(4));
    }
    app.run(super::commands::Cmd::Revert);
    app.settle();
    app.click(Role::Button, "Older");
    app.settle();
    app.snapshot_in("document_versions", looks());
}

#[test]
fn the_page_an_app_starts_with() {
    let start = || app().start_page(StartPage::new);
    let mut app = TestApp::new(start());
    app.resize(640, 420);
    app.settle();
    app.snapshot("document_start_empty");
    let _trip = app.open_document("Trip.letter", "Leave Friday after four.");
    app.window(0).close();
    let mut app = app.restarted(Ending::Quit, start());
    app.resize(640, 420);
    app.expect(Role::ListItem, "Trip.letter");
    app.snapshot_in("document_start", looks());
}
