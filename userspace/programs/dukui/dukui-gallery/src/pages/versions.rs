// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two versions of a text on the Editor of code page: in one column, with
//! lines to choose and a note, and side by side.

use dukui::prelude::*;
use dukui::versions::{Side, VersionLines, VersionOptions, VersionPart, Versions};
use dukui::{Decorations, TextDocument};

use crate::code::LookCommand;

use super::shown;
use super::source::colors;

const OLD: &str = "\
//! The laps of a race.

/// Runs the race.
fn race(hounds: &[Hound]) -> Order {
    let start = Instant::now();
    let laps = 3;
    for hound in hounds {
        hound.run(laps);
    }
    Order::of(hounds, start)
}

/// The fastest of them.
fn fastest(order: &Order) -> &Hound {
    order.first()
}

/// A nap between two laps.
fn rest(laps: u32) {
    nap(laps * MINUTE);
    drink(WATER);
}
";

const NEW: &str = "\
//! The laps of a race.

/// Runs the race.
fn race(hounds: &[Hound], laps: u32) -> Order {
    let start = Instant::now();
    for hound in hounds {
        hound.run(laps);
        hound.cheer();
    }
    Order::of(hounds, start)
}

/// The fastest of them.
fn fastest(order: &Order) -> &Hound {
    order.first()
}

/// A nap between two laps.
fn rest(laps: u32) {
    nap(laps * HOUR);
    drink(WATER);
}
";

/// The line that the note is about, counted from 0.
const NAP: usize = 19;

pub struct TwoVersions {
    versions: Versions,
    old: Decorations,
    new: Decorations,
    taken: VersionLines,
    note: bool,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum VersionsCommand {
    /// Takes lines along, or leaves them.
    #[command(internal)]
    Take(VersionLines, bool),
    /// Leaves all lines of the part that begins with this line.
    Leave(u32),
    /// Opens the note, or closes it.
    Note,
    /// Opens the note about a line that was chosen.
    #[command(internal)]
    About,
}

impl Default for TwoVersions {
    // ANCHOR: versions
    fn default() -> TwoVersions {
        let (old, new) = (TextDocument::from(OLD), TextDocument::from(NEW));
        let versions = Versions::new(&old, &new, &VersionOptions::new());
        let taken = VersionLines::all_changed(&versions);
        TwoVersions { versions, old: colors(&old), new: colors(&new), taken, note: true }
    }
    // ANCHOR_END: versions
}

/// The line that `part` begins with, as a person counts them.
fn begins(part: &VersionPart) -> u32 {
    u32::try_from(part.old.start + 1).unwrap_or(u32::MAX)
}

/// The heading of a part: the function it is in.
fn heading(part: &VersionPart) -> PartHeading<VersionsCommand> {
    let function = if part.old.contains(&NAP) { "fn rest" } else { "fn race" };
    PartHeading::new(Text::data(function)).command(VersionsCommand::Leave(begins(part)))
}

impl Component for TwoVersions {
    type Command = VersionsCommand;

    fn view(&self) -> Element<VersionsCommand> {
        // ANCHOR: view
        let note = card(col![text(t!("versions-asks")), button(VersionsCommand::Note)]);
        let changes = diff_editor(&self.versions)
            .accessible_name(t!("versions-changes"))
            .inline(true)
            .colors(Side::Old, &self.old)
            .colors(Side::New, &self.new)
            .ticks(&self.taken, t!("versions-taken"), VersionsCommand::Take)
            .headings(heading)
            .on_choose(|_, _| VersionsCommand::About);
        let changes = if self.note { changes.note(Side::New, NAP, note) } else { changes };
        // ANCHOR_END: view
        let beside = diff_editor(&self.versions)
            .accessible_name(t!("versions-beside"))
            .colors(Side::Old, &self.old)
            .colors(Side::New, &self.new);
        col![
            shown(t!("caption-versions"), changes.height(Length::Fixed(600.0))),
            shown(t!("caption-versions-beside"), beside.height(Length::Fixed(300.0))),
        ]
    }

    fn run(&mut self, command: VersionsCommand, _cx: &mut Cx<TwoVersions>) {
        match command {
            // ANCHOR: take
            VersionsCommand::Take(lines, on) => self.taken.set(&lines, on),
            // ANCHOR_END: take
            VersionsCommand::Leave(line) => {
                let parts = self.versions.parts();
                if let Some(part) = parts.iter().find(|part| begins(part) == line) {
                    self.taken.set(&self.versions.changed_lines(part), false);
                }
            }
            VersionsCommand::Note => self.note = !self.note,
            VersionsCommand::About => self.note = true,
        }
    }
}
