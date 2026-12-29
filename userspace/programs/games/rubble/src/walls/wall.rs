// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A wall, and the reader and the writer of its file.

use std::fmt;

use dukui::CommandArg;
use dukui::text::safe_name;
use serde::{Deserialize, Serialize};

use super::cells::{CELLS, COLUMNS, Cell, Cells, ROWS};

/// The largest file that is read. A wall with an
/// ordinary name takes under 512 bytes, and one whose name is all emoji 3 KiB.
pub const MOST_BYTES: usize = 8 * 1024;
/// The letters of a wall's name at most.
pub const NAME_LETTERS: usize = 40;

/// The first line of a file, with the version of what follows.
const FIRST_LINE: &str = "rubble 1";
/// The line of a file on which the wall's first row stands.
const FIRST_ROW: usize = 5;

/// What a brick is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CommandArg)]
pub enum Material {
    /// Breaks at a hit.
    Clay,
    /// Breaks at a hit, and often hides a capsule.
    Sandstone,
    /// Cracks at the first hit and breaks at the second.
    Stone,
    /// Stone that always holds a capsule.
    MossyStone,
    /// Breaks at a hit, and the ball flies on.
    Glass,
    /// Never breaks, and holds what it touches.
    Iron,
}

impl Material {
    /// All of them, in the order of the builder's keys 1 to 6.
    pub const ALL: [Material; 6] = [
        Material::Clay,
        Material::Sandstone,
        Material::Stone,
        Material::MossyStone,
        Material::Glass,
        Material::Iron,
    ];

    /// Its letter in a file.
    #[must_use]
    pub fn letter(self) -> char {
        match self {
            Material::Clay => 'c',
            Material::Sandstone => 's',
            Material::Stone => 't',
            Material::MossyStone => 'm',
            Material::Glass => 'g',
            Material::Iron => 'i',
        }
    }

    /// The material of `letter`, if it is one's.
    #[must_use]
    pub fn of_letter(letter: char) -> Option<Material> {
        Material::ALL.into_iter().find(|material| material.letter() == letter)
    }

    /// Whether a ball can break it.
    #[must_use]
    pub fn breaks(self) -> bool {
        self != Material::Iron
    }
}

/// The scene a wall stands in, which changes nothing about the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CommandArg)]
pub enum Place {
    /// Steps of rock at dusk.
    Quarry,
    /// Roofs and lit windows.
    OldTown,
    /// Arches before a fire.
    Glassworks,
    /// Hills at night.
    Summit,
}

impl Place {
    /// All of them, in the order of the journey.
    pub const ALL: [Place; 4] = [Place::Quarry, Place::OldTown, Place::Glassworks, Place::Summit];

    /// Its name in a file.
    fn word(self) -> &'static str {
        match self {
            Place::Quarry => "Quarry",
            Place::OldTown => "Old Town",
            Place::Glassworks => "Glassworks",
            Place::Summit => "Summit",
        }
    }
}

/// A wall of at most [`CELLS`] bricks. It is kept with serde as the text of
/// its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Wall {
    name: String,
    place: Place,
    bricks: [Option<Material>; CELLS],
}

impl Wall {
    /// An empty wall, or none if nothing of `name` can be shown.
    #[must_use]
    pub fn new(name: &str, place: Place) -> Option<Wall> {
        Some(Wall { name: safe_name(name, NAME_LETTERS)?, place, bricks: [None; CELLS] })
    }

    /// Its name: 1 to [`NAME_LETTERS`] letters, as [`safe_name`] makes it of
    /// what somebody wrote.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The scene it stands in.
    #[must_use]
    pub fn place(&self) -> Place {
        self.place
    }

    /// What stands at `cell`; nothing does outside the wall.
    #[must_use]
    pub fn brick(&self, cell: Cell) -> Option<Material> {
        if cell.is_in_wall() { self.bricks[cell.index()] } else { None }
    }

    /// The bricks, row by row.
    pub fn bricks(&self) -> impl Iterator<Item = (Cell, Material)> {
        let bricks = self.bricks.iter().enumerate();
        bricks.filter_map(|(index, brick)| Some((Cell::at(index), (*brick)?)))
    }

    /// The cells whose bricks `wanted` picks.
    #[must_use]
    pub fn cells(&self, wanted: impl Fn(Material) -> bool) -> Cells {
        self.bricks().filter(|(_, material)| wanted(*material)).map(|(cell, _)| cell).collect()
    }

    /// Gives it another name, and answers whether anything of `name` can be
    /// shown. If nothing can, it keeps the one it has.
    pub(super) fn rename(&mut self, name: &str) -> bool {
        let shown = safe_name(name, NAME_LETTERS);
        let can = shown.is_some();
        if let Some(shown) = shown {
            self.name = shown;
        }
        can
    }

    pub(super) fn set_place(&mut self, place: Place) {
        self.place = place;
    }

    pub(super) fn set(&mut self, cell: Cell, brick: Option<Material>) {
        if cell.is_in_wall() {
            self.bricks[cell.index()] = brick;
        }
    }

    /// The wall as a file, which [`read`] reads as the same wall.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text =
            format!("{FIRST_LINE}\nname: {}\nplace: {}\n\n", self.name, self.place.word());
        let across = usize::from(COLUMNS);
        let rows =
            self.bricks.iter().rposition(Option::is_some).map_or(0, |last| last / across + 1);
        for row in self.bricks.chunks(across).take(rows) {
            text.extend(row.iter().map(|brick| brick.map_or('.', Material::letter)));
            text.push('\n');
        }
        text
    }
}

impl From<Wall> for String {
    fn from(wall: Wall) -> String {
        wall.text()
    }
}

impl TryFrom<String> for Wall {
    type Error = WallError;

    fn try_from(text: String) -> Result<Wall, WallError> {
        read(text.as_bytes())
    }
}

/// Why a file is no wall, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallError {
    /// The line, from 1.
    pub line: usize,
    /// What is wrong there.
    pub what: Wrong,
}

/// What can be wrong with a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// The file is larger than [`MOST_BYTES`]; the line is where it passes
    /// them.
    TooLarge,
    /// The line isn't text in UTF-8.
    NotText,
    /// The first line isn't `rubble 1`, so the file is something else.
    NotAWall,
    /// The first line names a version that this game doesn't know.
    Version,
    /// The second line isn't `name: ` and a name that can be shown.
    Name,
    /// The third line isn't `place: ` and one of the four places.
    Place,
    /// The fourth line isn't empty.
    NotEmpty,
    /// The row has another number of letters than [`COLUMNS`].
    RowLength {
        /// How many it has.
        letters: usize,
    },
    /// No brick has this letter.
    Letter {
        /// Where in the row, from 1.
        column: usize,
    },
    /// The wall has more than [`ROWS`] rows; the line is the first too many.
    TooManyRows {
        /// How many it has.
        rows: usize,
    },
}

impl fmt::Display for WallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: ", self.line)?;
        match self.what {
            Wrong::TooLarge => write!(f, "a wall's file has at most {MOST_BYTES} bytes"),
            Wrong::NotText => write!(f, "this is not text in UTF-8"),
            Wrong::NotAWall => write!(f, "a wall's file begins with `{FIRST_LINE}`"),
            Wrong::Version => write!(f, "this version of a wall's file isn't known"),
            Wrong::Name => write!(f, "the second line is `name: ` and the wall's name"),
            Wrong::Place => {
                write!(f, "the third line is `place: ` and Quarry, Old Town, Glassworks or Summit")
            }
            Wrong::NotEmpty => write!(f, "the fourth line is empty"),
            Wrong::RowLength { letters } => {
                write!(f, "a row has {COLUMNS} letters, and this one {letters}")
            }
            Wrong::Letter { column } => {
                write!(
                    f,
                    "no brick has the letter in column {column}; there are c, s, t, m, g, i and . for none"
                )
            }
            Wrong::TooManyRows { rows } => {
                write!(f, "a wall has at most {ROWS} rows, and this one {rows}")
            }
        }
    }
}

impl std::error::Error for WallError {}

/// Reads a wall's file, which may come from anywhere: its size is looked at
/// first, then line after line, and nothing is kept but the wall.
///
/// ```text
/// rubble 1
/// name: First Arch
/// place: Quarry
///
/// ....cccccccc....
/// ....cs....sc....
/// ....ii....ii....
/// ```
///
/// The first line has the version. The place is Quarry, Old Town, Glassworks
/// or Summit. After an empty line follow up to [`ROWS`] rows of [`COLUMNS`]
/// letters, from the top of the field down: `.` for no brick, and the
/// materials' letters ([`Material::letter`]). A line may end as Windows ends
/// lines. Nothing else may stand in a file, so that a later version can add
/// to it.
///
/// Whoever reads from a disk needs no more of a file than one byte over
/// [`MOST_BYTES`] to get the right answer.
///
/// # Errors
///
/// The first thing that is wrong, with its line.
pub fn read(file: &[u8]) -> Result<Wall, WallError> {
    let error = |line, what| WallError { line, what };
    let line_at = |byte: usize| file[..byte].iter().filter(|&&b| b == b'\n').count() + 1;
    if file.len() > MOST_BYTES {
        return Err(error(line_at(MOST_BYTES), Wrong::TooLarge));
    }
    let text = std::str::from_utf8(file)
        .map_err(|wrong| error(line_at(wrong.valid_up_to()), Wrong::NotText))?;
    let mut lines = text.lines();
    match lines.next() {
        Some(FIRST_LINE) => {}
        Some(line) if line.starts_with("rubble ") => return Err(error(1, Wrong::Version)),
        _ => return Err(error(1, Wrong::NotAWall)),
    }
    let name = lines.next().and_then(|line| line.strip_prefix("name: "));
    let name = name.and_then(|name| safe_name(name, NAME_LETTERS));
    let name = name.ok_or(error(2, Wrong::Name))?;
    let place = lines.next().and_then(|line| {
        let word = line.strip_prefix("place: ")?;
        Place::ALL.into_iter().find(|place| place.word() == word)
    });
    let place = place.ok_or(error(3, Wrong::Place))?;
    if lines.next().is_some_and(|line| !line.is_empty()) {
        return Err(error(4, Wrong::NotEmpty));
    }
    let mut bricks = [None; CELLS];
    for (row, places) in bricks.chunks_mut(usize::from(COLUMNS)).enumerate() {
        let Some(letters) = lines.next() else { break };
        let line = FIRST_ROW + row;
        let count = letters.chars().count();
        if count != places.len() {
            return Err(error(line, Wrong::RowLength { letters: count }));
        }
        for (column, (place, letter)) in places.iter_mut().zip(letters.chars()).enumerate() {
            *place = match letter {
                '.' => None,
                _ => Some(
                    Material::of_letter(letter)
                        .ok_or(error(line, Wrong::Letter { column: column + 1 }))?,
                ),
            };
        }
    }
    let rows = usize::from(ROWS);
    match lines.count() {
        0 => Ok(Wall { name, place, bricks }),
        more => Err(error(FIRST_ROW + rows, Wrong::TooManyRows { rows: rows + more })),
    }
}
