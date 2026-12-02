// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the screen reader hears (the design's Accessibility
//! section).
//!
//! The tile under the cursor is read as the cursor moves, the menu's rows
//! as a group of radio buttons with their position ("Size, Medium, 2 of
//! 4"), and the reader hears how many tiles an uncover opened, the mines
//! left after a flag, a pause, a loss and a win with the time. What a
//! tile is read as comes from [`Shown`], which never shows a mine under a
//! hidden tile, so the reader cannot be told what the screen does not
//! show.

use crate::board::{Kind, Shown, Tile};
use crate::records::SizeChoice;

/// A time in tenths of a second as the cards show it: 1:42.3.
#[must_use]
pub fn clock(tenths: u32) -> String {
    let seconds = tenths / 10;
    format!("{}:{:02}.{}", seconds / 60, seconds % 60, tenths % 10)
}

/// A time as the strip shows it, to the second: 1:07.
#[must_use]
pub fn strip_clock(tenths: u32) -> String {
    let seconds = tenths / 10;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The kind of board as it is named: Classic or No-guess.
#[must_use]
pub const fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Classic => "Classic",
        Kind::NoGuess => "No-guess",
    }
}

/// What the tile at `at` is read as when the cursor reaches it: "Row 4,
/// column 7, 2", "Row 4, column 7, hidden".
#[must_use]
pub fn tile(at: Tile, shown: Shown) -> String {
    let what = match shown {
        Shown::Hidden => "hidden".to_owned(),
        Shown::Flag => "flagged".to_owned(),
        Shown::Number(0) => "empty".to_owned(),
        Shown::Number(number) => number.to_string(),
        Shown::Mine => "mine".to_owned(),
        Shown::Hit => "mine hit".to_owned(),
        Shown::WrongFlag => "flagged, no mine".to_owned(),
    };
    format!("Row {}, column {}, {what}", at.y + 1, at.x + 1)
}

/// What is said after an uncover that opened `count` tiles.
#[must_use]
pub fn opened(count: usize) -> String {
    format!("{count} {} opened", if count == 1 { "tile" } else { "tiles" })
}

/// What is said of the mines left, which is below zero when there are
/// more flags than mines.
#[must_use]
pub fn mines_left(left: isize) -> String {
    match left {
        1 => "1 mine left".to_owned(),
        0.. => format!("{left} mines left"),
        -1 => "1 flag too many".to_owned(),
        _ => format!("{} flags too many", left.unsigned_abs()),
    }
}

/// What is said when the game is paused.
#[must_use]
pub fn paused() -> &'static str {
    "Paused, the board is covered"
}

/// What is said when a mine is uncovered, `tenths` into the game.
#[must_use]
pub fn lost(tenths: u32) -> String {
    format!("Mine hit at {}", strip_clock(tenths))
}

/// What is said when the board is cleared in `tenths`.
#[must_use]
pub fn won(tenths: u32, new_best: bool) -> String {
    let best = if new_best { ". New best" } else { "" };
    format!("Cleared in {}{best}", clock(tenths))
}

/// How a board is named in the strip and on the cards: "Medium,
/// No-guess".
#[must_use]
pub fn board_name(size: &str, kind: Kind) -> String {
    format!("{size}, {}", kind_name(kind))
}

/// A row of choices as the reader says it: "Size, Medium, 2 of 4".
#[must_use]
pub fn row(label: &str, chosen: &str, place: usize, of: usize) -> String {
    format!("{label}, {chosen}, {place} of {of}")
}

/// The Size row with `choice` chosen.
#[must_use]
pub fn size_row(choice: SizeChoice) -> String {
    let place = SizeChoice::ALL.iter().position(|&other| other == choice).unwrap_or(0);
    row("Size", choice.name(), place + 1, SizeChoice::ALL.len())
}

/// The Boards row with `kind` chosen.
#[must_use]
pub fn boards_row(kind: Kind) -> String {
    row("Boards", kind_name(kind), usize::from(kind == Kind::NoGuess) + 1, 2)
}

/// The Effects row, Calm or Full.
#[must_use]
pub fn effects_row(calm: bool) -> String {
    row("Effects", if calm { "Calm" } else { "Full" }, usize::from(calm) + 1, 2)
}

/// A Custom number as the reader says it: "Wide, 16".
#[must_use]
pub fn number_row(label: &str, value: usize) -> String {
    format!("{label}, {value}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_as_minutes_seconds_and_tenths() {
        assert_eq!(clock(0), "0:00.0");
        assert_eq!(clock(1023), "1:42.3");
        assert_eq!(clock(36_000), "60:00.0");
        assert_eq!(strip_clock(67), "0:06");
        assert_eq!(strip_clock(1023), "1:42");
    }

    #[test]
    fn a_tile_is_read_by_its_row_and_column_counted_from_one() {
        let at = Tile { x: 6, y: 3 };
        assert_eq!(tile(at, Shown::Number(2)), "Row 4, column 7, 2");
        assert_eq!(tile(at, Shown::Hidden), "Row 4, column 7, hidden");
        assert_eq!(tile(at, Shown::Flag), "Row 4, column 7, flagged");
        assert_eq!(tile(at, Shown::Number(0)), "Row 4, column 7, empty");
    }

    #[test]
    fn what_a_hidden_tile_holds_is_never_said() {
        // The reader is given what the tile shows, and a hidden tile shows
        // the same whether or not it holds a mine.
        let words = tile(Tile { x: 0, y: 0 }, Shown::Hidden);
        assert!(!words.contains("mine"));
    }

    #[test]
    fn counts_are_said_in_the_singular_where_they_are_one() {
        assert_eq!(opened(1), "1 tile opened");
        assert_eq!(opened(12), "12 tiles opened");
        assert_eq!(mines_left(1), "1 mine left");
        assert_eq!(mines_left(0), "0 mines left");
        assert_eq!(mines_left(31), "31 mines left");
        assert_eq!(mines_left(-1), "1 flag too many");
        assert_eq!(mines_left(-3), "3 flags too many");
    }

    #[test]
    fn the_ending_is_said_with_the_time() {
        assert_eq!(lost(1230), "Mine hit at 2:03");
        assert_eq!(won(486, false), "Cleared in 0:48.6");
        assert_eq!(won(486, true), "Cleared in 0:48.6. New best");
    }

    #[test]
    fn the_menu_rows_say_their_choice_and_place() {
        assert_eq!(size_row(SizeChoice::Medium), "Size, Medium, 2 of 4");
        assert_eq!(size_row(SizeChoice::Custom), "Size, Custom, 4 of 4");
        assert_eq!(boards_row(Kind::NoGuess), "Boards, No-guess, 2 of 2");
        assert_eq!(boards_row(Kind::Classic), "Boards, Classic, 1 of 2");
        assert_eq!(effects_row(false), "Effects, Full, 1 of 2");
        assert_eq!(effects_row(true), "Effects, Calm, 2 of 2");
        assert_eq!(number_row("Wide", 16), "Wide, 16");
        assert_eq!(board_name("Medium", Kind::NoGuess), "Medium, No-guess");
    }
}
