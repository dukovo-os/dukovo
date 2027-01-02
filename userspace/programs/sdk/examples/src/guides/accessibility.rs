// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The accessibility guide, by a list of pinned notes.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Board {
    notes: Vec<String>,
    draft: String,
    pinned: bool,
}

impl Default for Board {
    fn default() -> Board {
        let notes = vec!["Water the ferns".to_owned(), "Book the ferry".to_owned()];
        Board { notes, draft: String::new(), pinned: false }
    }
}

#[derive(Commands)]
#[commands(prefix = "pinned")]
enum PinnedCommand {
    /// Types the text of a new note.
    #[command(view)]
    SetDraft(String),
    /// Adds the note typed.
    Add,
    /// Pins the newest note, or unpins it.
    SetPinned(bool),
}

impl Component for Board {
    type Command = PinnedCommand;

    fn view(&self) -> Element<PinnedCommand> {
        // ANCHOR: names
        let field = text_field(&self.draft, PinnedCommand::SetDraft)
            .on_submit(PinnedCommand::Add)
            .placeholder(t!("pinned-new"))
            .accessible_name(t!("pinned-new"));
        let newest = self.notes.last().map(|note| {
            row![
                self.pinned.then(|| icon("pin", t!("pinned-mark"))),
                // ANCHOR: live
                text(Text::data(note)).description(t!("pinned-newest")).live(Politeness::Polite),
                // ANCHOR_END: live
            ]
        });
        // ANCHOR_END: names
        let entry = row![field.width(Length::Fill), button(PinnedCommand::Add)];
        col![entry, newest, toggle(self.pinned, PinnedCommand::SetPinned)].padding(Space::Margin)
    }

    // ANCHOR: announce
    fn run(&mut self, command: PinnedCommand, cx: &mut Cx<Self>) {
        match command {
            PinnedCommand::SetDraft(draft) => self.draft = draft,
            PinnedCommand::Add => {
                self.notes.push(std::mem::take(&mut self.draft));
                cx.announce(t!("pinned-added", count = self.notes.len()));
            }
            PinnedCommand::SetPinned(pinned) => self.pinned = pinned,
        }
    }
    // ANCHOR_END: announce
}

// ANCHOR: motion
/// How long a passing hint stays: longer for a person who asks for more time.
fn hint_time() -> Duration {
    system::accessibility().timeout(Duration::from_secs(5))
}

/// Whether the board may slide a new note into place.
fn may_slide() -> bool {
    !system::accessibility().reduce_motion()
}
// ANCHOR_END: motion

#[dukui::preview]
fn names_picture() -> App {
    shown(|| Board { pinned: true, ..Board::default() }, 360.0, 160.0)
}

// ANCHOR: check
#[test]
fn the_board_passes_the_accessibility_check() {
    let mut app = TestApp::showing(Board::default());
    app.check_accessibility();
    app.click(Role::CheckBox, "Pinned");
    app.expect(Role::Image, "Pinned to the top");
    app.check_accessibility();
}
// ANCHOR_END: check

#[test]
fn a_new_note_is_listed() {
    let mut app = TestApp::showing(Board::default());
    app.click(Role::TextField, "New note");
    app.type_text("Buy stamps");
    app.press("Enter");
    app.expect(Role::Label, "Buy stamps");
    assert!(may_slide());
    assert_eq!(hint_time(), Duration::from_secs(5));
}
