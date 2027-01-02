// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules that need to know what the lines are: two sides that added to
//! one list (`list`), and lines that one side moved and the other changed.

use std::cell::LazyCell;
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use super::join::Joined;
use super::list::joined_list;
use super::proof::Proof;
use super::texts::{Text, Texts};
use super::{Filling, Kind, Merge, Rule, Rules, Side, State};
use crate::compare::exact_changes;
use crate::lines::{Lines, is_blank};
use crate::moved::moved;

/// The lists looked at for all places together, each place looking at all of
/// its text: about a second. With more the rule does nothing.
const LISTS_MAX: usize = 1 << 28;

/// Blocks that moved: where each is, by where it was.
type Blocks = HashMap<Range<u32>, Range<u32>>;

/// What a grammar says of a text, in bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Structure {
    /// Its lists, in any order; one may lie in another.
    pub lists: Vec<List>,
    /// How many errors the grammar found.
    pub errors: usize,
}

/// A list: `use` lines, the keys of a table, what stands between two brackets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    /// From the start of the first item to the end of the last.
    pub range: Range<usize>,
    /// Its items, in order, without what separates them. A comment above an
    /// item belongs to it.
    pub items: Vec<Range<usize>>,
    /// What tells each item from the others, as the key of `key = value`, by
    /// the item's number. Without it the start of the item's text is taken.
    pub keys: Vec<Range<usize>>,
    /// Whether the order of the items has a meaning.
    pub ordered: bool,
    /// What stands between two items beside spaces, as `,`. It may be empty.
    pub separator: String,
}

/// What a grammar says of the texts of a merge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Structures {
    /// Of the text before.
    pub base: Structure,
    /// Of the one side.
    pub one: Structure,
    /// Of the other side.
    pub other: Structure,
}

impl Structures {
    pub(super) fn of(&self, side: Side) -> &Structure {
        match side {
            Side::Base => &self.base,
            Side::One => &self.one,
            Side::Other => &self.other,
        }
    }
}

impl Merge {
    /// Goes on where [`Merge::new`] could not: fills open places in by
    /// [`Rule::List`] and [`Rule::Moved`], and then has the result read.
    ///
    /// `structures` are of the texts as [`Merge::text`] gives them. `errors_in`
    /// says how many errors the grammar finds in a text. It is asked twice if
    /// all is well, and up to 64 times to find the places that broke the text,
    /// which are then open again. So this waits for the grammar, and is work
    /// for a thread that may; [`Merge::into_proof`] waits for nothing.
    pub fn use_structure(
        &mut self,
        structures: &Structures,
        rules: &Rules,
        mut errors_in: impl FnMut(&[u8]) -> usize,
    ) {
        let mut proof = self.clone().into_proof(structures, rules);
        while let Some(read) = proof.text() {
            proof.tell(Some(errors_in(&read.text)));
        }
        *self = proof.finish();
    }

    /// As [`Merge::use_structure`], for who asks a grammar in another process
    /// and does other things until it answers.
    #[must_use]
    pub fn into_proof(mut self, structures: &Structures, rules: &Rules) -> Proof {
        self.fill_by_structure(structures, *rules);
        Proof::of(self)
    }

    fn fill_by_structure(&mut self, structures: &Structures, rules: Rules) {
        let texts = Arc::clone(&self.texts);
        let blocks = [Side::One, Side::Other].map(|side| {
            let texts = &texts;
            LazyCell::new(move || blocks_moved_by(texts, side))
        });
        let mut changed: BTreeSet<usize> =
            (0..self.places.len()).filter_map(|place| self.moved_to(place)).collect();
        let lists: usize = [&structures.base, &structures.one, &structures.other]
            .map(|structure| structure.lists.len())
            .iter()
            .sum();
        let join_lists = rules.lists && lists.saturating_mul(self.open()) <= LISTS_MAX;
        for place in 0..self.places.len() {
            if self.places[place].state != State::Open {
                continue;
            }
            if join_lists
                && let Some(text) = joined_list(&self.texts, self.lines_of(place), structures)
            {
                self.fill(place, Filling { by: Rule::List, text: text.into(), moved: None });
            } else if rules.moved
                && let Some((region, text)) = self.carried_along(place, &blocks)
                && changed.insert(region)
            {
                let moved = Some((region, text));
                self.fill(place, Filling { by: Rule::Moved, text: Arc::default(), moved });
            }
        }
    }

    fn fill(&mut self, place: usize, filling: Filling) {
        self.places[place].state = State::Filled { by: filling.by, look_over: true };
        self.places[place].filling = Some(filling);
    }

    /// The region that one side moved the lines of a place to, and its text
    /// with what the other side changed in them.
    fn carried_along<F: FnOnce() -> Blocks>(
        &self,
        place: usize,
        [by_one, by_other]: &[LazyCell<Blocks, F>; 2],
    ) -> Option<(usize, Arc<[u8]>)> {
        let lines = self.lines_of(place);
        let (moved_by, changed_by, kind, blocks) =
            match (lines.one.is_empty(), lines.other.is_empty()) {
                (true, false) => (Side::One, Side::Other, Kind::One, by_one),
                (false, true) => (Side::Other, Side::One, Kind::Other, by_other),
                _ => return None,
            };
        let [base, side, changed] =
            [Side::Base, moved_by, changed_by].map(|side| self.texts.of(side));
        let taken_out = trimmed(base, &lines.base)?;
        let block = blocks.get(&taken_out)?;
        let lines_in = |region: usize| self.regions[region].lines.of(moved_by);
        let region =
            self.regions.partition_point(|region| region.lines.of(moved_by).end < block.end);
        if self.regions.get(region)?.kind != kind || lines_in(region).start > block.start {
            return None;
        }
        let changed_lines = trimmed(changed, &lines.of(changed_by))?;
        let rules = Rules { only_spaces: true, same_change: true, ..Rules::NONE };
        let merged = Self::new(
            base.text(taken_out),
            side.text(block.clone()),
            changed.text(changed_lines),
            &rules,
        )
        .result()
        .ok()?;
        let whole = lines_in(region);
        let mut joined = Joined::new(self.texts.line_end);
        joined.push(side.text(whole.start..block.start));
        joined.push(&merged);
        joined.push(side.text(block.end..whole.end));
        Some((region, joined.text.into()))
    }
}

/// The blocks that are at another place in a side than before.
fn blocks_moved_by(texts: &Texts, side: Side) -> Blocks {
    let [before, after] = [Side::Base, side].map(|side| Lines::new(texts.of(side).all()));
    let changes = exact_changes(before.iter(0..before.len()), after.iter(0..after.len()));
    moved(&changes, &before, &after).into_iter().map(|block| (block.old, block.new)).collect()
}

/// Lines without the blank ones around them, if that leaves any.
fn trimmed(text: &Text, lines: &Range<u32>) -> Option<Range<u32>> {
    let mut with_text = lines.clone().filter(|line| !is_blank(text.line(*line)));
    let first = with_text.next()?;
    Some(first..with_text.next_back().unwrap_or(first) + 1)
}
