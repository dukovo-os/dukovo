// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Seen`]: all a person may see of a game now. The painter, the words for a
//! screen reader and an AI client get this and nothing else, so what lies
//! under a closed tile stays hidden from all of them. While a game is played,
//! nothing in it follows from where the mines lie but the numbers of the open
//! tiles. The board's number is not in it, as it would give the mines away.

use dukui::time::Date;

use super::game::State;
use super::{Game, Kind, Size, Status};

/// A tile as it is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    /// Closed.
    Closed,
    /// Closed, with the person's flag.
    Flagged,
    /// Closed, with the flag of a mine that was pressed before the game went
    /// on. It can't be taken off.
    Marked,
    /// Open, with the number of mines around it.
    Open(u8),
    /// After a loss: a mine that had no flag.
    Mine,
    /// After a loss: the mine that was pressed.
    Blown,
    /// After a loss: a flag where no mine is.
    Wrong,
}

/// What a person may see of a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    /// The size.
    pub size: Size,
    /// What is promised about the board.
    pub kind: Kind,
    /// The day of a day's board.
    pub day: Option<Date>,
    /// Row by row.
    pub tiles: Vec<Tile>,
    /// The mines less the flags, which is below 0 with too many flags.
    pub mines_left: i32,
    /// Where the game stands.
    pub status: Status,
    /// The presses used.
    pub presses: u32,
    /// The fewest presses that would have done, once the game is over.
    pub needed: Option<u32>,
    /// The time played, in milliseconds.
    pub played_ms: u64,
    /// Whether the game was ever played with help.
    pub helped: bool,
    /// Whether it went on after a loss.
    pub went_on: bool,
    /// Whether the board was started again.
    pub again: bool,
    /// Which picture lies under the board, from 0.
    pub picture: u8,
    /// From which the picture's small tiles are cut.
    pub cut: u32,
}

impl Seen {
    /// Whether a win counts for a best time and among the wins.
    #[must_use]
    pub fn gives_time(&self) -> bool {
        !(self.helped || self.went_on || self.again)
    }

    /// Whether a win makes the picture the person's.
    #[must_use]
    pub fn gives_picture(&self) -> bool {
        !self.again
    }
}

impl Game {
    /// What a person may see now.
    #[must_use]
    pub fn seen(&self) -> Seen {
        let lost = matches!(self.status, Status::Lost(_));
        let won = self.status == Status::Won;
        let blown = match self.status {
            Status::Lost(cell) => Some(self.grid().index(cell)),
            _ => None,
        };
        let tiles: Vec<Tile> = self
            .tiles
            .iter()
            .enumerate()
            .map(|(at, &state)| {
                let mine = || self.mines.get(at) == Some(&true);
                match state {
                    State::Open => Tile::Open(self.number_at(at)),
                    State::Marked => Tile::Marked,
                    State::Flagged if lost && !mine() => Tile::Wrong,
                    State::Flagged => Tile::Flagged,
                    State::Closed if blown == Some(at) => Tile::Blown,
                    State::Closed if lost && mine() => Tile::Mine,
                    State::Closed if won => Tile::Flagged,
                    State::Closed => Tile::Closed,
                }
            })
            .collect();
        let flags =
            tiles.iter().filter(|&&tile| matches!(tile, Tile::Flagged | Tile::Marked)).count();
        // A board has at most 960 tiles.
        let mines_left = if won { 0 } else { i32::from(self.size.mines()) - flags as i32 };
        Seen {
            size: self.size,
            kind: self.kind,
            day: self.day,
            tiles,
            mines_left,
            status: self.status,
            presses: self.presses,
            needed: (lost || won).then(|| self.needed()),
            played_ms: self.played_ms,
            helped: self.helped,
            went_on: self.went_on,
            again: self.again,
            picture: self.picture,
            cut: self.cut,
        }
    }
}
