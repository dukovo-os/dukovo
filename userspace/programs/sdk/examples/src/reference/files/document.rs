// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text the person edits, by a page of the journal.

use dukui::access::Role;
use dukui::document::EditError;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Edit, EditKind, TextDocument};

use crate::shown;

struct Page {
    words: TextDocument,
}

#[derive(Commands)]
enum PageCommand {
    #[command(internal)]
    Write(Edit),
}

impl Component for Page {
    type Command = PageCommand;

    fn view(&self) -> Element<PageCommand> {
        // ANCHOR: TextDocument
        let lines = self.words.lines().len();
        col![
            text_editor(&self.words, PageCommand::Write).accessible_name(t!("page-words")),
            text(t!("page-lines", count = lines)),
        ]
        // ANCHOR_END: TextDocument
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: PageCommand, _cx: &mut Cx<Self>) {
        // ANCHOR: Edit
        let PageCommand::Write(edit) = command;
        // A range outside the document is refused and changes nothing.
        if let Err(error) = self.words.apply(edit) {
            eprintln!("an edit of the page was refused: {error}");
        }
        // ANCHOR_END: Edit
    }
}

fn page() -> Page {
    let mut words = TextDocument::new();
    let first = words.apply(Edit::replace(0..0, "Arrived at noon.\nThe sea is calm."));
    assert!(first.is_ok());
    Page { words }
}

#[dukui::preview]
fn text_document_picture() -> App {
    shown(page, 280.0, 200.0)
}

#[test]
fn a_typed_line_is_counted() {
    let mut app = TestApp::showing(page());
    app.expect(Role::Label, "2 lines");
    app.click(Role::TextField, "Page");
    app.press("Ctrl+End");
    app.press("Enter");
    app.expect(Role::Label, "3 lines");
}

#[test]
fn an_edit_past_the_end_is_refused() {
    let mut words = TextDocument::new();
    // ANCHOR: EditError
    let refused = words.apply(Edit::replace(4..9, "noon"));
    assert!(matches!(refused, Err(EditError::Outside { len: 0, .. })));
    // ANCHOR_END: EditError
}

#[test]
fn a_change_of_an_app_s_own_replaces_a_range() -> Result<(), EditError> {
    let mut words = page().words;
    // ANCHOR: EditKind
    let edit = Edit::replace(0..7, "Landed");
    assert_eq!(edit.kind(), EditKind::Replace);
    // ANCHOR_END: EditKind
    words.apply(edit)?;
    assert_eq!(words.line(0).as_deref(), Some("Landed at noon."));
    Ok(())
}
