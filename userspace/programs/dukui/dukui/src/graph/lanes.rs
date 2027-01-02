// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which lane each row's point and lines have.
//!
//! Rows are numbered from 0, the newest at the top, and a row's parents are
//! rows further down. A [`LanesBuilder`] takes the rows in that order. A
//! line goes from a row to each of its parents and keeps one lane and one
//! color from its beginning to its end:
//!
//! - A row's first parent stays in the row's lane, so a branch keeps its
//!   lane until the row it stands on, where it bends into that row's point.
//! - Another parent that a line already goes to is joined to that line;
//!   else its line takes the leftmost free lane, so freed lanes are used
//!   again from the left.
//! - The lanes that [`LanesBuilder::kept_lanes`] keeps are for the rows
//!   that ask for them and the lines of their first parents: lane 0 for a
//!   main line, in the first color.
//!
//! Nothing is kept per row but its parents. Rows are worked out in blocks of
//! [`BLOCK`], each with the lanes as they are at its first row, so a row is
//! answered from its own block. When a picture is wrong, ask [`Lanes::row`]
//! for the rows around it: a line that goes out of one comes in at the next.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

/// How many rows a block holds.
pub const BLOCK: usize = 4096;

/// The most lanes side by side. Histories of millions of rows cross fewer
/// than 600; a line beyond this many is not followed.
pub const MOST_LANES: usize = 1024;

/// The most parents of one row that lines go to, well past the widest
/// merges there are, so that one row cannot take all the lanes at a cost that
/// grows with its square. The rest are counted.
pub const MOST_PARENTS: usize = 256;

/// The most lanes that are kept, one for each color.
const MOST_KEPT: usize = 8;

/// How many rows lie between two places a block is answered from.
pub(super) const EVERY: usize = 64;

/// How many blocks keep those places: the two that the rows in view may lie
/// in, and the one of the keyboard's row, which a list asks for wherever it
/// is.
const CACHED: usize = 3;

/// A parent that is not among the rows.
const OUTSIDE: u32 = u32::MAX;

/// No lane asked for, and no lane after this one in a chain.
const NONE: u16 = u16::MAX;

/// A line on its way down.
#[derive(Clone, Copy)]
struct Slot {
    /// The row it ends at.
    target: u32,
    line: u32,
    color: u8,
    /// Whether it goes to a first parent.
    first: bool,
    /// The next lane whose line ends at the same row.
    next: u16,
}

/// The lanes before a row, as a block keeps them.
#[derive(Clone)]
struct Snapshot {
    slots: Box<[Option<Slot>]>,
    lines: u32,
    colors: u32,
}

/// The lanes while rows are worked out.
#[derive(Clone)]
struct State {
    slots: Vec<Option<Slot>>,
    /// The first lane of the chain of those whose lines end at a row.
    heads: HashMap<u32, u16>,
    /// A bit for each lane that has a line.
    used: [u64; MOST_LANES / 64],
    /// How many lines there have been, and colors given.
    lines: u32,
    colors: u32,
}

impl State {
    fn new(kept: usize) -> State {
        State {
            slots: Vec::new(),
            heads: HashMap::new(),
            used: [0; MOST_LANES / 64],
            // The kept lanes' lines and colors are theirs.
            lines: kept as u32,
            colors: kept as u32,
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot { slots: self.slots.clone().into(), lines: self.lines, colors: self.colors }
    }

    fn restore(snapshot: &Snapshot) -> State {
        let mut state = State::new(0);
        state.lines = snapshot.lines;
        state.colors = snapshot.colors;
        state.slots = vec![None; snapshot.slots.len()];
        for (lane, slot) in snapshot.slots.iter().enumerate() {
            if let Some(slot) = slot {
                state.occupy(lane, *slot);
            }
        }
        state
    }

    fn occupy(&mut self, lane: usize, mut slot: Slot) {
        if lane >= self.slots.len() {
            self.slots.resize(lane + 1, None);
        }
        // Lanes are below `MOST_LANES`, so they fit.
        slot.next = self.heads.insert(slot.target, lane as u16).unwrap_or(NONE);
        self.slots[lane] = Some(slot);
        self.used[lane / 64] |= 1 << (lane % 64);
    }

    /// Takes the lines that end at `row` out of their lanes, in the order of
    /// the lanes.
    fn take(&mut self, row: u32) -> Vec<(usize, Slot)> {
        let mut taken = Vec::new();
        let mut at = self.heads.remove(&row).unwrap_or(NONE);
        while at != NONE {
            let lane = usize::from(at);
            let Some(slot) = self.slots[lane].take() else { break };
            self.used[lane / 64] &= !(1 << (lane % 64));
            at = slot.next;
            taken.push((lane, slot));
        }
        taken.sort_unstable_by_key(|(lane, _)| *lane);
        while self.slots.last().is_some_and(Option::is_none) {
            self.slots.pop();
        }
        taken
    }

    fn free(&self, lane: usize) -> bool {
        self.slots.get(lane).is_none_or(Option::is_none)
    }

    /// The leftmost free lane from `from` on.
    fn leftmost(&self, from: usize) -> Option<usize> {
        let mut word = from / 64;
        let mut taken = *self.used.get(word)? | ((1 << (from % 64)) - 1);
        while taken == u64::MAX {
            word += 1;
            taken = *self.used.get(word)?;
        }
        Some(word * 64 + taken.trailing_ones() as usize)
    }

    /// A color and a number for a line that begins in `lane`: the next of
    /// the eight colors that no lane beside it has.
    fn begin(&mut self, lane: usize, kept: usize) -> (u8, u32) {
        if lane < kept {
            return ((lane % 8) as u8 + 1, lane as u32);
        }
        let beside = |at: Option<usize>| at.and_then(|at| self.slots.get(at).copied().flatten());
        let near = [beside(lane.checked_sub(1)), beside(Some(lane + 1))];
        let mut color = (self.colors % 8) as u8 + 1;
        while near.iter().flatten().any(|slot| slot.color == color) {
            self.colors = self.colors.wrapping_add(1);
            color = (self.colors % 8) as u8 + 1;
        }
        self.colors = self.colors.wrapping_add(1);
        let line = self.lines;
        self.lines = self.lines.wrapping_add(1);
        (color, line)
    }

    /// Works out the row `row`, whose parents are `parents`, which asks for
    /// the lane `wish`, and answers its piece where `tell`.
    fn step(
        &mut self,
        row: u32,
        parents: &[u32],
        wish: u16,
        kept: usize,
        tell: bool,
    ) -> (usize, Option<RowLanes>) {
        let incoming = self.take(row);
        let wished = usize::from(wish);
        let lane = if wish != NONE && self.free(wished) {
            wished
        } else {
            incoming
                .iter()
                .find(|(_, slot)| slot.first)
                .or_else(|| incoming.first())
                .map(|(lane, _)| *lane)
                .or_else(|| self.leftmost(kept))
                .unwrap_or(MOST_LANES - 1)
        };
        let (color, line) = match incoming.iter().find(|(at, _)| *at == lane) {
            Some((_, slot)) => (slot.color, slot.line),
            None => self.begin(lane, kept),
        };

        let mut piece = tell.then(|| RowLanes {
            lane,
            color,
            line,
            passing: self
                .slots
                .iter()
                .enumerate()
                .filter_map(|(lane, slot)| slot.map(|slot| Strand::of(lane, slot.color, slot.line)))
                .collect(),
            incoming: incoming
                .iter()
                .map(|(lane, slot)| Strand::of(*lane, slot.color, slot.line))
                .collect(),
            outgoing: Vec::new(),
            parents: 0,
            cut: false,
            joins: false,
        });

        // The first parent stays in the row's lane.
        let mut seen: Vec<u32> = Vec::new();
        for (index, &parent) in parents.iter().enumerate() {
            // Two that are outside are not known to be the same.
            if parent != OUTSIDE && seen.contains(&parent) {
                continue;
            }
            seen.push(parent);
            // A parent at or above the row is no parent that a line can go to.
            if parent == OUTSIDE || parent <= row {
                if let Some(piece) = &mut piece {
                    piece.cut = true;
                }
                continue;
            }
            let waiting =
                {
                    let mut at = self.heads.get(&parent).copied().unwrap_or(NONE);
                    let mut least = None;
                    while let Some(slot) = self.slots.get(usize::from(at)).copied().flatten() {
                        least = Some(least.map_or((at, slot), |best: (u16, Slot)| {
                            if at < best.0 { (at, slot) } else { best }
                        }));
                        at = slot.next;
                    }
                    least
                };
            let strand = match waiting {
                Some((at, slot)) if index > 0 => {
                    Some(Strand::of(usize::from(at), slot.color, slot.line))
                }
                _ => {
                    let first = index == 0;
                    let to = if first {
                        if let Some(piece) = &mut piece {
                            piece.joins = waiting.is_some();
                        }
                        self.free(lane).then_some(lane)
                    } else {
                        self.leftmost(kept)
                    };
                    to.map(|to| {
                        let (color, line) =
                            if first { (color, line) } else { self.begin(to, kept) };
                        let slot = Slot { target: parent, line, color, first, next: NONE };
                        self.occupy(to, slot);
                        Strand::of(to, color, line)
                    })
                }
            };
            if let Some(piece) = &mut piece {
                match strand {
                    Some(strand) => piece.outgoing.push(strand),
                    None => piece.cut = true,
                }
            }
        }
        if let Some(piece) = &mut piece {
            piece.parents = seen.len();
        }
        (lane, piece)
    }
}

/// The parents of a block's rows, and the lanes at its first.
#[derive(Clone)]
struct Block {
    start: Snapshot,
    /// Where each row's parents end in `parents`.
    ends: Vec<u32>,
    parents: Vec<u32>,
    wishes: Vec<u16>,
    /// The rows with more than [`MOST_PARENTS`] parents, and how many more.
    beyond: Vec<(usize, usize)>,
}

impl Block {
    fn at(start: Snapshot) -> Block {
        Block {
            start,
            ends: Vec::new(),
            parents: Vec::new(),
            wishes: Vec::new(),
            beyond: Vec::new(),
        }
    }

    fn parents(&self, row: usize) -> &[u32] {
        let from = row.checked_sub(1).map_or(0, |before| self.ends[before] as usize);
        &self.parents[from..self.ends[row] as usize]
    }

    fn step(
        &self,
        state: &mut State,
        row: usize,
        within: usize,
        kept: usize,
        tell: bool,
    ) -> (usize, Option<RowLanes>) {
        // Rows are below `OUTSIDE`, so they fit.
        let (lane, mut piece) =
            state.step(row as u32, self.parents(within), self.wishes[within], kept, tell);
        if let Some(piece) = &mut piece
            && let Some((_, more)) = self.beyond.iter().find(|(at, _)| *at == within)
        {
            piece.parents += more;
            piece.cut = true;
        }
        (lane, piece)
    }
}

/// One line in a row: its lane, its color from 1 to 8 among a series'
/// colors, and the number that is the line's from its beginning to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strand {
    /// The lane it is in, from 0.
    pub lane: usize,
    /// Its color, from 1 to 8.
    pub color: u8,
    /// The line's number.
    pub line: u32,
}

impl Strand {
    fn of(lane: usize, color: u8, line: u32) -> Strand {
        Strand { lane, color, line }
    }
}

/// A row's piece of the lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowLanes {
    /// The lane of the row's point.
    pub lane: usize,
    /// The point's color, from 1 to 8.
    pub color: u8,
    /// The number of the line the point is on.
    pub line: u32,
    /// The lines that go through the row without ending at its point.
    pub passing: Vec<Strand>,
    /// The lines that come in from above and end at the point.
    pub incoming: Vec<Strand>,
    /// The lines that go from the point down to the next row.
    pub outgoing: Vec<Strand>,
    /// How many parents the row has, each of the first [`MOST_PARENTS`]
    /// counted once.
    pub parents: usize,
    /// Whether there is a parent that no line goes to: it is outside what is
    /// shown, or there are too many.
    pub cut: bool,
    /// Whether the first parent already has a line from another row.
    pub joins: bool,
}

/// Takes rows as they come, from the top, and gives what is known so far as
/// [`Lanes`]. It can live on a pool thread while the first rows show.
///
/// ```
/// use dukui::graph::LanesBuilder;
///
/// let mut builder = LanesBuilder::new().kept_lanes(1);
/// builder.push_in(0, [Some(2), Some(1)]); // A merge on the main line.
/// builder.push([Some(2)]); // A branch,
/// builder.push_in(0, []); // and the row it stands on.
/// let lanes = builder.finish();
/// assert_eq!(lanes.row(1).expect("the row is known").lane, 1);
/// assert!(lanes.row(3).is_none());
/// ```
#[derive(Clone)]
pub struct LanesBuilder {
    sealed: Vec<Arc<Block>>,
    open: Block,
    state: State,
    kept: usize,
    len: usize,
    widest: usize,
}

impl Default for LanesBuilder {
    fn default() -> LanesBuilder {
        LanesBuilder::new()
    }
}

impl LanesBuilder {
    /// A builder without rows, and without kept lanes.
    #[must_use]
    pub fn new() -> LanesBuilder {
        let state = State::new(0);
        LanesBuilder {
            sealed: Vec::new(),
            open: Block::at(state.snapshot()),
            state,
            kept: 0,
            len: 0,
            widest: 0,
        }
    }

    /// Keeps the lanes left of `count`, eight at most, as many as there are
    /// colors, for the rows that ask for them with
    /// [`LanesBuilder::push_in`]. It is set before the first row.
    #[must_use]
    pub fn kept_lanes(mut self, count: usize) -> LanesBuilder {
        if self.len == 0 {
            self.kept = count.min(MOST_KEPT);
            self.state = State::new(self.kept);
            self.open = Block::at(self.state.snapshot());
        }
        self
    }

    /// The next row, whose parents are the rows `parents`, the first one
    /// first: `None` is a parent that is not among the rows.
    pub fn push(&mut self, parents: impl IntoIterator<Item = Option<usize>>) {
        self.add(NONE, parents);
    }

    /// The next row, which asks for the kept lane `lane`: a row of the main
    /// line asks for lane 0. Where that lane is not kept, or another row's
    /// line is in it, the row has its place as if it had not asked.
    pub fn push_in(&mut self, lane: usize, parents: impl IntoIterator<Item = Option<usize>>) {
        // Kept lanes are few, so they fit.
        self.add(if lane < self.kept { lane as u16 } else { NONE }, parents);
    }

    fn add(&mut self, wish: u16, parents: impl IntoIterator<Item = Option<usize>>) {
        // Row numbers are kept in 32 bits, the last of which is `OUTSIDE`.
        if self.len >= OUTSIDE as usize {
            return;
        }
        if self.open.ends.len() == BLOCK {
            let mut full = std::mem::replace(&mut self.open, Block::at(self.state.snapshot()));
            full.parents.shrink_to_fit();
            self.sealed.push(Arc::new(full));
            self.open.ends.reserve_exact(BLOCK);
            self.open.wishes.reserve_exact(BLOCK);
        }
        let mut parents = parents
            .into_iter()
            .map(|parent| parent.and_then(|row| u32::try_from(row).ok()).unwrap_or(OUTSIDE));
        self.open.parents.extend(parents.by_ref().take(MOST_PARENTS));
        let beyond = parents.count();
        if beyond > 0 {
            self.open.beyond.push((self.open.ends.len(), beyond));
        }
        // At most `BLOCK * MOST_PARENTS`, which fits.
        self.open.ends.push(self.open.parents.len() as u32);
        self.open.wishes.push(wish);
        let within = self.open.ends.len() - 1;
        let before = self.state.slots.len();
        let (lane, _) = self.open.step(&mut self.state, self.len, within, self.kept, false);
        self.widest = self.widest.max(before).max(self.state.slots.len()).max(lane + 1);
        self.len += 1;
    }

    /// How many rows it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it has no row yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The rows it has so far. The full blocks are shared with the builder,
    /// so this copies one block at most.
    #[must_use]
    pub fn lanes(&self) -> Lanes {
        let mut blocks = self.sealed.clone();
        blocks.push(Arc::new(self.open.clone()));
        Lanes::of(blocks, self.kept, self.len, self.widest)
    }

    /// All its rows.
    #[must_use]
    pub fn finish(mut self) -> Lanes {
        self.open.parents.shrink_to_fit();
        self.sealed.push(Arc::new(self.open));
        Lanes::of(self.sealed, self.kept, self.len, self.widest)
    }
}

impl fmt::Debug for LanesBuilder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("LanesBuilder").field("len", &self.len).finish_non_exhaustive()
    }
}

/// Where a block was last answered from.
struct Cache {
    block: usize,
    /// The lanes at every [`EVERY`]th row of the block, as far as asked.
    marks: Vec<Snapshot>,
    /// The lanes before the row after the one answered last.
    next: Option<(usize, State)>,
}

/// The lanes of rows, made by a [`LanesBuilder`].
pub struct Lanes {
    blocks: Vec<Arc<Block>>,
    kept: usize,
    len: usize,
    widest: usize,
    /// The blocks asked last, the last of them first.
    caches: Mutex<Vec<Cache>>,
}

impl Clone for Lanes {
    fn clone(&self) -> Lanes {
        Lanes::of(self.blocks.clone(), self.kept, self.len, self.widest)
    }
}

impl fmt::Debug for Lanes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Lanes")
            .field("len", &self.len)
            .field("widest", &self.widest)
            .finish_non_exhaustive()
    }
}

impl Lanes {
    fn of(blocks: Vec<Arc<Block>>, kept: usize, len: usize, widest: usize) -> Lanes {
        Lanes { blocks, kept, len, widest, caches: Mutex::default() }
    }

    /// How many rows are known.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether no row is known.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many lanes the known rows take side by side at most.
    #[must_use]
    pub fn widest(&self) -> usize {
        self.widest
    }

    /// The piece of the row `row`, or `None` for a row that is not known.
    #[must_use]
    pub fn row(&self, row: usize) -> Option<RowLanes> {
        if row >= self.len {
            return None;
        }
        let (number, within) = (row / BLOCK, row % BLOCK);
        let block = self.blocks.get(number)?;
        #[cfg(all(test, feature = "testing"))]
        super::counted::note(|counts| counts.asked += 1);
        let mut caches = self.caches.lock().unwrap_or_else(PoisonError::into_inner);
        match caches.iter().position(|cache| cache.block == number) {
            Some(at) => caches[..=at].rotate_right(1),
            None => {
                caches.truncate(CACHED - 1);
                let marks = vec![block.start.clone()];
                caches.insert(0, Cache { block: number, marks, next: None });
            }
        }
        let cache = &mut caches[0];
        let (mut at, mut state) = match cache.next.take() {
            // The rows of a list are asked in order.
            Some((next, state)) if next <= within && within - next < EVERY => (next, state),
            _ => {
                let mark = (within / EVERY).min(cache.marks.len() - 1);
                (mark * EVERY, State::restore(&cache.marks[mark]))
            }
        };
        loop {
            if at % EVERY == 0 && at / EVERY == cache.marks.len() {
                cache.marks.push(state.snapshot());
            }
            #[cfg(all(test, feature = "testing"))]
            super::counted::note(|counts| counts.worked_out += 1);
            let first = row - within;
            let (_, piece) = block.step(&mut state, first + at, at, self.kept, at == within);
            at += 1;
            if piece.is_some() {
                cache.next = Some((at, state));
                return piece;
            }
        }
    }
}
