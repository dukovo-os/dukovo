// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The twenty stages, each a figure of stars, and the reader of their files
//! in `stages/`.
//!
//! A file is lines of words with one space between them. The first three
//! lines and an empty one say what the stage is:
//!
//! | Line | What it says |
//! |---|---|
//! | `name: …` | its name, of at most 24 letters |
//! | `moves: …` | `still`, `sways UNITS`, `dips UNITS`, `flutters PERCENT`, `swings DEGREES X Y` about a place, or `turns X Y` |
//! | `dives: FIRST COUNT` | who dives first (`any`, `lowest`, `nearest`, `sides`, `stars`, `leaders` or `line`), and how many follow one another |
//!
//! Then come its stars, its lines and its waves, each on a line of its own:
//!
//! | Line | What it says |
//! |---|---|
//! | `star A 240 60 Prism` | a star, its place in the field and the drone there; the stars are A, B, C and so on |
//! | `line A B Dart Kite` | a line from one star to another, and the drones at even distances on it |
//! | `wave loop left A A-B B` | drones that come together: by `falls`, `bow`, `loop`, `snake` or `crosses`, from the `left`, the `right` or `both`; a letter is a star's drone and two are those of a line, from the first to the second |
//! | `later …` | such a wave, which comes when few of those before it are left |
//!
//! A boss's stage has `boss: ` and a name in the second line and nothing in
//! the third. Its stars and lines have no drones, and no waves come.
//!
//! A file that is wrong is named with its line and column.

use std::fmt;
use std::sync::LazyLock;

use crate::rules::{Boss, Dives, Entry, First, Kind, Moves, Place, Seat, Side, Wave};

/// How many stages there are.
pub const COUNT: u8 = 20;
/// The most drones a figure has.
pub(crate) const MOST_SEATS: usize = 26;
/// The most lines a file has: 9 stars, 36 lines between them and 26 waves
/// are more than any figure needs.
const MOST_LINES: usize = 80;

const FILES: [&str; COUNT as usize] = [
    include_str!("../stages/01-first-light.txt"),
    include_str!("../stages/02-two-wings.txt"),
    include_str!("../stages/03-the-hook.txt"),
    include_str!("../stages/04-heron.txt"),
    include_str!("../stages/05-the-lantern.txt"),
    include_str!("../stages/06-crosswind.txt"),
    include_str!("../stages/07-long-tail.txt"),
    include_str!("../stages/08-the-gate.txt"),
    include_str!("../stages/09-moth.txt"),
    include_str!("../stages/10-the-loom.txt"),
    include_str!("../stages/11-ladder.txt"),
    include_str!("../stages/12-chevron.txt"),
    include_str!("../stages/13-anchor.txt"),
    include_str!("../stages/14-little-sail.txt"),
    include_str!("../stages/15-the-orrery.txt"),
    include_str!("../stages/16-the-key.txt"),
    include_str!("../stages/17-crown.txt"),
    include_str!("../stages/18-pinwheel.txt"),
    include_str!("../stages/19-umbrella.txt"),
    include_str!("../stages/20-the-zenith.txt"),
];

/// What is wrong with a stage's file, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageError {
    /// The line, from 1.
    pub line: usize,
    /// The column, from 1.
    pub column: usize,
    /// What is wrong there.
    pub what: &'static str,
}

impl fmt::Display for StageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.what)
    }
}

impl std::error::Error for StageError {}

/// A stage read from its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    /// Its name, which is its figure's.
    pub name: String,
    /// The stars of the figure, in the field.
    pub stars: Vec<Place>,
    /// The lines between them, by their numbers from 0.
    pub lines: Vec<(u8, u8)>,
    /// The boss, on whose stage no drones hang in the figure.
    pub boss: Option<Boss>,
    pub(crate) moves: Moves,
    pub(crate) dives: Dives,
    /// The stars' seats first, then those of each line.
    pub(crate) seats: Vec<Seat>,
    pub(crate) waves: Vec<Wave>,
}

/// The stage of `number`, from 1 to [`COUNT`]. Each is read once.
///
/// # Errors
///
/// A number with no stage, or a file that is wrong.
pub fn stage(number: u8) -> Result<&'static Stage, StageError> {
    static STAGES: LazyLock<[Result<Stage, StageError>; COUNT as usize]> =
        LazyLock::new(|| FILES.map(read));
    let stage = usize::from(number).checked_sub(1).and_then(|at| STAGES.get(at));
    let none = StageError { line: 1, column: 1, what: "there is no stage of this number" };
    stage.ok_or(none)?.as_ref().map_err(|&error| error)
}

/// A word of a file and where it stands.
#[derive(Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    line: usize,
    column: usize,
}

impl Word<'_> {
    fn error(self, what: &'static str) -> StageError {
        StageError { line: self.line, column: self.column, what }
    }

    /// The number it is, from `least` to `most`.
    fn number(self, least: i32, most: i32, what: &'static str) -> Result<i32, StageError> {
        let number = self.text.parse().ok().filter(|number| (least..=most).contains(number));
        number.ok_or(self.error(what))
    }
}

/// The words of one line of a file, taken from its front.
struct Words<'a> {
    line: usize,
    /// The column behind the word taken last.
    column: usize,
    words: std::str::Split<'a, char>,
}

impl<'a> Words<'a> {
    fn of(line: usize, column: usize, text: &'a str) -> Words<'a> {
        Words { line, column, words: text.split(' ') }
    }

    /// The next word, if there is one.
    fn take(&mut self) -> Option<Word<'a>> {
        let text = self.words.next()?;
        let word = Word { text, line: self.line, column: self.column };
        self.column += text.chars().count() + 1;
        Some(word)
    }

    /// The next word, which must be there.
    fn next(&mut self, what: &'static str) -> Result<Word<'a>, StageError> {
        let end = StageError { line: self.line, column: self.column, what };
        self.take().filter(|word| !word.text.is_empty()).ok_or(end)
    }

    fn place(&mut self) -> Result<Place, StageError> {
        const WHAT: &str = "a place is two numbers, 20 to 460 across and 30 to 400 down";
        let x = self.next(WHAT)?.number(20, 460, WHAT)?;
        let y = self.next(WHAT)?.number(30, 400, WHAT)?;
        Ok(Place::units(x, y))
    }

    fn end(&mut self) -> Result<(), StageError> {
        self.take().map_or(Ok(()), |word| Err(word.error("nothing follows here")))
    }
}

/// Reads a stage's text.
fn read(text: &str) -> Result<Stage, StageError> {
    let mut lines = text.lines();
    let mut after = |line: usize, starts: &str, what| {
        let rest = lines.next().and_then(|text| text.strip_prefix(starts));
        rest.ok_or(StageError { line, column: 1, what })
    };
    let name = after(1, "name: ", "the first line is `name: ` and the stage's name")?;
    if name.is_empty() || name.chars().count() > 24 {
        return Err(StageError { line: 1, column: 7, what: "a name has 1 to 24 letters" });
    }
    let second = after(2, "", "the second line is `moves: ` or `boss: `")?;
    let third = after(3, "", "the third line is `dives: `, or empty for a boss")?;
    let mut stage = Stage {
        name: name.to_owned(),
        stars: Vec::new(),
        lines: Vec::new(),
        boss: None,
        moves: Moves::Still,
        dives: Dives { first: First::Any, together: 1 },
        seats: Vec::new(),
        waves: Vec::new(),
    };
    if let Some(boss) = second.strip_prefix("boss: ") {
        let word = Word { text: boss, line: 2, column: 7 };
        stage.boss = Some(read_boss(word)?);
        if !third.is_empty() {
            return Err(StageError { line: 3, column: 1, what: "nothing here for a boss" });
        }
    } else {
        let what = "the second line is `moves: ` or `boss: `";
        let rest = second.strip_prefix("moves: ").ok_or(StageError { line: 2, column: 1, what })?;
        stage.moves = read_moves(Words::of(2, 8, rest))?;
        let what = "the third line is `dives: `, or empty for a boss";
        let rest = third.strip_prefix("dives: ").ok_or(StageError { line: 3, column: 1, what })?;
        stage.dives = read_dives(Words::of(3, 8, rest))?;
        let what = "the fourth line is empty";
        if !after(4, "", what)?.is_empty() {
            return Err(StageError { line: 4, column: 1, what });
        }
    }
    let first = if stage.boss.is_some() { 4 } else { 5 };
    let mut end = first;
    for (line, text) in (first..).zip(lines) {
        if line > MOST_LINES {
            return Err(StageError { line, column: 1, what: "a stage has at most 80 lines" });
        }
        read_part(&mut stage, Words::of(line, 1, text))?;
        end = line + 1;
    }
    check(&stage, end)?;
    Ok(stage)
}

fn read_boss(word: Word<'_>) -> Result<Boss, StageError> {
    Ok(match word.text {
        "Lantern" => Boss::Lantern,
        "Loom" => Boss::Loom,
        "Orrery" => Boss::Orrery,
        "Zenith" => Boss::Zenith,
        _ => return Err(word.error("a boss is Lantern, Loom, Orrery or Zenith")),
    })
}

fn read_moves(mut words: Words<'_>) -> Result<Moves, StageError> {
    let how = words.next("how the figure moves")?;
    let mut number = |most, what| words.next(what)?.number(1, most, what);
    let moves = match how.text {
        "still" => Moves::Still,
        "sways" => Moves::Sways(number(60, "1 to 60 units to each side")?),
        "dips" => Moves::Dips(number(60, "1 to 60 units down")?),
        "flutters" => Moves::Flutters(number(60, "1 to 60 percent")?),
        "swings" => {
            let degrees = number(45, "1 to 45 degrees to each side")?;
            Moves::Swings(degrees, words.place()?)
        }
        "turns" => Moves::Turns(words.place()?),
        _ => return Err(how.error("no such way to move")),
    };
    words.end()?;
    Ok(moves)
}

fn read_dives(mut words: Words<'_>) -> Result<Dives, StageError> {
    let who = words.next("who dives first")?;
    let first = match who.text {
        "any" => First::Any,
        "lowest" => First::Lowest,
        "nearest" => First::Nearest,
        "sides" => First::Sides,
        "stars" => First::Stars,
        "leaders" => First::Leaders,
        "line" => First::Line,
        _ => return Err(who.error("no such order to dive in")),
    };
    let what = "1 to 5 drones follow one another";
    let together = words.next(what)?.number(1, 5, what)? as u8;
    words.end()?;
    Ok(Dives { first, together })
}

/// Reads a star, a line or a wave.
fn read_part(stage: &mut Stage, mut words: Words<'_>) -> Result<(), StageError> {
    let what = "a line begins with star, line, wave or later";
    let part = words.next(what)?;
    match part.text {
        "star" if stage.lines.is_empty() && stage.waves.is_empty() => read_star(stage, words),
        "line" if stage.waves.is_empty() => read_line(stage, words),
        "star" | "line" => Err(part.error("the stars come first, then the lines, then the waves")),
        "wave" | "later" if stage.boss.is_none() => {
            read_wave(stage, words, part.text == "later" && !stage.waves.is_empty())
        }
        _ => Err(part.error(what)),
    }
}

fn read_kind(word: Word<'_>) -> Result<Kind, StageError> {
    Ok(match word.text {
        "Dart" => Kind::Dart,
        "Kite" => Kind::Kite,
        "Seed" => Kind::Seed,
        "Prism" => Kind::Prism,
        _ => return Err(word.error("a drone is a Dart, a Kite, a Seed or a Prism")),
    })
}

/// The letter of the star of `number`.
fn letter(number: usize) -> &'static str {
    &"ABCDEFGHI"[number..=number]
}

/// The star that `text` names.
fn star(stage: &Stage, text: &str) -> Option<u8> {
    (0..stage.stars.len()).find(|&number| letter(number) == text).map(|number| number as u8)
}

fn read_star(stage: &mut Stage, mut words: Words<'_>) -> Result<(), StageError> {
    let name = words.next("the star's letter")?;
    let number = stage.stars.len();
    if number == 9 {
        return Err(name.error("a figure has 5 to 9 stars"));
    }
    if name.text != letter(number) {
        return Err(name.error("the stars are A, B, C and so on in this order"));
    }
    let place = words.place()?;
    stage.stars.push(place);
    if stage.boss.is_none() {
        let kind = read_kind(words.next("the star's drone")?)?;
        stage.seats.push(Seat { place, kind, line: None });
    }
    words.end()
}

fn read_line(stage: &mut Stage, mut words: Words<'_>) -> Result<(), StageError> {
    let mut end = || {
        let word = words.next("a line goes from star to star")?;
        star(stage, word.text).ok_or(word.error("no such star"))
    };
    let ends = (end()?, end()?);
    let what = "a line goes once from a star to another";
    let same = |&(a, b): &(u8, u8)| (a, b) == ends || (b, a) == ends;
    if ends.0 == ends.1 || stage.lines.iter().any(same) {
        return Err(StageError { line: words.line, column: 1, what });
    }
    let number = stage.lines.len() as u8;
    stage.lines.push(ends);
    let mut kinds = Vec::new();
    while let Some(word) = words.take() {
        if stage.boss.is_some() || stage.seats.len() + kinds.len() == MOST_SEATS {
            return Err(word.error("a figure has at most 26 drones, and a boss's none"));
        }
        kinds.push(read_kind(word)?);
    }
    let [from, to] = [ends.0, ends.1].map(|star| stage.stars[usize::from(star)]);
    let parts = kinds.len() as u32 + 1;
    let seats = (1..parts).zip(kinds).map(|(at, kind)| Seat {
        place: from + (to - from).part((at << 16) / parts),
        kind,
        line: Some(number),
    });
    stage.seats.extend(seats);
    Ok(())
}

fn read_wave(stage: &mut Stage, mut words: Words<'_>, later: bool) -> Result<(), StageError> {
    let how = words.next("how the wave comes")?;
    let entry = match how.text {
        "falls" => Entry::Falls,
        "bow" => Entry::Bow,
        "loop" => Entry::Loop,
        "snake" => Entry::Snake,
        "crosses" => Entry::Crosses,
        _ => return Err(how.error("a wave falls, or comes by a bow, loop or snake, or crosses")),
    };
    let from = words.next("the side the wave comes from")?;
    let side = match from.text {
        "left" => Side::Left,
        "right" => Side::Right,
        "both" => Side::Both,
        _ => return Err(from.error("a wave comes from the left, the right or both")),
    };
    let mut seats = Vec::new();
    let mut named = Some(words.next("the drones of the wave")?);
    while let Some(word) = named {
        let more = read_seats(stage, word)?;
        let come = |seat: &u8| {
            seats.contains(seat) || stage.waves.iter().any(|wave| wave.seats.contains(seat))
        };
        if more.iter().any(come) {
            return Err(word.error("these drones come already"));
        }
        seats.extend(more);
        named = words.take();
    }
    stage.waves.push(Wave { entry, side, later, seats });
    Ok(())
}

/// The seats that a word of a wave names: `A` the star's, `A-B` those of the
/// line from A to B.
fn read_seats(stage: &Stage, word: Word<'_>) -> Result<Vec<u8>, StageError> {
    let Some((from, to)) = word.text.split_once('-') else {
        return Ok(vec![star(stage, word.text).ok_or(word.error("no such star"))?]);
    };
    let ends = star(stage, from).zip(star(stage, to));
    let (from, to) = ends.ok_or(word.error("no such star"))?;
    let line = |ends| stage.lines.iter().position(|&line| line == ends);
    let (number, backward) = match (line((from, to)), line((to, from))) {
        (Some(number), _) => (number, false),
        (None, Some(number)) => (number, true),
        (None, None) => return Err(word.error("no line between these stars")),
    };
    let on = |seat: &Seat| seat.line.is_some_and(|line| usize::from(line) == number);
    let mut seats: Vec<u8> =
        (0u8..).zip(&stage.seats).filter(|(_, seat)| on(seat)).map(|(at, _)| at).collect();
    if backward {
        seats.reverse();
    }
    Ok(seats)
}

/// What only the whole of a stage can tell. Its file ends before line `end`.
fn check(stage: &Stage, end: usize) -> Result<(), StageError> {
    let error = |what| Err(StageError { line: end, column: 1, what });
    if stage.stars.len() < 5 {
        return error("a figure has 5 to 9 stars");
    }
    let alone = |star: u8| !stage.lines.iter().any(|&(a, b)| a == star || b == star);
    if (0..stage.stars.len() as u8).any(alone) {
        return error("a star has no line");
    }
    let come: usize = stage.waves.iter().map(|wave| wave.seats.len()).sum();
    if come != stage.seats.len() {
        return error("a drone is in no wave");
    }
    Ok(())
}

#[cfg(test)]
mod tests;
