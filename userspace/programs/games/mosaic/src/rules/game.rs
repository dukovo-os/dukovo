// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game under way: the first press that lays the mines, presses, flags,
//! the end, going on after a loss and starting the board again.

use std::sync::atomic::{AtomicBool, Ordering};

use dukui::Random;
use dukui::time::Date;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{Cell, Grid, Kind, Size, lay};
use crate::solver::Budget;

/// The stop of a laying that nothing stops.
static NEVER: AtomicBool = AtomicBool::new(false);

/// How many pictures there are to choose from, one bit each in the found
/// pictures that [`Game::new`] takes.
pub(crate) const PICTURES: u8 = 24;

/// Where a game stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    /// The person has not pressed yet, and the clock stands.
    Waiting,
    /// Under way.
    Playing,
    /// Every safe tile is open.
    Won,
    /// This mine was pressed.
    Lost(Cell),
}

/// What happened at a press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Tiles opened, the one pressed or nearest to it first.
    Opened(Vec<Cell>),
    /// A flag was set.
    Flagged(Cell),
    /// A flag was taken off.
    Unflagged(Cell),
    /// A mine was pressed.
    Lost(Cell),
    /// The last safe tile opened.
    Won {
        /// The tile opened last, from which the picture spreads.
        last: Cell,
    },
}

/// The events of one press, in the order they happened.
pub type Events = Vec<Event>;

/// What lies on a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum State {
    Closed,
    Flagged,
    /// A flag the game set on the mine that was pressed; it stays.
    Marked,
    Open,
}

/// A game under way, which serde keeps whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Game {
    pub(super) size: Size,
    pub(super) kind: Kind,
    /// The board's number, from which the mines and the picture follow.
    pub(super) number: u64,
    /// The day of a day's board.
    pub(super) day: Option<Date>,
    pub(super) picture: u8,
    /// From which the picture's small tiles are cut.
    pub(super) cut: u32,
    /// The first press, once the mines are laid.
    pub(super) start: Option<Cell>,
    /// Row by row; empty until the mines are laid.
    pub(super) mines: Vec<bool>,
    pub(super) tiles: Vec<State>,
    pub(super) status: Status,
    pub(super) presses: u32,
    pub(super) played_ms: u64,
    pub(super) helped: bool,
    pub(super) went_on: bool,
    pub(super) again: bool,
}

/// The streams of random numbers of a board: the picture's, which is split
/// off first and so tells nothing about the other, and the mines'.
fn streams(number: u64, day: Option<Date>) -> (Random, Random) {
    let mut mines = match day {
        Some(day) => Random::for_day(day, "mosaic"),
        None => Random::from_seed(number),
    };
    (mines.split(), mines)
}

/// The next picture: one not yet `found`, or any once all are.
fn choose_picture(random: &mut Random, found: u32) -> u8 {
    let unfound: Vec<u8> = (0..PICTURES).filter(|&p| found & (1 << p) == 0).collect();
    match random.pick(&unfound) {
        Some(&picture) => picture,
        // Below PICTURES, which is a u8.
        None => random.below(u32::from(PICTURES)) as u8,
    }
}

impl Game {
    /// A new board of `size` and `kind` whose mines and picture follow from
    /// `number`. A picture whose bit is set in `found` comes again only once
    /// all are found.
    #[must_use]
    pub fn new(size: Size, kind: Kind, number: u64, found: u32) -> Game {
        let size = size.within_bounds();
        let (mut pictures, _) = streams(number, None);
        let picture = choose_picture(&mut pictures, found);
        Game {
            size,
            kind,
            number,
            day: None,
            picture,
            cut: pictures.below(u32::MAX),
            start: None,
            mines: Vec::new(),
            tiles: vec![State::Closed; size.grid().len()],
            status: Status::Waiting,
            presses: 0,
            played_ms: 0,
            helped: false,
            went_on: false,
            again: false,
        }
    }

    /// The board of `day`: Medium, never a guess, the same for everybody,
    /// with its clearing open.
    #[must_use]
    pub fn today(day: Date, found: u32) -> Game {
        let (mut pictures, mut mines) = streams(0, Some(day));
        let mut game = Game::new(Size::Medium, Kind::NoGuess, 0, found);
        game.day = Some(day);
        game.picture = choose_picture(&mut pictures, found);
        game.cut = pictures.below(u32::MAX);
        let grid = game.grid();
        // A Medium board has 256 tiles.
        let start = mines.below(grid.len() as u32) as usize;
        game.lay_from(grid.cell(start), &mut mines, &mut Budget::new(lay::STEPS, &NEVER));
        game.flood(start, &mut Vec::new());
        game
    }

    /// The board's shape.
    #[must_use]
    pub fn grid(&self) -> Grid {
        self.size.grid()
    }

    /// Where the game stands.
    #[must_use]
    pub fn status(&self) -> Status {
        self.status
    }

    /// The day of a day's board.
    #[must_use]
    pub fn day(&self) -> Option<Date> {
        self.day
    }

    /// The time on its clock, in milliseconds.
    #[must_use]
    pub fn played_ms(&self) -> u64 {
        self.played_ms
    }

    /// Whether it can go on, and has something to go on with: an open tile
    /// that took a press, or a flag.
    #[must_use]
    pub fn has_begun(&self) -> bool {
        self.is_under_way() && (self.presses > 0 || self.status == Status::Playing)
    }

    /// Whether the mines are laid, as they are from the first press on.
    #[must_use]
    pub fn is_laid(&self) -> bool {
        !self.mines.is_empty()
    }

    /// Lays the mines around the first press at `cell`, without opening it.
    /// Laying a board that needs no guess can take a while on a large one:
    /// another thread ends it by setting `stop`, and nothing is laid then.
    /// Nothing is done either when the mines are laid, when `cell` is off the
    /// board or when a flag keeps it closed, as the press then opens nothing
    /// and the next one is the first.
    pub fn lay(&mut self, cell: Cell, stop: &AtomicBool) {
        let grid = self.grid();
        if self.is_laid() || !grid.has(cell) || self.tiles[grid.index(cell)] != State::Closed {
            return;
        }
        let (_, mut random) = streams(self.number, self.day);
        let kind = self.kind;
        self.lay_from(cell, &mut random, &mut Budget::new(lay::STEPS, stop));
        if stop.load(Ordering::Relaxed) {
            self.kind = kind;
            self.mines = Vec::new();
            self.start = None;
        }
    }

    pub(super) fn lay_from(&mut self, start: Cell, random: &mut Random, budget: &mut Budget<'_>) {
        let grid = self.grid();
        let at = grid.index(start);
        if self.kind == Kind::NoGuess {
            match lay::without_a_guess(grid, self.size.mines(), at, random, budget) {
                Some(mines) => self.mines = mines,
                // The board is then what it says it is.
                None => self.kind = Kind::Any,
            }
        }
        if self.kind == Kind::Any {
            self.mines = lay::anywhere(grid, self.size.mines(), at, random);
        }
        self.start = Some(start);
    }

    /// Presses the tile at `cell`. A closed tile opens. An open number with
    /// as many flags around it as it says opens the other tiles around it.
    /// The first press lays the mines.
    pub fn open(&mut self, cell: Cell) -> Events {
        let mut events = Events::new();
        if !self.grid().has(cell) || !self.is_under_way() {
            return events;
        }
        self.lay(cell, &NEVER);
        let at = self.grid().index(cell);
        let targets: Vec<usize> = match self.tiles[at] {
            State::Closed => vec![at],
            State::Open => self.chord(at),
            State::Flagged | State::Marked => Vec::new(),
        };
        if targets.is_empty() {
            return events;
        }
        self.status = Status::Playing;
        self.presses = self.presses.saturating_add(1);
        if let Some(&mine) = targets.iter().find(|&&tile| self.mines[tile]) {
            let cell = self.grid().cell(mine);
            self.status = Status::Lost(cell);
            events.push(Event::Lost(cell));
            return events;
        }
        let mut opened = Vec::new();
        for tile in targets {
            self.flood(tile, &mut opened);
        }
        self.finish(opened, &mut events);
        events
    }

    /// Whether it is neither won nor lost.
    #[must_use]
    pub fn is_under_way(&self) -> bool {
        matches!(self.status, Status::Waiting | Status::Playing)
    }

    /// The tiles that a press on the open number at `at` opens.
    fn chord(&self, at: usize) -> Vec<usize> {
        let flags = self
            .grid()
            .around(at)
            .filter(|&near| matches!(self.tiles[near], State::Flagged | State::Marked))
            .count();
        let number = self.number_at(at);
        if number == 0 || flags != usize::from(number) {
            return Vec::new();
        }
        self.grid().around(at).filter(|&near| self.tiles[near] == State::Closed).collect()
    }

    /// The mines around the tile at `at`.
    pub(super) fn number_at(&self, at: usize) -> u8 {
        // At most eight.
        self.grid().around(at).filter(|&near| self.mines.get(near) == Some(&true)).count() as u8
    }

    /// Opens the safe tile at `from` and, from each tile with no mine around
    /// it, its neighbors, adding them to `opened`. A flag keeps its tile
    /// closed.
    fn flood(&mut self, from: usize, opened: &mut Vec<Cell>) {
        if self.tiles[from] != State::Closed {
            return;
        }
        let grid = self.grid();
        self.tiles[from] = State::Open;
        let mut next = opened.len();
        opened.push(grid.cell(from));
        while let Some(&cell) = opened.get(next) {
            next += 1;
            let at = grid.index(cell);
            if self.number_at(at) != 0 {
                continue;
            }
            for near in grid.around(at) {
                if self.tiles[near] == State::Closed {
                    self.tiles[near] = State::Open;
                    opened.push(grid.cell(near));
                }
            }
        }
    }

    fn finish(&mut self, opened: Vec<Cell>, events: &mut Events) {
        let Some(&last) = opened.last() else { return };
        events.push(Event::Opened(opened));
        if self.is_cleared() {
            self.status = Status::Won;
            events.push(Event::Won { last });
        }
    }

    fn is_cleared(&self) -> bool {
        self.is_laid()
            && self.tiles.iter().zip(&self.mines).all(|(&tile, &mine)| mine || tile == State::Open)
    }

    /// Sets a flag on the closed tile at `cell`, or takes it off. A flag the
    /// game set stays.
    pub fn flag(&mut self, cell: Cell) -> Events {
        if !self.grid().has(cell) || !self.is_under_way() {
            return Events::new();
        }
        let at = self.grid().index(cell);
        let (state, event) = match self.tiles[at] {
            State::Closed => (State::Flagged, Event::Flagged(cell)),
            State::Flagged => (State::Closed, Event::Unflagged(cell)),
            State::Marked | State::Open => return Events::new(),
        };
        self.tiles[at] = state;
        self.presses = self.presses.saturating_add(1);
        vec![event]
    }

    /// Adds `ms` milliseconds to the clock, while the game is being played.
    pub fn add_time(&mut self, ms: u32) {
        if self.status == Status::Playing {
            self.played_ms = self.played_ms.saturating_add(u64::from(ms));
        }
    }

    /// Marks the game as played with help, such as a move of an AI client.
    pub fn mark_helped(&mut self) {
        self.helped = true;
    }

    /// Goes on after a loss: the mine pressed gets a flag, and the game no
    /// longer counts for a time. Answers whether there was a loss to go on
    /// from.
    pub fn go_on(&mut self) -> bool {
        let Status::Lost(cell) = self.status else { return false };
        let at = self.grid().index(cell);
        self.tiles[at] = State::Marked;
        self.status = Status::Playing;
        self.went_on = true;
        true
    }

    /// Starts the same board over, with the clearing of its first press
    /// open. It counts for neither a time nor a picture from then on.
    pub fn start_again(&mut self) {
        let Some(start) = self.start else { return };
        self.tiles.fill(State::Closed);
        self.status = Status::Waiting;
        self.played_ms = 0;
        self.went_on = false;
        self.again = true;
        let mut opened = Vec::new();
        self.flood(self.grid().index(start), &mut opened);
        // A day's clearing is given, and another board's took a press.
        self.presses = u32::from(self.day.is_none());
        if self.is_cleared() {
            self.status = Status::Won;
        }
    }

    /// The fewest opens that clear the board from where it began: one for
    /// each region without numbers, and one for each number beside none.
    pub(super) fn needed(&self) -> u32 {
        let grid = self.grid();
        let mut seen = vec![false; grid.len()];
        let mut needed: u32 = 0;
        let mut waiting = Vec::new();
        for at in 0..grid.len() {
            if seen[at] || self.mines[at] || self.number_at(at) != 0 {
                continue;
            }
            needed += 1;
            seen[at] = true;
            waiting.push(at);
            while let Some(tile) = waiting.pop() {
                for near in grid.around(tile) {
                    if !std::mem::replace(&mut seen[near], true) && self.number_at(near) == 0 {
                        waiting.push(near);
                    }
                }
            }
        }
        let alone = seen.iter().zip(&self.mines).filter(|&(&seen, &mine)| !seen && !mine).count();
        // At most one for each tile.
        needed += alone as u32;
        needed.saturating_sub(u32::from(self.day.is_some()))
    }

    /// Whether a kept game is one that can be played: a file may have been
    /// edited.
    fn sound(&self) -> bool {
        let grid = self.grid();
        let in_bounds = self.size == self.size.within_bounds()
            && self.picture < PICTURES
            && self.tiles.len() == grid.len()
            && self.day.is_none_or(|_| self.size == Size::Medium);
        if !in_bounds {
            return false;
        }
        let Some(start) = self.start else {
            return self.mines.is_empty()
                && self.status == Status::Waiting
                && self.tiles.iter().all(|&t| matches!(t, State::Closed | State::Flagged));
        };
        let laid = self.mines.len() == grid.len()
            && self.mines.iter().filter(|&&mine| mine).count() == usize::from(self.size.mines())
            && grid.has(start)
            && !self.mines[grid.index(start)]
            && self.tiles.iter().zip(&self.mines).all(|(&tile, &mine)| match tile {
                State::Open => !mine,
                State::Marked => mine,
                State::Closed | State::Flagged => true,
            });
        laid && match self.status {
            Status::Won => self.is_cleared(),
            Status::Waiting | Status::Playing => !self.is_cleared(),
            Status::Lost(cell) => {
                grid.has(cell)
                    && self.mines[grid.index(cell)]
                    && self.tiles[grid.index(cell)] != State::Marked
            }
        }
    }
}

impl Serialize for Game {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Game::serialize(self, serializer)
    }
}

impl<'de> Deserialize<'de> for Game {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Game, D::Error> {
        let game = Game::deserialize(deserializer)?;
        if game.sound() { Ok(game) } else { Err(D::Error::custom("not a game of Mine Mosaic")) }
    }
}
