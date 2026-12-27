// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What dukui-documents(7) and the guide to documents show, by a list of what
//! to pack.

use std::time::Duration;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::print::PrintJob;
use dukui::testing::TestApp;
use dukui::{
    Doc, DocChange, DocState, Document, DocumentError, FileKind, Loaded, StartPage, doc_changes,
};

// ANCHOR: document
/// What goes into the bag.
#[derive(Clone, Default)]
struct Packing {
    things: Vec<Thing>,
}

#[derive(Clone)]
struct Thing {
    name: String,
    packed: bool,
}

const PACKING: FileKind = FileKind::named("application/x-packing").ending("packing");

impl Document for Packing {
    fn reads() -> Vec<FileKind> {
        vec![PACKING, FileKind::Text]
    }

    fn writes() -> Vec<FileKind> {
        vec![PACKING, FileKind::Text.lossy()]
    }

    fn fits(&self, _kind: &FileKind) -> bool {
        !self.things.iter().any(|thing| thing.packed)
    }

    fn read(bytes: &[u8], _kind: &FileKind) -> Result<Loaded<Packing>, DocumentError> {
        let words = std::str::from_utf8(bytes).map_err(|_| DocumentError::damaged())?;
        let things = words.lines().map(|line| match line.strip_prefix("[x] ") {
            Some(name) => Thing { name: name.to_owned(), packed: true },
            None => Thing { name: line.to_owned(), packed: false },
        });
        Ok(Loaded::new(Packing { things: things.collect() }))
    }

    fn write(&self, kind: &FileKind) -> Result<Vec<u8>, DocumentError> {
        let line = |thing: &Thing| {
            let mark = if thing.packed && *kind == PACKING { "[x] " } else { "" };
            format!("{mark}{}", thing.name)
        };
        Ok(self.things.iter().map(line).collect::<Vec<_>>().join("\n").into_bytes())
    }

    fn begins_with(&self) -> Option<String> {
        Some(self.things.first()?.name.clone())
    }

    fn summary(&self) -> Option<Text> {
        Some(t!("bag-things", count = self.things.len()))
    }

    fn print_job(&self) -> Option<Box<dyn PrintJob>> {
        let things = self.things.clone();
        Some(Box::new(print::View::new(move |_: &Paper| {
            col(things.iter().map(|thing| text(Text::data(&thing.name))))
        })))
    }
}
// ANCHOR_END: document

// ANCHOR: window
struct PackingWindow {
    packing: Doc<Packing>,
    /// The thing whose row is chosen.
    chosen: usize,
}

#[derive(Commands)]
#[commands(prefix = "bag")]
enum PackingCommand {
    /// Adds a pair of socks.
    AddSocks,
    #[command(internal)]
    TakeOut,
    /// Marks a thing as packed.
    Pack {
        thing: String,
        #[value]
        packed: bool,
    },
    #[command(internal)]
    Replaced(DocChange),
}

impl Component for PackingWindow {
    type Command = PackingCommand;

    fn view(&self) -> Element<PackingCommand> {
        let packing = self.packing.get();
        let rows = packing.things.iter().map(|thing| {
            let name = thing.name.clone();
            toggle(thing.packed, move |packed| PackingCommand::Pack { thing: name.clone(), packed })
        });
        col![col(rows), button(PackingCommand::AddSocks)].padding(Space::Margin)
    }

    fn run(&mut self, command: PackingCommand, cx: &mut Cx<Self>) {
        match command {
            PackingCommand::AddSocks => {
                let socks = Thing { name: "Socks".to_owned(), packed: false };
                self.packing.edit().things.push(socks);
                cx.undo(PackingCommand::TakeOut);
            }
            PackingCommand::TakeOut => {
                self.packing.edit().things.pop();
                cx.undo(PackingCommand::AddSocks);
            }
            PackingCommand::Pack { thing, packed } => {
                for its in self.packing.edit().things.iter_mut().filter(|its| its.name == thing) {
                    its.packed = packed;
                }
                cx.undo(PackingCommand::Pack { thing, packed: !packed });
            }
            PackingCommand::Replaced(_) => {
                let last = self.packing.get().things.len().saturating_sub(1);
                self.chosen = self.chosen.min(last);
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<PackingCommand> {
        subscriptions![doc_changes(&self.packing, PackingCommand::Replaced)]
    }
}
// ANCHOR_END: window

// ANCHOR: app
fn packing() -> App {
    App::new("org.example.packing")
        .documents(|packing: Doc<Packing>| PackingWindow { packing, chosen: 0 })
}
// ANCHOR_END: app

// ANCHOR: start
fn with_a_start_page() -> App {
    packing().start_page(|| Window::new(StartPage::new()).size(640.0, 380.0))
}
// ANCHOR_END: start

// ANCHOR: test
#[test]
fn a_list_is_saved_by_itself() {
    let mut app = TestApp::new(packing());
    let file = app.open_document("lake.packing", "Tent");
    app.click(Role::CheckBox, "Tent");
    assert_eq!(app.window(0).doc_state(), DocState::Edited);
    app.advance(Duration::from_secs(3));
    assert_eq!(file.bytes(), b"[x] Tent");
}
// ANCHOR_END: test

#[test]
fn text_cannot_hold_what_is_packed() {
    let mut app = TestApp::new(packing());
    let file = app.open_document("lake.txt", "Tent");
    app.click(Role::Button, "Add socks");
    app.click(Role::CheckBox, "Tent");
    app.advance(Duration::from_secs(3));
    app.expect(Role::Button, "Keep TXT");
    assert_eq!(file.bytes(), b"Tent", "nothing is left out unless the person says so");
}

#[test]
fn another_program_s_change_shows() {
    let mut app = TestApp::new(packing());
    let file = app.open_document("lake.packing", "Tent");
    file.write("Tent\nCanoe");
    app.settle();
    app.expect(Role::CheckBox, "Canoe");
}

#[test]
fn it_begins_with_what_was_open_last() {
    let mut app = TestApp::new(with_a_start_page());
    app.expect(Role::Button, "New document");
}

/// What the page shows is what is built here, line for line.
#[test]
fn the_manual_page_shows_this_code() {
    let page = include_str!("../../../../../../docs/man/dukui-documents.7.scd");
    let letters = include_str!("../reference/files/letters.rs");
    super::shows_only(page, &[include_str!("documents.rs"), letters].concat());
}
