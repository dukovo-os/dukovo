// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines between the rows of a list or a table: a history, what depends
//! on what, a process's children.
//!
//! [`LanesBuilder`] gives each row's point and lines their lanes, and
//! [`graph_cell`] draws one row's piece in a column of the list. The picture
//! is for the eye; [`Lanes::words`] says the same for the screen reader.
//! When a line is in the wrong lane, look at `lanes`; when it is drawn
//! wrong, at `cell`.

mod cell;
mod lanes;
#[cfg(all(test, feature = "testing"))]
mod tests;

pub use cell::{GraphCell, graph_cell, graph_cell_of};
pub use lanes::{BLOCK, Lanes, LanesBuilder, MOST_LANES, MOST_PARENTS, RowLanes, Strand};

use crate::Text;

/// What a row's piece of the graph means, in data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphWords {
    /// The lane of the row's point, from 0.
    pub lane: usize,
    /// Whether no line comes in from above.
    pub newest: bool,
    /// Whether the row has no parent: the history begins here.
    pub start: bool,
    /// How many parents a merge has, and 0 for a row that is none.
    pub merge: usize,
    /// How many lines part here, going up, and 0 where they do not.
    pub parting: usize,
    /// Whether the row's line goes on into one that another row began.
    pub joins: bool,
    /// Whether a parent is outside what is shown.
    pub cut: bool,
}

impl GraphWords {
    fn of(piece: &RowLanes) -> GraphWords {
        let several = |count: usize| if count > 1 { count } else { 0 };
        GraphWords {
            lane: piece.lane,
            newest: piece.incoming.is_empty(),
            start: piece.parents == 0,
            merge: several(piece.parents),
            parting: several(piece.incoming.len()),
            joins: piece.joins,
            cut: piece.cut,
        }
    }

    /// The sentences, for a row's description: `.description(words.text())`.
    #[must_use]
    pub fn text(&self) -> Text {
        // Lanes are counted from 1 for people.
        let mut said = Text::message("dukui-graph-lane").arg("lane", self.lane + 1);
        let counted = |id: &'static str, count: usize| Text::message(id).arg("count", count);
        let more = [
            self.newest.then(|| Text::message("dukui-graph-newest")),
            self.start.then(|| Text::message("dukui-graph-start")),
            (self.merge > 0).then(|| counted("dukui-graph-merge", self.merge)),
            (self.parting > 0).then(|| counted("dukui-graph-parting", self.parting)),
            self.joins.then(|| Text::message("dukui-graph-joins")),
            self.cut.then(|| Text::message("dukui-graph-cut")),
        ];
        for next in more.into_iter().flatten() {
            said = sentences(said, next);
        }
        said
    }
}

/// Two sentences, one after the other.
fn sentences(first: Text, second: Text) -> Text {
    Text::message("dukui-graph-sentences").arg("first", first).arg("second", second)
}

impl Lanes {
    /// What the row `row`'s piece means, or `None` for a row that is not
    /// known.
    #[must_use]
    pub fn words(&self, row: usize) -> Option<GraphWords> {
        self.row(row).map(|piece| GraphWords::of(&piece))
    }
}

/// What the graph did, for a test of what a frame costs.
#[cfg(all(test, feature = "testing"))]
mod counted {
    use std::cell::Cell;

    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Counts {
        /// Pieces asked of the lanes, and rows worked out to answer.
        pub(super) asked: usize,
        pub(super) worked_out: usize,
        /// Cells laid out, and painted.
        pub(super) laid_out: usize,
        pub(super) painted: usize,
    }

    thread_local! {
        static COUNTS: Cell<Counts> = const { Cell::new(Counts {
            asked: 0,
            worked_out: 0,
            laid_out: 0,
            painted: 0,
        }) };
    }

    pub(super) fn note(count: impl FnOnce(&mut Counts)) {
        let mut counts = COUNTS.get();
        count(&mut counts);
        COUNTS.set(counts);
    }

    /// What was counted since this was last asked.
    pub(super) fn take() -> Counts {
        COUNTS.take()
    }
}
