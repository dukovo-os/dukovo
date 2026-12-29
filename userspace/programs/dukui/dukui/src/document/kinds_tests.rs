// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Documents whose kinds of file hold more or less than one another: an
//! album, all of which only a package holds, and a page in an old encoding,
//! which does not spell every letter.

use std::cell::Cell;
use std::time::Duration;

use super::package::PackageWriter;
use super::tests_letter::{all, button, press, says, titles};
use super::{Doc, Document, DocumentError, Edit, Encoding, LineEnding, Loaded, TextDocument};
use crate::access::Role;
use crate::command::Attributes;
use crate::print::{self, PrintJob};
use crate::testing::{Ending, TestApp};
use crate::{App, Commands, Component, Cx, DocState, Element, FileKind, IntoElement, Text, text};

const ALBUM: FileKind = FileKind::named("application/x-test-album").ending("album").package();

/// Past the pause after which a change is written.
const PAUSE: Duration = Duration::from_secs(3);

thread_local! {
    /// How often a page was asked for its print job.
    static JOBS: Cell<u32> = const { Cell::new(0) };
}

/// Pictures with a few words, which are all that a text holds of it.
#[derive(Clone, Default)]
struct Album {
    words: String,
    pictures: u8,
}

impl Document for Album {
    fn reads() -> Vec<FileKind> {
        vec![ALBUM, FileKind::Text]
    }

    fn writes() -> Vec<FileKind> {
        vec![ALBUM, FileKind::Text.lossy()]
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Album>, DocumentError> {
        let words = String::from_utf8_lossy(bytes).into_owned();
        Ok(Loaded::new(Album { words, pictures: 0 }))
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        Ok(self.words.clone().into_bytes())
    }

    fn write_package(
        &self,
        writer: &mut PackageWriter,
        _kind: &FileKind,
    ) -> Result<(), DocumentError> {
        writer.write("words", self.words.as_bytes())?;
        writer.write("pictures", &[self.pictures])?;
        Ok(())
    }
}

/// A page of plain text, which goes back into its file in the encoding it
/// came in.
#[derive(Clone)]
struct Page {
    words: TextDocument,
    encoding: Encoding,
}

impl Default for Page {
    fn default() -> Page {
        Page { words: TextDocument::new(), encoding: Encoding::Utf8 }
    }
}

impl Document for Page {
    fn reads() -> Vec<FileKind> {
        vec![FileKind::Text]
    }

    fn writes() -> Vec<FileKind> {
        vec![FileKind::Text]
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Page>, DocumentError> {
        let read = TextDocument::decode(bytes);
        let encoding = read.encoding();
        Ok(Loaded::new(Page { words: read.into_document(), encoding }))
    }

    fn write(&self, _kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        let bytes = self.words.encode(self.encoding, LineEnding::Mixed);
        bytes.map_err(DocumentError::from)
    }

    fn print_job(&self) -> Option<Box<dyn PrintJob>> {
        JOBS.set(JOBS.get() + 1);
        (!self.words.is_empty()).then(|| Box::new(print::Text::new(&self.words)) as _)
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Cmd {
    AddPicture,
    Type(&'static str),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::AddPicture => "kinds.add-picture",
            Cmd::Type(_) => "kinds.type",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Change"))
    }
}

/// The view of an album.
struct Shelf(Doc<Album>);

impl Component for Shelf {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        text(Text::data(&self.0.get().words)).into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Shelf>) {
        match command {
            Cmd::AddPicture => self.0.edit().pictures += 1,
            Cmd::Type(words) => self.0.edit().words.push_str(words),
        }
    }
}

/// The view of a page.
struct Sheet(Doc<Page>);

impl Component for Sheet {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        text(Text::data(&self.0.get().words.to_string())).into_element()
    }

    fn run(&mut self, command: Cmd, _cx: &mut Cx<Sheet>) {
        if let Cmd::Type(words) = command {
            let mut page = self.0.edit();
            let end = page.words.len();
            page.words.apply(Edit::replace(end..end, words)).unwrap();
        }
    }
}

fn albums() -> App {
    App::new("org.example.albums").documents(Shelf)
}

fn pages() -> App {
    App::new("org.example.pages").documents(Sheet)
}

/// Has the person make `change`.
fn change(app: &mut TestApp, change: Cmd) {
    app.run(change);
    app.settle();
}

#[test]
fn an_untitled_document_of_which_another_kind_holds_nothing_is_asked_about() {
    let mut app = TestApp::new(albums());
    change(&mut app, Cmd::AddPicture);
    app.window(0).close();
    app.settle();
    assert_eq!(app.windows(), 1);
    app.expect(Role::AlertDialog, "Keep this before you close it?");
    button(&mut app, "Back");
    // The window is not taken for an empty one, which another file is given.
    app.open_document("Trip.txt", "Dear lake");
    assert_eq!(titles(&mut app).len(), 2);

    drop(app);
    let mut app = TestApp::new(albums());
    app.window(0).close();
    app.settle();
    assert_eq!(app.windows(), 0, "nothing is in it");
}

#[test]
fn a_file_in_an_old_encoding_stays_in_it_after_the_app_ends_until_the_person_saves() {
    let mut app = TestApp::new(pages());
    let trip = app.open_document("Trip.txt", b"caf\xe9");
    change(&mut app, Cmd::Type("ă"));
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), b"caf\xe9", "the encoding does not spell it");
    for ending in [Ending::Crash, Ending::SignOut] {
        app = app.restarted(ending, pages());
        app.settle();
        change(&mut app, Cmd::Type("!"));
        app.advance(PAUSE);
        says(&mut app, "It gets another one only when you press Save.");
        assert_eq!(trip.bytes(), b"caf\xe9");
        assert_eq!(app.window(0).doc_state(), DocState::Edited);
    }
    press(&mut app, "Ctrl+S");
    assert_eq!(trip.bytes(), "\u{feff}caféă!!".as_bytes());
    change(&mut app, Cmd::Type("?"));
    app.advance(PAUSE);
    assert_eq!(trip.bytes(), "\u{feff}caféă!!?".as_bytes(), "the person chose it");
    assert!(!all(&mut app).contains("It gets another one"));
}

#[test]
fn whether_there_is_something_to_print_is_asked_once_for_each_change() {
    let mut app = TestApp::new(pages());
    let asked = |app: &mut TestApp| {
        JOBS.set(0);
        for _ in 0..3 {
            press(app, "Ctrl+Shift+P");
            press(app, "Escape");
        }
        JOBS.get()
    };
    assert!(asked(&mut app) <= 1);
    change(&mut app, Cmd::Type("Dear lake"));
    assert_eq!(asked(&mut app), 1);
}
