// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the pages share: what a game is called and how it stands.

use dukui::Choices;
use dukui::prelude::*;

use crate::kept::Results;
use crate::mazes::{self, Garden};
use crate::preferences::{Preferences, Steer};
use crate::rules::Choice;
use crate::rules::seen::Seen;

/// A text as a client and the clipboard get it.
pub(crate) fn said(text: &Text) -> String {
    format::in_words(text)
}

/// What the strip and the lists call a game: "Classic · Normal · Walls".
pub(crate) fn choice(choice: Choice) -> Text {
    match choice {
        Choice::Classic { edges, speed, .. } => {
            t!("choice-classic", speed = speed.label(), edges = edges.label())
        }
        Choice::Maze { speed, .. } => t!("choice-mazes", speed = speed.label()),
        Choice::Today { .. } => t!("choice-today"),
        Choice::Two => t!("choice-two"),
    }
}

/// The same with the garden's size, for a list of all of them.
pub(crate) fn whole_choice(choice: Choice) -> Text {
    match choice {
        Choice::Classic { size, edges, speed } => t!(
            "choice-classic-size",
            speed = speed.label(),
            edges = edges.label(),
            size = size.label()
        ),
        _ => self::choice(choice),
    }
}

/// The name of the maze of `number`.
pub(crate) fn maze_name(number: u8) -> Text {
    // The mazes' own test reads each of them.
    mazes::maze(number)
        .map_or_else(|_| t!("maze-number", number = number), |maze| Text::data(&maze.name))
}

/// The garden the maze of `number` is in.
pub(crate) fn garden_of(number: u8) -> Garden {
    match number {
        0..=5 => Garden::Hedges,
        6..=10 => Garden::Water,
        11..=15 => Garden::Locks,
        _ => Garden::Night,
    }
}

/// The number of a garden's first maze.
pub(crate) fn first_of(garden: Garden) -> u8 {
    match garden {
        Garden::Hedges => 1,
        Garden::Water => 6,
        Garden::Locks => 11,
        Garden::Night => 16,
    }
}

/// What a garden of mazes has that the others have not.
pub(crate) fn garden_about(garden: Garden) -> Text {
    match garden {
        Garden::Hedges => t!("hedges-about"),
        Garden::Water => t!("water-about"),
        Garden::Locks => t!("locks-about"),
        Garden::Night => t!("night-about"),
    }
}

/// How the maze of `number` stands: cleared, reached or neither.
pub(crate) fn maze_state(number: u8, results: &Results) -> Text {
    match results.cleared.iter().find(|cleared| cleared.0 == number) {
        Some((_, false)) => t!("maze-is-cleared"),
        Some((_, true)) => t!("maze-is-cleared-helped"),
        None if number <= results.reached => t!("maze-is-reached"),
        None => t!("maze-not-reached"),
    }
}

/// What a garden that waits says: how the snakes of `choice` start, or go on
/// once they `moved`.
pub(crate) fn to_start(choice: Choice, moved: bool) -> Text {
    match (choice, moved) {
        (Choice::Two, false) => t!("to-start-two"),
        (Choice::Two, true) => t!("to-go-on-two"),
        (_, false) => t!("to-start"),
        (_, true) => t!("to-go-on"),
    }
}

/// What a paused game says of its keys.
pub(crate) fn to_go_on(choice: Choice, preferences: &Preferences) -> Text {
    let key = |second: usize, way| {
        let key = preferences.keys.places(way)[second];
        said(&key.map_or_else(|| t!("none"), KeyCode::label))
    };
    if choice != Choice::Two {
        return t!("paused-about");
    }
    let keys = |second| Steer::ALL.map(|way| key(second, way));
    t!("paused-two", leaf = format::list(keys(1)), river = format::list(keys(0)))
}

/// What the reader says the garden is: the game and how it stands.
pub(crate) fn garden(seen: &Seen, choice: Choice) -> Text {
    let game = self::choice(choice);
    match choice {
        Choice::Two => t!("garden-two", game = game),
        _ => {
            let length = seen.snakes.first().map_or(0, |snake| snake.parts.len());
            t!("garden-one", game = game, points = seen.score, length = length)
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
