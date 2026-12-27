// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the pages share: what a game is called, what a place and a
//! brick are about, and what is wrong with a wall.

use dukui::Choices;
use dukui::prelude::*;

use crate::levels;
use crate::rules::seen::Seen;
use crate::rules::{Choice, Status};
use crate::say;
use crate::walls::{COLUMNS, Cell, Fault, FaultKind, MOST_BYTES, Material, Place, ROWS};
use crate::walls::{WallError, Wrong};

/// The lines of a wall's file before its first row.
const LINES_BEFORE: usize = 4;
/// The bricks that a sentence names, before it only says how many more.
const NAMED: usize = 3;

/// A text as a client and the clipboard get it.
pub(crate) fn said(text: &Text) -> String {
    format::in_words(text)
}

/// The name of the level of `number`.
pub(crate) fn level_name(number: u8) -> Text {
    // The levels' own test reads each of them.
    levels::level(number).map_or(t!("none"), |wall| Text::data(wall.name()))
}

/// What a game is called: "The journey · Normal".
pub(crate) fn choice(choice: &Choice) -> Text {
    let speed = choice.speed().label();
    match choice {
        Choice::Journey { .. } => t!("choice-journey", speed = speed),
        Choice::Level { number, .. } => t!("choice-level", level = *number, speed = speed),
        Choice::Wall { wall, .. } => {
            t!("choice-wall", name = Text::data(wall.name()), speed = speed)
        }
    }
}

/// What the strip calls the wall that is played: "Level 8 · Keystone".
pub(crate) fn title(seen: &Seen) -> Text {
    let name = Text::data(&seen.name);
    let title = match seen.level {
        Some(level) => t!("level-named", level = level, name = name),
        None => name,
    };
    if seen.helped { t!("with-help", game = title) } else { title }
}

/// What the reader says the field is: the wall and how it stands.
pub(crate) fn field(seen: &Seen) -> Text {
    let left = match seen.status {
        Status::Waiting | Status::Playing => t!("say-left", left = seen.left),
        Status::Cleared => t!("say-cleared"),
        Status::Over(ending) => say::end(ending),
    };
    t!("field", wall = title(seen), left = left)
}

/// The idea of a place.
pub(crate) fn place_about(place: Place) -> Text {
    match place {
        Place::Quarry => t!("quarry-about"),
        Place::OldTown => t!("old-town-about"),
        Place::Glassworks => t!("glassworks-about"),
        Place::Summit => t!("summit-about"),
    }
}

/// How a ball breaks a brick of `material`.
pub(crate) fn material_about(material: Material) -> Text {
    match material {
        Material::Clay => t!("clay-about"),
        Material::Sandstone => t!("sandstone-about"),
        Material::Stone => t!("stone-about"),
        Material::MossyStone => t!("mossy-stone-about"),
        Material::Glass => t!("glass-about"),
        Material::Iron => t!("iron-about"),
    }
}

/// What the reader calls the place of a brick in a wall: "Clay, column 4".
pub(crate) fn cell(cell: Cell, brick: Option<Material>) -> Text {
    let brick = brick.map_or_else(|| t!("no-brick"), |brick| brick.label());
    t!("cell", brick = brick, column = cell.column + 1)
}

/// Where the first of `bricks` are, each as `one` names it, and how many
/// more there are.
fn where_are(bricks: &[Cell], one: impl Fn(&Cell) -> Text) -> Text {
    let named: Vec<String> = bricks.iter().take(NAMED).map(|cell| said(&one(cell))).collect();
    let more = bricks.len().saturating_sub(NAMED);
    t!("places-named", places = format::list(named), more = more)
}

/// What is wrong with a wall, in one line.
pub(crate) fn fault(fault: &Fault) -> Text {
    let count = fault.bricks.len();
    match fault.kind {
        FaultKind::Loose => t!("fault-loose", bricks = count),
        FaultKind::OutOfReach => t!("fault-out-of-reach", bricks = count),
        FaultKind::NothingToBreak => t!("fault-nothing-to-break"),
    }
}

/// What comes of a fault.
pub(crate) fn fault_about(kind: FaultKind) -> Text {
    match kind {
        FaultKind::Loose => t!("fault-loose-about"),
        FaultKind::OutOfReach => t!("fault-out-of-reach-about"),
        FaultKind::NothingToBreak => t!("fault-nothing-to-break-about"),
    }
}

/// Where the bricks of a fault are in the wall, for the reader.
pub(crate) fn fault_places(fault: &Fault) -> Text {
    let one = |cell: &Cell| t!("row-and-column", row = cell.row + 1, column = cell.column + 1);
    where_are(&fault.bricks, one)
}

/// The same line with where the bricks are in the wall's file.
pub(crate) fn fault_by_line(fault: &Fault) -> Text {
    if fault.bricks.is_empty() {
        return self::fault(fault);
    }
    let line = |cell: &Cell| usize::from(cell.row) + LINES_BEFORE + 1;
    let one = |cell: &Cell| t!("line-and-column", line = line(cell), column = cell.column + 1);
    t!("fault-at", fault = self::fault(fault), places = where_are(&fault.bricks, one))
}

/// Why a wall's file doesn't read, for a client that wrote its text: with
/// the line.
pub(crate) fn wrong(why: WallError) -> Text {
    t!("wrong-in-line", line = why.line, why = wrong_about(why.what))
}

/// What is wrong in that line.
pub(crate) fn wrong_about(what: Wrong) -> Text {
    match what {
        Wrong::TooLarge => t!("wrong-too-large", most = MOST_BYTES / 1024),
        Wrong::NotText => t!("wrong-not-text"),
        Wrong::NotAWall => t!("wrong-not-a-wall"),
        Wrong::Version => t!("wrong-version"),
        Wrong::Name => t!("wrong-name"),
        Wrong::Place => t!("wrong-place"),
        Wrong::NotEmpty => t!("wrong-not-empty"),
        Wrong::RowLength { letters } => {
            t!("wrong-row-length", letters = letters, wanted = COLUMNS)
        }
        Wrong::Letter { column } => t!("wrong-letter", column = column),
        Wrong::TooManyRows { rows } => t!("wrong-too-many-rows", rows = rows, most = ROWS),
    }
}

/// The time all games took together: "3:12 h", or "12 min".
pub(crate) fn long_time(milliseconds: u64) -> Text {
    let minutes = milliseconds / 60_000;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let shown = if hours == 0 { minutes.to_string() } else { format!("{minutes:02}") };
    t!("long-time", hours = hours, minutes = Text::data(&shown))
}

/// The time a game took: "8 min 12 s".
pub(crate) fn time(milliseconds: u64) -> Text {
    let seconds = milliseconds / 1000;
    t!("time-taken", minutes = seconds / 60, seconds = seconds % 60)
}
