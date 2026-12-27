// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From what is [`Seen`] to words: what a tile is, what a press did, how a
//! board stands, and why it was lost. The window hands the [`Text`] to
//! DukUI, for a page, the screen reader and an AI client alike. The messages
//! are in `i18n/en-US/main.ftl`.

use dukui::stored::SetAside;
use dukui::{Text, t};

use crate::kept::Results;
use crate::rules::seen::{Seen, Tile};
use crate::rules::{Cell, Event, Reason, Status, Why};
use crate::solver::{Rule, Step};

/// How many rings have a color of their own, by which a step names its
/// numbers.
pub const RINGS: usize = 3;

/// The most lines a reason is told in.
const MOST_LINES: usize = 4;

/// What `tile` is, in a few words.
fn what(tile: Tile) -> Text {
    match tile {
        Tile::Closed => t!("tile-closed"),
        Tile::Flagged => t!("tile-flagged"),
        Tile::Marked => t!("tile-marked"),
        Tile::Open(mines) => t!("tile-open", mines = mines),
        Tile::Mine => t!("tile-mine"),
        Tile::Blown => t!("tile-blown"),
        Tile::Wrong => t!("tile-wrong"),
    }
}

/// The tile at `cell`: "Row 4, column 7, closed, flagged".
#[must_use]
pub fn tile(seen: &Seen, cell: Cell) -> Text {
    let tile = seen.tiles[seen.size.grid().index(cell)];
    t!("tile-at", row = cell.y + 1, column = cell.x + 1, what = what(tile))
}

/// The same with what "Why?" has to say of it, once it was `told`.
#[must_use]
pub fn marked(seen: &Seen, told: Option<&Told>, cell: Cell) -> Text {
    let name = tile(seen, cell);
    let Some(told) = told else { return name };
    if told.safe.contains(&cell) {
        return t!("tile-was-safe", tile = name);
    }
    match told.rings.iter().position(|&ring| ring == cell) {
        Some(at) => t!("tile-ringed", tile = name, ring = at + 1),
        None => name,
    }
}

/// What a press that brought `events` did, in one sentence.
#[must_use]
pub fn change(seen: &Seen, events: &[Event]) -> Option<Text> {
    Some(match events.last()? {
        Event::Opened(cells) => match cells[..] {
            [cell] => what(seen.tiles[seen.size.grid().index(cell)]),
            _ => t!("say-opened", tiles = cells.len()),
        },
        Event::Flagged(_) => t!("say-flagged", mines = seen.mines_left),
        Event::Unflagged(_) => t!("say-unflagged", mines = seen.mines_left),
        Event::Lost(_) => t!("lost"),
        Event::Won { .. } => t!("say-won", picture = picture_name(seen.picture)),
    })
}

/// The name of the picture of `number`, from 0.
#[must_use]
pub fn picture_name(number: u8) -> Text {
    t!("picture-name", picture = number + 1)
}

/// What the picture and the numbers over the board are for a screen reader.
#[must_use]
pub fn board(seen: &Seen) -> Text {
    let grid = seen.size.grid();
    match seen.status {
        Status::Won => t!("board-won", picture = picture_name(seen.picture)),
        _ => t!("board-about", columns = grid.columns, rows = grid.rows, mines = seen.mines_left),
    }
}

/// The board as an AI client reads it, a line for each row: `#` a closed
/// tile, `F` one with a flag, 0 to 8 an open one. After a loss `*` is a mine,
/// `X` the one that was pressed and `!` a flag where no mine is.
#[must_use]
pub fn rows(seen: &Seen) -> Vec<String> {
    let letter = |tile: &Tile| match tile {
        Tile::Closed => '#',
        Tile::Flagged | Tile::Marked => 'F',
        Tile::Open(mines) => char::from(b'0' + mines),
        Tile::Mine => '*',
        Tile::Blown => 'X',
        Tile::Wrong => '!',
    };
    let columns = usize::from(seen.size.grid().columns);
    seen.tiles.chunks(columns).map(|row| row.iter().map(letter).collect()).collect()
}

/// How the board stands, sentence by sentence, as an AI client hears it. It
/// says nothing that [`Seen`] does not hold.
#[must_use]
pub fn status(seen: &Seen) -> Vec<Text> {
    let mut said = vec![match seen.status {
        Status::Waiting => t!("say-waiting"),
        Status::Playing => t!("say-playing"),
        Status::Won => t!("say-won", picture = picture_name(seen.picture)),
        Status::Lost(_) => t!("lost"),
    }];
    if seen.status != Status::Won {
        said.push(t!("say-mines-left", mines = seen.mines_left));
    }
    for (is_so, words) in [
        (seen.helped, t!("say-helped")),
        (seen.went_on, t!("say-went-on")),
        (seen.again, t!("say-again")),
    ] {
        said.extend(is_so.then_some(words));
    }
    said
}

/// Why a board was lost, as it is told: the heading, what can be known, and
/// the steps to it.
#[derive(Clone, Debug)]
pub struct Told {
    /// The heading.
    pub title: Text,
    /// What the steps show, or that nothing was certain.
    pub about: Text,
    /// One to four steps, or none.
    pub steps: Vec<Text>,
    /// The numbers with a ring, in the order of their colors.
    pub rings: Vec<Cell>,
    /// The tiles that were safe.
    pub safe: Vec<Cell>,
}

/// Tells `why`, which is about `seen`.
#[must_use]
pub fn why(seen: &Seen, why: &Why) -> Told {
    let safe = why.safe.as_ref().map_or_else(Vec::new, |reason| reason.safe.clone());
    let told = |about: Text, reason: &Reason| Told {
        title: t!("lost"),
        about,
        steps: steps(seen, reason),
        rings: reason.rings.clone(),
        safe: safe.clone(),
    };
    match (&why.mine, &why.safe) {
        (Some(mine), None) => told(t!("why-mine"), mine),
        (Some(mine), Some(_)) => told(t!("why-mine-and-safe", tiles = safe.len()), mine),
        (None, Some(reason)) => told(t!("why-safe", tiles = safe.len()), reason),
        (None, None) => {
            let (title, about) = luck(why);
            Told { title, about, steps: Vec::new(), rings: Vec::new(), safe }
        }
    }
}

/// What is said where nothing was certain, or was not found to be.
fn luck(why: &Why) -> (Text, Text) {
    let Some(likely) = why.likely else { return (t!("lost"), t!("why-unknown")) };
    let about = match why.least.filter(|least| least.0 < likely.0) {
        Some(least) => t!("why-luck-better", odds = odds(likely), least = odds(least)),
        None => t!("why-luck-best", odds = odds(likely)),
    };
    (t!("why-luck"), about)
}

/// So many ways of all, as people say it: "1 time in 3".
fn odds((some, all): (u128, u128)) -> Text {
    let (other, all) = (all.saturating_sub(some).max(1), all.max(1));
    // The nearest of 1 in n and of all but 1 in n.
    let nearest = |part: u128| ((all + part / 2) / part.max(1)).clamp(2, 100) as u32;
    if some <= other {
        t!("odds", times = 1, of = nearest(some.max(1)))
    } else {
        let of = nearest(other);
        t!("odds", times = of - 1, of = of)
    }
}

/// The steps of `reason`, each a line.
fn steps(seen: &Seen, reason: &Reason) -> Vec<Text> {
    let mut lines = Vec::new();
    let mut mines: Vec<Cell> = Vec::new();
    let last = reason.steps.len();
    for (at, step) in reason.steps.iter().enumerate() {
        let told = Telling { seen, reason, mines: &mines };
        // The last step may take two lines, as people reason, where there is
        // room for them.
        let split = at + 1 == last && last < MOST_LINES;
        lines.extend(told.step(step, split));
        mines.extend(&step.mines);
    }
    lines
}

/// A step's words, after the tiles in `mines` were told to be mines.
struct Telling<'a> {
    seen: &'a Seen,
    reason: &'a Reason,
    mines: &'a [Cell],
}

impl Telling<'_> {
    fn step(&self, step: &Step, split: bool) -> Vec<Text> {
        let shows_mines = !step.mines.is_empty();
        let shown = step.mines.len() + step.safe.len();
        match (step.rule, &step.numbers[..]) {
            (Rule::One, &[number]) if shows_mines => vec![self.all_mines(number)],
            (Rule::One, &[number]) => self.all_found(number, split),
            (Rule::Two | Rule::Three, numbers) => {
                let numbers = self.numbers(numbers);
                vec![if shows_mines {
                    t!("step-together-mines", numbers = numbers, tiles = shown)
                } else {
                    t!("step-together-safe", numbers = numbers, tiles = shown)
                }]
            }
            (Rule::Count, numbers) => vec![self.counted(numbers, shows_mines, shown)],
            (Rule::One | Rule::AllWays, _) if shows_mines => vec![t!("step-all-ways-mine")],
            (Rule::One | Rule::AllWays, _) => vec![t!("step-all-ways-safe", tiles = shown)],
        }
    }

    /// A number that touches no more closed tiles than it says.
    fn all_mines(&self, cell: Cell) -> Text {
        let number = self.number(cell);
        let mines = self.says(cell);
        if self.closed_around(cell) == usize::from(mines) {
            t!("step-one-mines", number = number, mines = mines)
        } else {
            // The others are safe, as a step before showed.
            t!("step-one-mines-beside-safe", number = number, mines = mines)
        }
    }

    /// A number whose mines are all known.
    fn all_found(&self, cell: Cell, split: bool) -> Vec<Text> {
        let (number, mines) = (self.number(cell), self.says(cell));
        // A mine that only one number was told by is the same one here.
        let same = mines == 1 && self.mines.iter().any(|&tile| touches(cell, tile));
        let has = if same {
            t!("step-one-same", number = number)
        } else {
            t!("step-one-found", number = number, mines = mines)
        };
        if split { vec![has, t!("step-so-safe")] } else { vec![t!("step-and-safe", has = has)] }
    }

    /// The mines left on the whole board.
    fn counted(&self, numbers: &[Cell], shows_mines: bool, shown: usize) -> Text {
        let mines = self.seen.size.mines();
        match (shows_mines, numbers.is_empty()) {
            (false, true) => t!("step-count-safe", mines = mines, tiles = shown),
            (false, false) => {
                let numbers = self.numbers(numbers);
                t!("step-count-safe-with", mines = mines, numbers = numbers, tiles = shown)
            }
            (true, true) => t!("step-count-mines", mines = mines, tiles = shown),
            (true, false) => {
                let numbers = self.numbers(numbers);
                t!("step-count-mines-with", mines = mines, numbers = numbers, tiles = shown)
            }
        }
    }

    /// What the open tile at `cell` says.
    fn says(&self, cell: Cell) -> u8 {
        match self.seen.tiles[self.seen.size.grid().index(cell)] {
            Tile::Open(mines) => mines,
            _ => 0,
        }
    }

    fn closed_around(&self, cell: Cell) -> usize {
        let grid = self.seen.size.grid();
        let is_closed = |&at: &usize| !matches!(self.seen.tiles[at], Tile::Open(_));
        grid.around(grid.index(cell)).filter(is_closed).count()
    }

    /// The number at `cell` by its ring, and by its place where it stands
    /// beside the first one: "the 1 to its left, ringed in blue".
    fn number(&self, cell: Cell) -> Text {
        let says = self.says(cell);
        let ring = self.reason.rings.iter().position(|&ring| ring == cell).unwrap_or(RINGS);
        if ring >= RINGS {
            return t!("number-at", number = says, row = cell.y + 1, column = cell.x + 1);
        }
        let first = self.reason.rings[0];
        let side = match (
            i16::from(cell.x) - i16::from(first.x),
            i16::from(cell.y) - i16::from(first.y),
        ) {
            (-1, 0) => "left",
            (1, 0) => "right",
            (0, -1) => "above",
            (0, 1) => "below",
            _ => "none",
        };
        t!("number-ringed", number = says, ring = ring + 1, side = side)
    }

    /// Several numbers, named together: by their rings, or as those with a
    /// ring where they are many.
    fn numbers(&self, numbers: &[Cell]) -> Text {
        let name = |cell: &Cell| {
            let ring = self.reason.rings.iter().position(|ring| ring == cell);
            t!(
                "number-with",
                number = self.says(*cell),
                ring = ring.map_or(RINGS + 1, |ring| ring + 1),
                row = cell.y + 1,
                column = cell.x + 1
            )
        };
        match numbers {
            [one, two] => t!("numbers-two", one = name(one), two = name(two)),
            [one, two, three] => {
                t!("numbers-three", one = name(one), two = name(two), three = name(three))
            }
            [one] => name(one),
            _ => t!("numbers-ringed"),
        }
    }
}

fn touches(cell: Cell, other: Cell) -> bool {
    cell != other && cell.x.abs_diff(other.x) <= 1 && cell.y.abs_diff(other.y) <= 1
}

/// What is said once of a damaged file: what it held, and what became of it.
#[must_use]
pub fn aside(aside: &SetAside) -> [Text; 2] {
    let what = if aside.holds::<Results>() { t!("aside-results") } else { t!("aside-game") };
    let file = Text::data(&aside.name);
    let about = if aside.yesterday {
        t!("aside-yesterday", file = file)
    } else {
        t!("aside-file", file = file)
    };
    [what, about]
}

#[cfg(test)]
mod tests;
