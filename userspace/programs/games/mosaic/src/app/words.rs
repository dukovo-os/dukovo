// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the pages share: what a board is called, days and times.

use dukui::Choices;
use dukui::format::DurationStyle;
use dukui::prelude::*;

use crate::preferences::BoardSize;
use crate::rules::seen::Seen;
use crate::rules::{Kind, Size};

/// The sizes and kinds that have a best list, as they are listed.
pub(crate) const LISTS: [(BoardSize, Kind); 6] = [
    (BoardSize::Small, Kind::NoGuess),
    (BoardSize::Small, Kind::Any),
    (BoardSize::Medium, Kind::NoGuess),
    (BoardSize::Medium, Kind::Any),
    (BoardSize::Large, Kind::NoGuess),
    (BoardSize::Large, Kind::Any),
];

/// A text as a client and the clipboard get it.
pub(crate) fn said(text: &Text) -> String {
    format::in_words(text)
}

/// "Large · Never a guess".
pub(crate) fn size_and_kind(size: BoardSize, kind: Kind) -> Text {
    t!("size-and-kind", size = size.label(), kind = kind.label())
}

/// What the strip and the lists call the board `seen`: its size and kind, or
/// that it is a day's.
pub(crate) fn board(seen: &Seen) -> Text {
    if let Some(day) = seen.day {
        return if day == system::today() {
            t!("today")
        } else {
            t!("board-of", day = format::long_month_day(day))
        };
    }
    match seen.size {
        Size::Small => size_and_kind(BoardSize::Small, seen.kind),
        Size::Medium => size_and_kind(BoardSize::Medium, seen.kind),
        Size::Large => size_and_kind(BoardSize::Large, seen.kind),
        Size::Custom { columns, rows, .. } => {
            t!("own-size-and-kind", columns = columns, rows = rows, kind = seen.kind.label())
        }
    }
}

/// A day by its name: "Friday, December 25", with the year only where it is
/// another.
pub(crate) fn day(day: Date) -> Text {
    if day.year() == system::today().year() {
        format::full_month_day(day)
    } else {
        format::date(day, DateStyle::Full)
    }
}

/// The time of a board, as a clock counts it: "2:41".
pub(crate) fn time(milliseconds: u64) -> Text {
    format::duration(Duration::from_millis(milliseconds), DurationStyle::Clock)
}

/// The time all games took together: "3:12 h", or "12 min".
pub(crate) fn long_time(milliseconds: u64) -> Text {
    let minutes = milliseconds / 60_000;
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let shown = if hours == 0 { minutes.to_string() } else { format!("{minutes:02}") };
    t!("long-time", hours = hours, minutes = Text::data(&shown))
}
