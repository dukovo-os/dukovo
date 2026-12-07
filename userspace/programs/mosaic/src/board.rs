// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The board of Mine Mosaic: its tiles, uncovering, flags, clearing around
//! a number, and the ways a game ends.
//!
//! A board starts unlaid. The first uncover asks [`make::lay`] for the
//! mines, passing the clicked tile, so that tile and its neighbors never
//! hold one. From then on a tile is hidden, flagged or open, and
//! [`Board::shown`] says what the player sees on it.
//!
//! Uncovering a tile with no mines around it opens its neighbors too. The
//! spread works through a list of tiles to visit that doubles as the
//! answer, so the largest board cannot run out of stack and the opened
//! tiles come back in the order of their distance from the click, which
//! the drawing lifts outward. A flagged tile is never opened by the
//! spread: a flag beside an empty tile is wrong, and the player takes it
//! off to finish the board.
//!
//! The solver and the board maker work on plain positions, not on this
//! type: [`Board::position`] gives the solver what is showing, flags left
//! out, because a player's flag can be wrong. When a rule here misbehaves,
//! start with the tests at the bottom of this file.

use std::fmt;

use game_kit::random::Random;

use crate::make;
use crate::solver::Position;

/// The narrowest board.
pub const MIN_WIDTH: usize = 8;
/// The widest board.
pub const MAX_WIDTH: usize = 40;
/// The lowest board.
pub const MIN_HEIGHT: usize = 8;
/// The highest board.
pub const MAX_HEIGHT: usize = 24;

/// The share of the tiles, in percent, that a No-guess board may hold as
/// mines. Above it the boards are slow to find and too often need the
/// mines-left count.
const NO_GUESS_PERCENT: usize = 21;

/// Which kind of board is laid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Mines at random away from the first click; the end may need a guess.
    Classic,
    /// Mines laid and adjusted until the solver clears the board from the
    /// first click with no guess.
    NoGuess,
}

/// The three sizes whose times can be compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// 9 by 9 with 10 mines.
    Small,
    /// 16 by 16 with 40 mines.
    Medium,
    /// 30 by 16 with 99 mines.
    Large,
}

impl Size {
    /// The width, height and mines of this size.
    #[must_use]
    pub const fn shape(self) -> Shape {
        match self {
            Size::Small => Shape { width: 9, height: 9, mines: 10 },
            Size::Medium => Shape { width: 16, height: 16, mines: 40 },
            Size::Large => Shape { width: 30, height: 16, mines: 99 },
        }
    }
}

/// The width, height and mine count of a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Tiles across.
    pub width: usize,
    /// Tiles down.
    pub height: usize,
    /// Mines on the board.
    pub mines: usize,
}

impl Shape {
    /// How many tiles the board has.
    #[must_use]
    pub const fn tiles(self) -> usize {
        self.width * self.height
    }

    /// The most mines a board of this width and height may hold in `kind`:
    /// all but nine tiles for Classic, which keeps the first click's nine
    /// clear, and a share of them for No-guess.
    #[must_use]
    pub const fn most_mines(self, kind: Kind) -> usize {
        match kind {
            Kind::Classic => self.tiles() - 9,
            Kind::NoGuess => self.tiles() * NO_GUESS_PERCENT / 100,
        }
    }
}

/// What is wrong with the shape asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// The width is outside [`MIN_WIDTH`] to [`MAX_WIDTH`].
    Width,
    /// The height is outside [`MIN_HEIGHT`] to [`MAX_HEIGHT`].
    Height,
    /// The mines are none, or more than [`Shape::most_mines`].
    Mines,
}

impl fmt::Display for Invalid {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Invalid::Width => write!(out, "a board is {MIN_WIDTH} to {MAX_WIDTH} tiles wide"),
            Invalid::Height => write!(out, "a board is {MIN_HEIGHT} to {MAX_HEIGHT} tiles high"),
            Invalid::Mines => write!(out, "a board holds at least one mine and not too many"),
        }
    }
}

impl std::error::Error for Invalid {}

/// One tile's place: `x` columns from the left and `y` rows from the top,
/// both counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tile {
    /// The column.
    pub x: usize,
    /// The row.
    pub y: usize,
}

impl Tile {
    /// The tile at `index` on a board `width` tiles across, counted along
    /// the rows from the top left.
    #[must_use]
    pub const fn at(index: usize, width: usize) -> Tile {
        Tile { x: index % width, y: index / width }
    }

    /// This tile's number along the rows on a board `width` tiles across.
    #[must_use]
    pub const fn index(self, width: usize) -> usize {
        self.y * width + self.x
    }
}

/// The tiles that touch one tile, at most eight, in order along the rows.
///
/// A plain array and a counter, since the solver and the board maker ask
/// for the neighbors of every tile again and again and the iterator
/// adapters cost several times as much in a debug build.
pub(crate) struct Around {
    cells: [usize; 8],
    len: usize,
    next: usize,
}

impl Iterator for Around {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        if self.next == self.len {
            return None;
        }
        self.next += 1;
        Some(self.cells[self.next - 1])
    }
}

/// The indexes of the tiles that touch `index`, at most eight, along the
/// rows.
pub(crate) fn around(width: usize, height: usize, index: usize) -> Around {
    let (x, y) = (index % width, index / width);
    let mut near = Around { cells: [0; 8], len: 0, next: 0 };
    for row in y.saturating_sub(1)..=(y + 1).min(height - 1) {
        for column in x.saturating_sub(1)..=(x + 1).min(width - 1) {
            if (row, column) != (y, x) {
                near.cells[near.len] = row * width + column;
                near.len += 1;
            }
        }
    }
    near
}

/// What a tile shows the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// An unopened tile.
    Hidden,
    /// A tile the player flagged.
    Flag,
    /// An open tile and the mines around it, 0 to 8.
    Number(u8),
    /// A mine uncovered when the game was lost, other than the one hit.
    Mine,
    /// The mine whose uncovering lost the game.
    Hit,
    /// A flag on a tile with no mine, shown once the game is lost.
    WrongFlag,
}

/// How a game stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Tiles are still to be uncovered.
    Playing,
    /// Every safe tile is open.
    Won,
    /// A mine was uncovered, this one.
    Lost {
        /// The mine that was hit.
        hit: Tile,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Hidden,
    Flagged,
    Open,
}

/// A board of tiles, the mines under them once laid, and the game's state.
#[derive(Clone, Debug)]
pub struct Board {
    shape: Shape,
    kind: Kind,
    /// Which tiles hold a mine; empty until the first uncover lays them.
    mines: Vec<bool>,
    marks: Vec<Mark>,
    first: Option<Tile>,
    flags: usize,
    opened: usize,
    state: State,
}

impl Board {
    /// An unlaid board of `shape` and `kind`.
    ///
    /// # Errors
    ///
    /// [`Invalid`] says which part of the shape is out of range.
    pub fn new(shape: Shape, kind: Kind) -> Result<Board, Invalid> {
        if !(MIN_WIDTH..=MAX_WIDTH).contains(&shape.width) {
            return Err(Invalid::Width);
        }
        if !(MIN_HEIGHT..=MAX_HEIGHT).contains(&shape.height) {
            return Err(Invalid::Height);
        }
        if !(1..=shape.most_mines(kind)).contains(&shape.mines) {
            return Err(Invalid::Mines);
        }
        Ok(Board {
            shape,
            kind,
            mines: Vec::new(),
            marks: vec![Mark::Hidden; shape.tiles()],
            first: None,
            flags: 0,
            opened: 0,
            state: State::Playing,
        })
    }

    /// The same board, laid as it is, for playing it a second time: every
    /// tile hidden again but the region the first uncover opened, so the
    /// second game starts where the first did and a No-guess board keeps
    /// its promise. An unlaid board comes back unlaid.
    #[must_use]
    pub fn again(&self) -> Board {
        let mut board = Board {
            marks: vec![Mark::Hidden; self.shape.tiles()],
            flags: 0,
            opened: 0,
            state: State::Playing,
            ..self.clone()
        };
        if let Some(first) = self.first {
            board.open_spreading(&[first.index(self.shape.width)]);
            board.win_if_cleared();
        }
        board
    }

    /// The board's width, height and mines.
    #[must_use]
    pub fn shape(&self) -> Shape {
        self.shape
    }

    /// The kind of board.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// How the game stands.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    /// The tile the first uncover was made on, once there was one.
    #[must_use]
    pub fn first_click(&self) -> Option<Tile> {
        self.first
    }

    /// How many tiles are open.
    #[must_use]
    pub fn opened(&self) -> usize {
        self.opened
    }

    /// The mines minus the flags, which is below zero when the player has
    /// flagged more tiles than there are mines.
    #[must_use]
    pub fn mines_left(&self) -> isize {
        // Both counts are at most the 960 tiles of the largest board.
        self.shape.mines as isize - self.flags as isize
    }

    /// What the tile `at` shows.
    #[must_use]
    pub fn shown(&self, at: Tile) -> Shown {
        let index = at.index(self.shape.width);
        match self.marks[index] {
            Mark::Open => Shown::Number(self.number(index)),
            Mark::Flagged => {
                if matches!(self.state, State::Lost { .. }) && !self.mines[index] {
                    Shown::WrongFlag
                } else {
                    Shown::Flag
                }
            }
            Mark::Hidden => match self.state {
                State::Lost { hit } if hit == at => Shown::Hit,
                State::Lost { .. } if self.mines[index] => Shown::Mine,
                _ => Shown::Hidden,
            },
        }
    }

    /// What is showing, for the solver: the open numbers and the hidden
    /// tiles. Flags are left out, since a flag can be wrong.
    #[must_use]
    pub fn position(&self) -> Position {
        let cells = (0..self.marks.len())
            .map(|index| (self.marks[index] == Mark::Open).then(|| self.number(index)))
            .collect();
        Position::from_cells(self.shape.width, self.shape.height, self.shape.mines, cells)
    }

    /// Uncovers `at` and returns the tiles it opened, nearest to the click
    /// first. Nothing happens, and nothing is returned, when the game is
    /// over or the tile is flagged or already open. The first uncover lays
    /// the mines with `random`; uncovering a mine ends the game and opens
    /// nothing.
    ///
    /// # Panics
    ///
    /// When `at` is outside the board.
    pub fn uncover(&mut self, at: Tile, random: &mut Random) -> Vec<Tile> {
        let index = at.index(self.shape.width);
        if self.state != State::Playing || self.marks[index] != Mark::Hidden {
            return Vec::new();
        }
        if self.mines.is_empty() {
            self.mines = make::lay(self.kind, self.shape, at, random);
            self.first = Some(at);
        }
        if self.mines[index] {
            self.state = State::Lost { hit: at };
            return Vec::new();
        }
        let opened = self.open_spreading(&[index]);
        self.win_if_cleared();
        self.tiles_of(&opened)
    }

    /// Opens the hidden, unflagged neighbors of the open number at `at`,
    /// when the flags around it equal its number, and returns the tiles
    /// opened, nearest first. A wrong flag there makes this uncover a mine
    /// and lose the game; the neighbors that are safe still open. Nothing
    /// happens on a tile that is not an open number with matching flags.
    ///
    /// # Panics
    ///
    /// When `at` is outside the board.
    pub fn clear_around(&mut self, at: Tile) -> Vec<Tile> {
        let (width, height) = (self.shape.width, self.shape.height);
        let index = at.index(width);
        if self.state != State::Playing || self.marks[index] != Mark::Open {
            return Vec::new();
        }
        let flagged = around(width, height, index).filter(|&n| self.marks[n] == Mark::Flagged);
        if flagged.count() != usize::from(self.number(index)) {
            return Vec::new();
        }
        let hidden: Vec<usize> =
            around(width, height, index).filter(|&n| self.marks[n] == Mark::Hidden).collect();
        let hit = hidden.iter().copied().find(|&n| self.mines[n]);
        let safe: Vec<usize> = hidden.into_iter().filter(|&n| !self.mines[n]).collect();
        let opened = self.open_spreading(&safe);
        match hit {
            Some(mine) => self.state = State::Lost { hit: Tile::at(mine, width) },
            None => self.win_if_cleared(),
        }
        self.tiles_of(&opened)
    }

    /// Puts a flag on the hidden tile `at`, or takes it off a flagged one,
    /// and says whether anything changed. Open tiles take no flag, and no
    /// flag changes once the game is over.
    ///
    /// # Panics
    ///
    /// When `at` is outside the board.
    pub fn toggle_flag(&mut self, at: Tile) -> bool {
        let index = at.index(self.shape.width);
        if self.state != State::Playing {
            return false;
        }
        match self.marks[index] {
            Mark::Hidden => {
                self.marks[index] = Mark::Flagged;
                self.flags += 1;
            }
            Mark::Flagged => {
                self.marks[index] = Mark::Hidden;
                self.flags -= 1;
            }
            Mark::Open => return false,
        }
        true
    }

    /// The mines around the tile `index`; only asked of a laid board.
    fn number(&self, index: usize) -> u8 {
        around(self.shape.width, self.shape.height, index)
            .fold(0, |count, other| count + u8::from(self.mines[other]))
    }

    /// Opens the hidden tiles in `seeds`, which hold no mine, and spreads
    /// from every one with no mines around it. The tiles come back in the
    /// order they were opened, which is their order of distance.
    fn open_spreading(&mut self, seeds: &[usize]) -> Vec<usize> {
        let mut order = Vec::new();
        for &seed in seeds {
            self.marks[seed] = Mark::Open;
            order.push(seed);
        }
        let mut next = 0;
        while let Some(&index) = order.get(next) {
            next += 1;
            if self.number(index) != 0 {
                continue;
            }
            for other in around(self.shape.width, self.shape.height, index) {
                if self.marks[other] == Mark::Hidden {
                    self.marks[other] = Mark::Open;
                    order.push(other);
                }
            }
        }
        self.opened += order.len();
        order
    }

    /// Ends the game as won, with every mine flagged, once all the safe
    /// tiles are open.
    fn win_if_cleared(&mut self) {
        if self.opened + self.shape.mines != self.shape.tiles() {
            return;
        }
        self.state = State::Won;
        for index in 0..self.marks.len() {
            if self.mines[index] {
                self.marks[index] = Mark::Flagged;
            }
        }
        self.flags = self.shape.mines;
    }

    fn tiles_of(&self, indexes: &[usize]) -> Vec<Tile> {
        indexes.iter().map(|&index| Tile::at(index, self.shape.width)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tile(x: usize, y: usize) -> Tile {
        Tile { x, y }
    }

    /// A board of `rows` (`*` a mine, `.` none) laid directly, so rules
    /// are tested without the board maker's choices.
    fn laid(rows: &[&str]) -> Board {
        let (width, height) = (rows[0].len(), rows.len());
        let mines: Vec<bool> = rows.iter().flat_map(|row| row.bytes().map(|b| b == b'*')).collect();
        let count = mines.iter().filter(|&&mine| mine).count();
        let shape = Shape { width, height, mines: count };
        Board {
            shape,
            kind: Kind::Classic,
            marks: vec![Mark::Hidden; shape.tiles()],
            mines,
            first: Some(tile(0, 0)),
            flags: 0,
            opened: 0,
            state: State::Playing,
        }
    }

    fn random() -> Random {
        Random::seeded(1)
    }

    /// Eight rows by eight: one mine in the top left corner.
    fn one_corner_mine() -> Board {
        laid(&[
            "*.......", "........", "........", "........", "........", "........", "........",
            "........",
        ])
    }

    #[test]
    fn the_sizes_have_the_designed_shapes() {
        assert_eq!(Size::Small.shape(), Shape { width: 9, height: 9, mines: 10 });
        assert_eq!(Size::Medium.shape(), Shape { width: 16, height: 16, mines: 40 });
        assert_eq!(Size::Large.shape(), Shape { width: 30, height: 16, mines: 99 });
    }

    #[test]
    fn a_shape_outside_the_limits_is_refused_with_its_reason() {
        let shape = |width, height, mines| Shape { width, height, mines };
        let refused = |shape, kind| Board::new(shape, kind).unwrap_err();
        assert_eq!(refused(shape(7, 9, 5), Kind::Classic), Invalid::Width);
        assert_eq!(refused(shape(41, 9, 5), Kind::Classic), Invalid::Width);
        assert_eq!(refused(shape(9, 7, 5), Kind::Classic), Invalid::Height);
        assert_eq!(refused(shape(9, 25, 5), Kind::Classic), Invalid::Height);
        assert_eq!(refused(shape(9, 9, 0), Kind::Classic), Invalid::Mines);
        assert_eq!(refused(shape(9, 9, 73), Kind::Classic), Invalid::Mines);
        assert_eq!(refused(shape(30, 16, 101), Kind::NoGuess), Invalid::Mines);
        assert!(Board::new(shape(8, 8, 55), Kind::Classic).is_ok());
        assert!(Board::new(shape(40, 24, 201), Kind::NoGuess).is_ok());
        assert!(Board::new(shape(40, 24, 202), Kind::NoGuess).is_err());
        assert!(Board::new(shape(30, 16, 99), Kind::NoGuess).is_ok());
    }

    #[test]
    fn numbers_count_the_mines_around_a_tile() {
        let mut board = laid(&[
            "*.*.....", "........", "........", "........", "........", "........", "........",
            "......**",
        ]);
        board.uncover(tile(1, 1), &mut random());
        assert_eq!(board.shown(tile(1, 1)), Shown::Number(2));
        board.uncover(tile(1, 0), &mut random());
        assert_eq!(board.shown(tile(1, 0)), Shown::Number(2));
        board.uncover(tile(7, 6), &mut random());
        assert_eq!(board.shown(tile(7, 6)), Shown::Number(2));
        board.uncover(tile(3, 3), &mut random());
        assert_eq!(board.shown(tile(3, 3)), Shown::Number(0));
    }

    #[test]
    fn an_empty_tile_spreads_to_the_numbers_at_its_edge_and_no_further() {
        let mut board = laid(&[
            "........", "........", "........", "********", "........", "........", "........",
            "........",
        ]);
        let opened = board.uncover(tile(0, 0), &mut random());
        assert_eq!(opened.len(), 24);
        assert_eq!(board.shown(tile(7, 1)), Shown::Number(0));
        assert_eq!(board.shown(tile(0, 2)), Shown::Number(2));
        assert_eq!(board.shown(tile(3, 2)), Shown::Number(3));
        assert_eq!(board.shown(tile(3, 3)), Shown::Hidden);
        assert_eq!(board.shown(tile(0, 4)), Shown::Hidden);
    }

    #[test]
    fn the_spread_returns_tiles_in_order_of_distance_from_the_click() {
        let mut board = one_corner_mine();
        let opened = board.uncover(tile(7, 7), &mut random());
        let distance = |at: Tile| (7 - at.x).max(7 - at.y);
        assert!(opened.windows(2).all(|pair| distance(pair[0]) <= distance(pair[1])));
        assert_eq!(opened[0], tile(7, 7));
        assert_eq!(opened.len(), 63);
    }

    #[test]
    fn a_flag_is_never_opened_by_the_spread_or_an_uncover() {
        let mut board = one_corner_mine();
        assert!(board.toggle_flag(tile(4, 4)));
        assert!(board.uncover(tile(4, 4), &mut random()).is_empty());
        board.uncover(tile(7, 7), &mut random());
        assert_eq!(board.shown(tile(4, 4)), Shown::Flag);
        assert_eq!(board.state(), State::Playing);
    }

    #[test]
    fn flags_toggle_and_count_against_the_mines() {
        let mut board = one_corner_mine();
        assert_eq!(board.mines_left(), 1);
        assert!(board.toggle_flag(tile(3, 3)));
        assert_eq!(board.shown(tile(3, 3)), Shown::Flag);
        assert_eq!(board.mines_left(), 0);
        assert!(board.toggle_flag(tile(4, 3)));
        assert_eq!(board.mines_left(), -1);
        assert!(board.toggle_flag(tile(3, 3)));
        assert_eq!(board.shown(tile(3, 3)), Shown::Hidden);
        assert_eq!(board.mines_left(), 0);
    }

    #[test]
    fn an_open_tile_takes_no_flag() {
        let mut board = laid(&[
            "*.......", "........", "........", "........", "........", "........", "........",
            "........",
        ]);
        board.uncover(tile(1, 0), &mut random());
        assert!(!board.toggle_flag(tile(1, 0)));
        assert_eq!(board.mines_left(), 1);
    }

    #[test]
    fn clearing_around_a_number_needs_its_flags_to_match() {
        let mut board = laid(&[
            "..*.....", "........", "........", "........", "........", "........", "........",
            "........",
        ]);
        board.uncover(tile(1, 1), &mut random());
        assert_eq!(board.shown(tile(1, 1)), Shown::Number(1));
        assert!(board.clear_around(tile(1, 1)).is_empty());
        board.toggle_flag(tile(2, 0));
        board.toggle_flag(tile(0, 2));
        assert!(board.clear_around(tile(1, 1)).is_empty());
        assert_eq!(board.shown(tile(0, 0)), Shown::Hidden);
        board.toggle_flag(tile(0, 2));
        assert!(!board.clear_around(tile(1, 1)).is_empty());
        assert_eq!(board.shown(tile(0, 0)), Shown::Number(0));
        assert_eq!(board.shown(tile(2, 0)), Shown::Flag);
    }

    #[test]
    fn clearing_around_a_hidden_tile_does_nothing() {
        let mut board = one_corner_mine();
        board.uncover(tile(1, 1), &mut random());
        assert!(board.clear_around(tile(5, 5)).is_empty());
    }

    #[test]
    fn a_wrong_flag_lets_clearing_around_a_number_hit_a_mine() {
        let mut board = laid(&[
            ".*......", "........", "........", "........", "........", "........", "........",
            "........",
        ]);
        board.uncover(tile(0, 1), &mut random());
        board.toggle_flag(tile(1, 1));
        let opened = board.clear_around(tile(0, 1));
        assert!(opened.contains(&tile(0, 0)));
        assert_eq!(board.state(), State::Lost { hit: tile(1, 0) });
        assert_eq!(board.shown(tile(1, 0)), Shown::Hit);
        assert_eq!(board.shown(tile(1, 1)), Shown::WrongFlag);
    }

    #[test]
    fn a_board_is_won_when_every_safe_tile_is_open_with_no_flags_needed() {
        let mut board = one_corner_mine();
        board.uncover(tile(7, 7), &mut random());
        assert_eq!(board.state(), State::Won);
        assert_eq!(board.shown(tile(0, 0)), Shown::Flag);
        assert_eq!(board.mines_left(), 0);
        assert_eq!(board.opened(), 63);
    }

    #[test]
    fn a_board_is_won_with_flags_in_place_too() {
        let mut board = laid(&[
            "*.......", "........", "........", "........", "........", "........", "........",
            ".......*",
        ]);
        board.toggle_flag(tile(0, 0));
        board.toggle_flag(tile(7, 7));
        board.uncover(tile(7, 0), &mut random());
        assert_eq!(board.state(), State::Won);
        assert_eq!(board.shown(tile(7, 7)), Shown::Flag);
    }

    #[test]
    fn a_lost_game_shows_the_hit_mine_the_others_and_the_wrong_flags() {
        let mut board = laid(&[
            "*.*.....", "........", "........", "........", "........", "........", "........",
            "........",
        ]);
        board.toggle_flag(tile(2, 0));
        board.toggle_flag(tile(5, 5));
        assert!(board.uncover(tile(0, 0), &mut random()).is_empty());
        assert_eq!(board.state(), State::Lost { hit: tile(0, 0) });
        assert_eq!(board.shown(tile(0, 0)), Shown::Hit);
        assert_eq!(board.shown(tile(2, 0)), Shown::Flag);
        assert_eq!(board.shown(tile(5, 5)), Shown::WrongFlag);
        assert_eq!(board.shown(tile(3, 3)), Shown::Hidden);
    }

    #[test]
    fn the_mines_that_were_not_hit_show_when_the_game_is_lost() {
        let mut board = laid(&[
            "*.*.....", "........", "........", "........", "........", "........", "........",
            "........",
        ]);
        board.uncover(tile(0, 0), &mut random());
        assert_eq!(board.shown(tile(2, 0)), Shown::Mine);
    }

    #[test]
    fn nothing_changes_once_the_game_is_over() {
        let mut board = one_corner_mine();
        board.uncover(tile(0, 0), &mut random());
        assert!(!board.toggle_flag(tile(4, 4)));
        assert!(board.uncover(tile(4, 4), &mut random()).is_empty());
        assert!(board.clear_around(tile(4, 4)).is_empty());
        assert_eq!(board.shown(tile(4, 4)), Shown::Hidden);
    }

    #[test]
    fn the_first_uncover_lays_the_mines_away_from_the_click() {
        for seed in 0..50 {
            let mut random = Random::seeded(seed);
            let mut board = Board::new(Size::Small.shape(), Kind::Classic).unwrap();
            assert_eq!(board.first_click(), None);
            let opened = board.uncover(tile(4, 4), &mut random);
            assert_eq!(board.first_click(), Some(tile(4, 4)));
            assert!(opened.len() >= 9);
            assert_eq!(board.shown(tile(4, 4)), Shown::Number(0));
        }
    }

    #[test]
    fn a_board_played_again_keeps_its_mines_and_opens_only_the_first_region() {
        let mut random = random();
        let mut board = Board::new(Size::Small.shape(), Kind::Classic).unwrap();
        let first = board.uncover(tile(4, 4), &mut random);
        let hidden = (0..81)
            .map(|index| Tile::at(index, 9))
            .find(|&at| board.shown(at) == Shown::Hidden && !board.mines[at.index(9)]);
        let hidden = hidden.expect("a Small board's first region leaves safe tiles hidden");
        board.uncover(hidden, &mut random);
        let flag =
            (0..81).map(|index| Tile::at(index, 9)).find(|&at| board.shown(at) == Shown::Hidden);
        board.toggle_flag(flag.unwrap());
        let replay = board.again();
        assert_eq!(replay.state(), State::Playing);
        assert_eq!(replay.opened(), first.len());
        assert_eq!(replay.mines_left(), 10);
        assert_eq!(replay.shown(tile(4, 4)), Shown::Number(0));
        assert_eq!(replay.shown(hidden), Shown::Hidden);
        assert_eq!(replay.mines, board.mines);
    }

    #[test]
    fn the_largest_board_with_one_mine_spreads_from_a_corner_without_overflowing() {
        let shape = Shape { width: 40, height: 24, mines: 1 };
        let mut board = Board::new(shape, Kind::Classic).unwrap();
        let opened = board.uncover(tile(0, 0), &mut Random::seeded(9));
        assert_eq!(opened.len(), 959);
        assert_eq!(board.state(), State::Won);
    }

    #[test]
    fn the_position_leaves_out_flags_and_shows_open_numbers() {
        let mut board = one_corner_mine();
        board.toggle_flag(tile(0, 0));
        board.uncover(tile(1, 1), &mut random());
        let position = board.position();
        assert_eq!(position.number(tile(1, 1)), Some(1));
        assert_eq!(position.number(tile(0, 0)), None);
        assert_eq!(position.mines(), 1);
    }
}
