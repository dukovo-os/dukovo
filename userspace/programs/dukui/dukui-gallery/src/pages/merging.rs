// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A merge on the Editor of code page: two sides that changed the same lines,
//! and the result.

use dukui::merging::{Merge, MergeDraft, MergeEdit, Rules, Side};
use dukui::prelude::*;

use crate::code::LookCommand;

use super::shown;
use super::source::colors;

const BEFORE: &str = "\
/// The harbor that is nearest.
fn nearest(harbors: &[Harbor], ship: &Ship) -> Option<&Harbor> {
    let tide = Tide::now();
    let open = harbors.iter().filter(|harbor| harbor.deep > tide.low);
    open.min_by_key(|harbor| harbor.way(ship))
}

/// How long a way takes.
fn hours(way: Way, speed: Knots) -> Hours {
    way.miles() / speed
}

const MOST: usize = 20;
const LEAST: usize = 1;

/// What the search looks at.
const LOOKS_AT: [Sign; 2] = [
    Sign::Lamp,
    Sign::Mole,
];
";

/// A text in which the first of each pair stands as the second.
fn with(changes: &[(&str, &str)]) -> String {
    changes.iter().fold(BEFORE.to_owned(), |text, (old, new)| text.replace(old, new))
}

pub struct Merging {
    draft: MergeDraft,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum MergingCommand {
    /// Changes the merge.
    #[command(internal)]
    Merge(MergeEdit),
}

impl Default for Merging {
    fn default() -> Merging {
        let one = with(&[
            ("    let tide = Tide::now();", "    let tide = Tide::of(Moon::tonight());"),
            ("harbor.deep > tide.low", "harbor.deep > tide.low || harbor.floats"),
            ("MOST: usize = 20", "MOST: usize = 50"),
        ]);
        let other = with(&[
            ("harbor.deep > tide.low", "harbor.is_open() && harbor.deep > tide.low"),
            ("way.miles() / speed", "way.miles() / speed + MOORING"),
            ("LEAST: usize = 1", "LEAST: usize = 3"),
        ]);
        // ANCHOR: draft
        let merge = Merge::new(BEFORE.as_bytes(), one.as_bytes(), other.as_bytes(), &Rules::ALL);
        let draft = MergeDraft::new(merge).expect("the three texts are UTF-8");
        // ANCHOR_END: draft
        Merging { draft }
    }
}

impl Component for Merging {
    type Command = MergingCommand;

    fn view(&self) -> Element<MergingCommand> {
        // ANCHOR: view
        let head = |name: &'static str, why: Text| {
            col![text(Text::data(name)).heading_level(4), text(why).muted().single_line()]
        };
        let result = colors(self.draft.text_so_far());
        let merge = merge_editor(&self.draft, MergingCommand::Merge)
            .accessible_name(t!("merging-name"))
            .side(Side::One, Text::data("moon"), head("moon", t!("merging-moon")))
            .side(Side::Other, Text::data("harbors"), head("harbors", t!("merging-harbors")))
            .colors(Side::One, &colors(self.draft.document(Side::One)))
            .colors(Side::Other, &colors(self.draft.document(Side::Other)))
            .result(move |editor| editor.decorations(&result));
        // ANCHOR_END: view
        shown(t!("caption-merging"), merge.height(Length::Fixed(680.0)))
    }

    fn run(&mut self, command: MergingCommand, cx: &mut Cx<Merging>) {
        // ANCHOR: run
        let MergingCommand::Merge(edit) = command;
        if let Some(back) = self.draft.apply(edit) {
            cx.undo(MergingCommand::Merge(back));
        }
        // ANCHOR_END: run
    }
}
