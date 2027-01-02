// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `Paged<R>`: rows that are read from elsewhere by their position, of which
//! only those near what is seen are kept; `Need`, what a list of them asks
//! for; and `Ranges`, the positions the person chose among them.
//!
//! A position is counted from a base that never moves: rows that fall away
//! at the front take their positions with them, and the rest keep theirs.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// How many rows are asked for together.
pub(super) const PAGE: u64 = 64;

/// How many rows are kept unless the app says otherwise.
const KEPT: usize = 4_096;

/// How often rows that could not be read are asked for by the list itself,
/// before it says so.
pub(super) const TRIES: u32 = 2;

/// Rows that are read from elsewhere by position, such as the lines of a log that is too large to
/// hold. The component keeps it in its state, and [`paged_list`](crate::paged_list) or
/// [`paged_table`](crate::paged_table) shows it.
///
/// The list asks for the rows it needs with a [`Need`]. The app reads them, usually in a task, and
/// gives them with [`Paged::take`], in any order and as late as they come.
pub struct Paged<R> {
    held: Rc<Held<R>>,
}

/// What a `Paged` holds, which the clone a view shows shares.
pub(super) struct Held<R> {
    /// The positions of the rows there are.
    pub(super) all: Range<u64>,
    /// Whether no row follows those.
    pub(super) whole: bool,
    /// Which question the rows answer.
    question: u64,
    /// How many rows are kept at most.
    keeps: usize,
    /// The number of the latest need answered, and what was seen then.
    seen: (u64, Range<u64>),
    rows: BTreeMap<u64, Rc<R>>,
    /// How often the rows of a page could not be read, by the page's first
    /// position.
    failed: BTreeMap<u64, u32>,
}

/// How a row of a `Paged` is.
pub(super) enum Reading<'a, R> {
    /// It is here.
    Here(&'a R),
    /// It is on its way.
    Coming,
    /// It could not be read.
    Failed,
}

impl<R> Clone for Held<R> {
    fn clone(&self) -> Held<R> {
        Held {
            all: self.all.clone(),
            whole: self.whole,
            question: self.question,
            keeps: self.keeps,
            seen: self.seen.clone(),
            rows: self.rows.clone(),
            failed: self.failed.clone(),
        }
    }
}

impl<R> Clone for Paged<R> {
    fn clone(&self) -> Paged<R> {
        Paged { held: Rc::clone(&self.held) }
    }
}

impl<R> Default for Paged<R> {
    fn default() -> Paged<R> {
        Paged::new()
    }
}

impl<R> fmt::Debug for Paged<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paged")
            .field("positions", &self.held.all)
            .field("whole", &self.held.whole)
            .field("kept", &self.held.rows.len())
            .finish()
    }
}

/// The page of the position `at`, as its positions.
pub(super) fn page_of(at: u64) -> Range<u64> {
    let start = at - at % PAGE;
    start..start.saturating_add(PAGE)
}

impl<R> Held<R> {
    /// How the row at `at` is.
    pub(super) fn reading(&self, at: u64) -> Reading<'_, R> {
        match self.rows.get(&at) {
            Some(row) => Reading::Here(row),
            None if self.tries(at) >= TRIES => Reading::Failed,
            None => Reading::Coming,
        }
    }

    /// How often the row at `at` could not be read.
    pub(super) fn tries(&self, at: u64) -> u32 {
        self.failed.get(&page_of(at).start).copied().unwrap_or(0)
    }

    /// The positions of `page` from the first to the last that may have a row
    /// which is not here.
    pub(super) fn lacking(&self, page: Range<u64>) -> Option<Range<u64>> {
        let end = if self.whole { page.end.min(self.all.end) } else { page.end };
        let mut lacking =
            (page.start.max(self.all.start)..end).filter(|at| !self.rows.contains_key(at));
        let first = lacking.next()?;
        Some(first..lacking.next_back().unwrap_or(first) + 1)
    }

    /// Drops the rows farthest from what was seen, until as many are left
    /// as are kept.
    fn trim(&mut self) {
        let seen = self.seen.1.clone();
        while self.rows.len() > self.keeps {
            let (Some((&first, _)), Some((&last, _))) =
                (self.rows.first_key_value(), self.rows.last_key_value())
            else {
                return;
            };
            let above = seen.start.saturating_sub(first);
            let below = last.saturating_sub(seen.end);
            if above > below {
                self.rows.pop_first()
            } else {
                self.rows.pop_last()
            };
        }
    }

    /// The need for `range` of the question asked now.
    pub(super) fn need(&self, number: u64, range: Range<u64>, seen: Range<u64>) -> Need {
        Need { question: self.question, number, range, seen }
    }

    pub(super) fn question(&self) -> u64 {
        self.question
    }
}

impl<R> Paged<R> {
    /// Rows of which nothing is known yet. The list asks for the first of them.
    #[must_use]
    pub fn new() -> Paged<R> {
        Paged {
            held: Rc::new(Held {
                all: 0..0,
                whole: false,
                question: 0,
                keeps: KEPT,
                seen: (0, 0..0),
                rows: BTreeMap::new(),
                failed: BTreeMap::new(),
            }),
        }
    }

    /// Keeps at most `rows` rows, those nearest to what is seen: 4,096 unless this says otherwise,
    /// and never fewer than 256.
    #[must_use]
    pub fn keeping(mut self, rows: usize) -> Paged<R> {
        self.edit().keeps = rows.max(4 * PAGE as usize);
        self
    }

    fn edit(&mut self) -> &mut Held<R> {
        Rc::make_mut(&mut self.held)
    }

    pub(super) fn held(&self) -> &Rc<Held<R>> {
        &self.held
    }

    /// Says that the rows are at `positions`, and no others. When rows fall away at the front, give
    /// the positions that are left: each row keeps its own.
    pub fn set_positions(&mut self, positions: Range<u64>) {
        self.set_all(positions, true);
    }

    /// Says that there are rows at `positions` at least, while the end is not known: the list asks
    /// for more as the person comes to the last.
    pub fn set_positions_so_far(&mut self, positions: Range<u64>) {
        self.set_all(positions, false);
    }

    fn set_all(&mut self, positions: Range<u64>, whole: bool) {
        let held = self.edit();
        let is_there = |at: u64| at >= positions.start && (!whole || at < positions.end);
        held.rows.retain(|at, _| is_there(*at));
        held.failed.retain(|page, _| {
            let page = page_of(*page);
            page.end > positions.start && (!whole || page.start < positions.end)
        });
        held.all = positions.start..positions.end.max(positions.start);
        held.whole = whole;
    }

    /// The positions of the rows there are, as far as that is known.
    #[must_use]
    pub fn positions(&self) -> Range<u64> {
        self.held.all.clone()
    }

    /// Whether those are all the rows.
    #[must_use]
    pub fn knows_end(&self) -> bool {
        self.held.whole
    }

    /// The row at `position`, if it is kept.
    #[must_use]
    pub fn get(&self, position: u64) -> Option<&R> {
        self.held.rows.get(&position).map(Rc::as_ref)
    }

    /// How many rows are kept.
    #[must_use]
    pub fn kept(&self) -> usize {
        self.held.rows.len()
    }

    /// Takes the rows that `need` asked for, the first of its range first. Returns whether they were
    /// taken: an answer to a question asked before the last [`Paged::ask_anew`] is not.
    ///
    /// Fewer rows than were asked for are the last ones there are, while the end is not known. Of
    /// rows that are known to be there, those that are left out could not be read, as with
    /// [`Paged::fail`]. Where rows fell away at the front meanwhile, say which are left with
    /// [`Paged::set_positions`] and answer with `fail`: the list asks for what is left of them.
    pub fn take(&mut self, need: &Need, rows: impl IntoIterator<Item = R>) -> bool {
        if need.question != self.held.question {
            return false;
        }
        let held = self.edit();
        let mut end = need.range.start;
        for (at, row) in need.range.clone().zip(rows) {
            end = at + 1;
            if at >= held.all.start && (!held.whole || at < held.all.end) {
                held.rows.insert(at, Rc::new(row));
            }
        }
        if !held.whole {
            held.whole = end < need.range.end && end >= held.all.end;
            held.all.end = held.all.end.max(end);
        }
        let (range, there) = (&need.range, held.all.clone());
        let mut page = page_of(range.start);
        while page.start < range.end {
            let first = page.start.max(range.start).max(there.start);
            let end = page.end.min(range.end).min(there.end);
            if (first..end).all(|at| held.rows.contains_key(&at)) {
                held.failed.remove(&page.start);
            } else {
                *held.failed.entry(page.start).or_default() += 1;
            }
            page = page.end..page.end.saturating_add(PAGE);
        }
        if need.number >= held.seen.0 {
            held.seen = (need.number, need.seen.clone());
        }
        held.trim();
        true
    }

    /// Says that the rows `need` asked for could not be read. The list asks for them once more, and
    /// then says so in their place, with a button to try again.
    pub fn fail(&mut self, need: &Need) {
        if need.question != self.held.question {
            return;
        }
        let failed = &mut self.edit().failed;
        let mut page = page_of(need.range.start);
        while page.start < need.range.end {
            *failed.entry(page.start).or_default() += 1;
            page = page.end..page.end.saturating_add(PAGE);
        }
    }

    /// Adds a row after the last, as a log that is written to does. It is kept while the row before
    /// it is, and read again when it is needed otherwise. After the last position there can be,
    /// `u64::MAX - 1`, there is no other.
    pub fn push(&mut self, row: R) {
        let held = self.edit();
        let at = held.all.end;
        let Some(end) = at.checked_add(1) else { return };
        held.all.end = end;
        if at == held.all.start || held.rows.contains_key(&(at - 1)) {
            held.rows.insert(at, Rc::new(row));
            held.trim();
        }
    }

    /// Forgets every row, as another question is asked, such as a search for other words. Answers to
    /// the needs of before are not taken.
    pub fn ask_anew(&mut self) {
        let held = self.edit();
        held.question += 1;
        held.all = 0..0;
        held.whole = false;
        held.rows.clear();
        held.failed.clear();
    }
}

/// Rows that a list of [`Paged`] rows needs, which the app reads and gives to [`Paged::take`].
///
/// What is in view comes first, and then what is past it on each side.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Need {
    question: u64,
    /// Which of the list's needs it is.
    number: u64,
    range: Range<u64>,
    /// What was in view as it was asked for.
    seen: Range<u64>,
}

impl Need {
    /// The positions of the rows that are needed.
    #[must_use]
    pub fn range(&self) -> Range<u64> {
        self.range.clone()
    }
}

/// The positions a person chose in a list of [`Paged`] rows, as ranges: all of ten million rows are
/// one range.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranges {
    /// Apart from each other, first to last, none empty.
    ranges: Arc<[Range<u64>]>,
    anchor: Option<u64>,
}

/// The ranges and the anchor, for a recording of the command that carries
/// them.
impl Serialize for Ranges {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        (&*self.ranges, self.anchor).serialize(to)
    }
}

impl<'de> Deserialize<'de> for Ranges {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Ranges, D::Error> {
        let (mut ranges, anchor) = <(Vec<Range<u64>>, Option<u64>)>::deserialize(from)?;
        ranges.sort_unstable_by_key(|range| range.start);
        Ok(Ranges::of(ranges).from(anchor))
    }
}

impl Ranges {
    /// Nothing chosen.
    #[must_use]
    pub fn new() -> Ranges {
        Ranges::default()
    }

    /// The position `at` alone, from which Shift then extends.
    #[must_use]
    pub fn one(at: u64) -> Ranges {
        Ranges::all(at..at.saturating_add(1)).from(Some(at))
    }

    /// Every position of `range`.
    #[must_use]
    pub fn all(range: Range<u64>) -> Ranges {
        Ranges::of([range])
    }

    /// The positions of `ranges`, which come first to last.
    fn of(ranges: impl IntoIterator<Item = Range<u64>>) -> Ranges {
        let mut joined: Vec<Range<u64>> = Vec::new();
        for range in ranges.into_iter().filter(|range| range.start < range.end) {
            match joined.last_mut() {
                Some(last) if last.end >= range.start => last.end = last.end.max(range.end),
                _ => joined.push(range),
            }
        }
        Ranges { ranges: joined.into(), anchor: None }
    }

    pub(super) fn from(self, anchor: Option<u64>) -> Ranges {
        Ranges { anchor, ..self }
    }

    /// The ranges, first to last, none of which touches the next.
    #[must_use]
    pub fn ranges(&self) -> &[Range<u64>] {
        &self.ranges
    }

    /// Whether `position` is chosen.
    #[must_use]
    pub fn contains(&self, position: u64) -> bool {
        let after = self.ranges.partition_point(|range| range.end <= position);
        self.ranges.get(after).is_some_and(|range| range.contains(&position))
    }

    /// How many positions are chosen.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.ranges.iter().map(|range| range.end - range.start).sum()
    }

    /// Whether none is.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// The position that Shift extends from.
    #[must_use]
    pub fn anchor(&self) -> Option<u64> {
        self.anchor
    }

    /// Those with `at` in or out, whichever it was not.
    pub(super) fn toggled(&self, at: u64) -> Ranges {
        let one = at..at.saturating_add(1);
        if self.contains(at) {
            let parts = self.ranges.iter().flat_map(|range| {
                [range.start..range.end.min(one.start), range.start.max(one.end)..range.end]
            });
            // A range on one side of the position gives itself and nothing.
            return Ranges::of(parts);
        }
        let mut ranges = self.ranges.to_vec();
        let place = ranges.partition_point(|range| range.start < at);
        ranges.insert(place, one);
        Ranges::of(ranges)
    }

    /// The positions of `all` that are not chosen.
    pub(super) fn others(&self, all: Range<u64>) -> Ranges {
        let mut rest = Vec::with_capacity(self.ranges.len() + 1);
        let mut from = all.start;
        for range in self.ranges.iter() {
            rest.push(from..range.start.min(all.end));
            from = from.max(range.end);
        }
        rest.push(from..all.end);
        Ranges::of(rest)
    }

    /// Those that are among `all`.
    pub(super) fn within(&self, all: &Range<u64>) -> Ranges {
        let cut = |range: &Range<u64>| range.start.max(all.start)..range.end.min(all.end);
        let anchor = self.anchor.filter(|at| all.contains(at));
        Ranges::of(self.ranges.iter().map(cut)).from(anchor)
    }
}
