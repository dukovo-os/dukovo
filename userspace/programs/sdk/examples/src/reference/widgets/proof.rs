// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two versions of a text, by a poem that an editor went over.

use dukui::TextDocument;
use dukui::access::{Action, Role};
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::versions::{
    Side, Spaces, VersionChange, VersionLines, VersionOptions, VersionPart, Versions,
};

use crate::reference::roles;
use crate::shown;

const WRITTEN: &str = "\
The hound lay down
beside the fire
and dreamed of ships.

The wind went round
the sleeping house
and found no door.
";

const EDITED: &str = "\
The hound lay down
beside the fire
and dreamed of whales.

The wind went round
the sleeping house
and found a door.
";

struct Proof {
    versions: Versions,
    accepted: VersionLines,
    /// The line of the edited poem that the poet asks about.
    asked: Option<u32>,
    /// How many poems were left by.
    turned: u32,
}

#[derive(Commands)]
enum ProofCommand {
    /// Accepts lines, or no longer does.
    #[command(internal)]
    Accept(VersionLines, bool),
    /// Refuses all that changed in the verse that begins with this line.
    Refuse(u32),
    /// Asks the editor about a line.
    #[command(internal)]
    Ask(u32),
    /// Turns to the next poem or the one before.
    #[command(internal)]
    Turn(PastEnd),
}

/// A line as a command carries it.
fn number(line: usize) -> u32 {
    u32::try_from(line).unwrap_or(u32::MAX)
}

// ANCHOR: Versions
// ANCHOR: VersionOptions
// ANCHOR: Spaces
/// Compares the poem once, for every view that follows.
fn compared() -> Versions {
    let options = VersionOptions::new().spaces(Spaces::EndIgnored).lines_around(1);
    Versions::new(&TextDocument::from(WRITTEN), &TextDocument::from(EDITED), &options)
}
// ANCHOR_END: Spaces
// ANCHOR_END: VersionOptions
// ANCHOR_END: Versions

// ANCHOR: PartHeading
// ANCHOR: VersionPart
fn heading(part: &VersionPart) -> PartHeading<ProofCommand> {
    let first = number(part.new.start);
    PartHeading::new(t!("proof-verse", line = first + 1)).command(ProofCommand::Refuse(first))
}
// ANCHOR_END: VersionPart
// ANCHOR_END: PartHeading

// ANCHOR: VersionChange
/// The lines that are only in the edited poem.
fn new_lines(versions: &Versions) -> Vec<&str> {
    let lines = |change: &VersionChange| change.new.clone();
    let lines = versions.changes().iter().flat_map(lines);
    lines.filter_map(|line| versions.line(Side::New, line)).collect()
}
// ANCHOR_END: VersionChange

impl Default for Proof {
    fn default() -> Proof {
        Proof { versions: compared(), accepted: VersionLines::new(), asked: None, turned: 0 }
    }
}

impl Component for Proof {
    type Command = ProofCommand;

    fn view(&self) -> Element<ProofCommand> {
        // ANCHOR: diff_editor
        // ANCHOR: PastEnd
        // ANCHOR: Side
        let proof = diff_editor(&self.versions)
            .accessible_name(t!("proof-name"))
            .ticks(&self.accepted, t!("proof-accepted"), ProofCommand::Accept)
            .headings(heading)
            .on_choose(|_, lines| ProofCommand::Ask(number(lines.start)))
            .past_end(ProofCommand::Turn);
        match self.asked {
            Some(line) => proof.note(Side::New, line as usize, card(text(t!("proof-asks")))),
            None => proof,
        }
        // ANCHOR_END: Side
        // ANCHOR_END: PastEnd
        // ANCHOR_END: diff_editor
        .into_element()
    }

    fn run(&mut self, command: ProofCommand, _cx: &mut Cx<Self>) {
        match command {
            // ANCHOR: VersionLines
            ProofCommand::Accept(lines, on) => self.accepted.set(&lines, on),
            ProofCommand::Refuse(first) => {
                let parts = self.versions.parts();
                if let Some(part) = parts.iter().find(|part| number(part.new.start) == first) {
                    self.accepted.set(&self.versions.changed_lines(part), false);
                }
            }
            // ANCHOR_END: VersionLines
            ProofCommand::Ask(line) => self.asked = Some(line),
            ProofCommand::Turn(PastEnd::Next) => self.turned += 1,
            ProofCommand::Turn(PastEnd::Previous) => self.turned = self.turned.saturating_sub(1),
        }
    }
}

#[dukui::preview]
fn diff_editor_picture() -> App {
    shown(Proof::default, 420.0, 260.0)
}

#[test]
fn the_edited_lines_are_known() {
    assert_eq!(new_lines(&compared()), ["and dreamed of whales.", "and found a door."]);
}

#[test]
fn a_verse_is_accepted_and_refused_as_a_whole() {
    let mut app = TestApp::showing(Proof::default());
    let words = "Line 3, added, and dreamed of whales.";
    app.within(Role::Heading, "From line 2")
        .find(Role::CheckBox, "From line 2")
        .perform(Action::Default);
    app.expect(Role::ListItem, &format!("{words}, accepted"));
    app.run(ProofCommand::Refuse(1));
    app.expect_none(Role::ListItem, &format!("{words}, accepted"));
}

#[test]
fn two_versions_are_read_as_a_list() {
    let mut app = TestApp::new(diff_editor_picture());
    roles::hold(&mut app, &[("diff_editor", Role::List, "What the editor changed")]);
}
