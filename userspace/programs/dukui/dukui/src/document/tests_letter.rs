// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app the documents' tests run: letters of plain words, in files of a
//! kind of their own that hold everything, or as text, which holds no
//! emphasis.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{Autosave, Doc, DocChange, Document, DocumentError, Loaded, doc_changes};
use crate::access::Role;
use crate::command::Attributes;
use crate::controls::command_bar_of;
use crate::file::service::stand_in::StandIn;
use crate::menu::item;
use crate::opened::Opened;
use crate::print::{self, PrintJob};
use crate::testing::TestApp;
use crate::{
    App, Commands, Component, Cx, Element, FileKind, FileRef, IntoElement, Origin, Subscriptions,
    Text, TextDocument, col, subscriptions, text,
};

pub(super) const LETTER: FileKind = FileKind::named("application/x-test-letter").ending("letter");

/// A kind that letters are read from alone.
const NOTE: FileKind = FileKind::named("application/x-test-note").ending("note");

/// A letter. What it holds says how it behaves: one that begins as a script
/// does is saved by hand, a "secret" one has no versions, and a "<slow>" one
/// takes a while to write. The disk is full for "<full>" ones as text, and
/// for "<nowhere>" ones as anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Letter(pub(super) String);

impl Document for Letter {
    fn reads() -> Vec<FileKind> {
        vec![LETTER, FileKind::Text, NOTE]
    }

    fn writes() -> Vec<FileKind> {
        vec![LETTER, FileKind::Text.lossy()]
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Letter>, DocumentError> {
        if bytes == b"broken" {
            return Err(DocumentError::damaged());
        }
        let words = String::from_utf8_lossy(bytes);
        let lossy = matches!(words, std::borrow::Cow::Owned(_));
        Ok(Loaded::new(Letter(words.into_owned())).lossy(lossy))
    }

    fn write(&self, kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        if self.0.contains("<slow>") {
            // Longer than a busy computer keeps the test from its next step.
            std::thread::sleep(Duration::from_millis(400));
        }
        if self.0.contains("<nowhere>") || (self.0.contains("<full>") && *kind != LETTER) {
            return Err(std::io::Error::from(std::io::ErrorKind::StorageFull).into());
        }
        let words = if *kind == LETTER { self.0.clone() } else { self.0.replace('*', "") };
        Ok(words.into_bytes())
    }

    fn fits(&self, _kind: &FileKind) -> bool {
        !self.0.contains('*')
    }

    fn autosave(&self) -> Autosave {
        if self.0.starts_with("#!") { Autosave::Drafts } else { Autosave::Setting }
    }

    fn keeps_versions(&self) -> bool {
        !self.0.contains("secret")
    }

    fn begins_with(&self) -> Option<String> {
        Some(self.0.clone())
    }

    fn summary(&self) -> Option<Text> {
        Some(Text::data(&format!("{} words", self.0.split_whitespace().count())))
    }

    fn print_job(&self) -> Option<Box<dyn PrintJob>> {
        Some(Box::new(print::Text::new(&TextDocument::from(self.0.as_str()))))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Cmd {
    /// Writes this at the letter's end.
    Say(String),
    /// Has this be the letter, which takes a change back.
    Put(String),
    Told(DocChange),
}

impl Commands for Cmd {
    fn id(&self) -> &'static str {
        match self {
            Cmd::Say(_) => "letter.say",
            Cmd::Put(_) => "letter.put",
            Cmd::Told(_) => "letter.told",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Cmd::Say(_) => "Say more",
            Cmd::Put(_) => "Put",
            Cmd::Told(_) => "Told",
        }))
    }
}

/// The app's own component.
pub(super) struct Desk {
    letter: Doc<Letter>,
    told: Option<DocChange>,
}

impl Component for Desk {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        // The start of a long one says enough, and is soon laid out.
        let shown: String = self.letter.get().0.chars().take(500).collect();
        let told = self.told.map(|told| text(Text::data(&format!("told: {told:?}"))));
        col![
            command_bar_of(|bar| bar.push(item(Cmd::Say("!".to_owned())))),
            text(Text::data(&shown)),
            told,
        ]
        .into_element()
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Desk>) {
        match command {
            Cmd::Say(words) => {
                cx.undo(Cmd::Put(self.letter.get().0.clone()));
                self.letter.edit().0.push_str(&words);
            }
            Cmd::Put(words) => {
                let before = std::mem::replace(&mut self.letter.edit().0, words);
                cx.undo(Cmd::Put(before));
            }
            Cmd::Told(change) => self.told = Some(change),
        }
    }

    fn subscriptions(&self) -> Subscriptions<Cmd> {
        subscriptions![doc_changes(&self.letter, Cmd::Told)]
    }
}

/// The app, as its `main` describes it.
pub(super) fn app() -> App {
    App::new("org.example.letters").documents(|letter| Desk { letter, told: None })
}

/// The app, which the person opened their file at `path` with, that `docd`
/// serves, and where the app finds the file.
pub(super) fn opened_with(docd: &StandIn, path: &Path) -> (TestApp, PathBuf) {
    let ticket = docd.service.ticket(&[FileRef::at(path)], true).unwrap();
    let files = docd.service.take(ticket, true).unwrap();
    let served = files[0].path();
    let mut app = TestApp::new(app());
    app.open(Opened { files, ..Opened::default() }, Origin::Person);
    app.settle();
    (app, served)
}

/// Has the person write `words` at the end of the letter that shows.
pub(super) fn write(app: &mut TestApp, words: &str) {
    app.run(Cmd::Say(words.to_owned()));
    app.settle();
}

/// Presses the button called `name`.
pub(super) fn button(app: &mut TestApp, name: &str) {
    app.click(Role::Button, name);
    app.settle();
}

/// Presses `keys`, and waits for what they set going.
pub(super) fn press(app: &mut TestApp, keys: &str) {
    app.press(keys);
    app.settle();
}

/// The titles of the open windows, as a person reads them.
pub(super) fn titles(app: &mut TestApp) -> Vec<String> {
    let count = app.windows();
    let title = |n| app.window(n).title().replace(['\u{2068}', '\u{2069}'], "");
    (0..count).map(title).collect()
}

/// The window says something that has `words` in it.
#[track_caller]
pub(super) fn says(app: &mut TestApp, words: &str) {
    let all = app.all_said();
    assert!(all.contains(words), "{words:?} is not said in the window; it holds:\n{all}");
}

/// All that the window says.
pub(super) fn all(app: &mut TestApp) -> String {
    app.all_said()
}
