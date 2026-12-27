// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the screen reader is told, from the design's accessibility
//! section: the start, each speed step, a cleared level, a crash and its
//! cause, the final score, a new best, and where the food is.
//!
//! The game says only what matters as it happens: it is never told of
//! every move or every food, which would talk over the player. The menu's
//! rows are read as radio groups, such as "Speed, Normal, 2 of 3". When a
//! phrase sounds wrong in the reader, the text is here and nowhere else.

use crate::game::{Crash, Edges, Game};

/// How the game is described when it is ready for the first key: a
/// maze level says its number and name.
#[must_use]
pub fn ready(level: Option<(u8, &str)>) -> String {
    match level {
        Some((number, name)) => {
            format!("Level {number}, {name}. Press an arrow key to start.")
        }
        None => "Press an arrow key to start.".to_owned(),
    }
}

/// The words for a speed step.
#[must_use]
pub fn speed_up(moves_per_second: u32) -> String {
    format!("Faster, {moves_per_second} moves a second.")
}

/// The words for a cleared level and the points it gave.
#[must_use]
pub fn level_cleared(number: u8, bonus: u32) -> String {
    format!("Level {number} cleared. {bonus} bonus points.")
}

/// The cause of a crash as the game over card and the reader say it.
#[must_use]
pub const fn cause(crash: Crash) -> &'static str {
    match crash {
        Crash::Wall => "Hit the wall",
        Crash::Tail => "Hit your tail",
    }
}

/// The words for a crash and its cause, with how many tries a maze run has
/// left if it has any.
#[must_use]
pub fn crashed(crash: Crash, tries_left: Option<u32>) -> String {
    let cause = cause(crash);
    match tries_left {
        None => format!("{cause}."),
        Some(1) => format!("{cause}. 1 try left."),
        Some(count) => format!("{cause}. {count} tries left."),
    }
}

/// How a game that ended is told: what ended it, the final score and
/// whether it is a new best.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ending {
    /// The snake crashed and no tries were left.
    Crashed,
    /// The snake covers the whole board.
    BoardFilled,
    /// A maze run cleared its last level.
    RunCleared,
}

/// The words for the end of a game.
#[must_use]
pub fn ended(ending: Ending, score: u32, new_best: bool) -> String {
    let lead = match ending {
        Ending::Crashed => "Game over",
        Ending::BoardFilled => "The board is full, you win",
        Ending::RunCleared => "All 10 levels cleared",
    };
    let best = if new_best { " New best." } else { "" };
    format!("{lead}. Score {score}.{best}")
}

/// The words for a pause.
#[must_use]
pub const fn paused() -> &'static str {
    "Paused."
}

/// Where the food is from the head, and how far the wall is ahead, as L
/// says it: "Food 4 right, 2 up. Wall 6 ahead."
#[must_use]
pub fn food_location(game: &Game) -> String {
    let Some(food) = game.food() else {
        return "No food on the board.".to_owned();
    };
    let board = game.board();
    let head = game.head();
    let across = nearest(food.x - head.x, board.width(), board.edges());
    let down = nearest(food.y - head.y, board.height(), board.edges());
    let mut words = format!("Food {}.", directions(across, down));
    if let Some(distance) = wall_ahead(game) {
        words.push_str(&format!(" Wall {distance} ahead."));
    }
    words
}

/// "4 right, 2 up" for a food that far across and down from the head.
fn directions(across: i32, down: i32) -> String {
    let mut parts = Vec::new();
    if across != 0 {
        parts.push(format!("{} {}", across.abs(), if across > 0 { "right" } else { "left" }));
    }
    if down != 0 {
        parts.push(format!("{} {}", down.abs(), if down > 0 { "down" } else { "up" }));
    }
    parts.join(", ")
}

/// How far a food is along an axis of `size` cells, going the short way
/// round where the edge wraps.
fn nearest(distance: i32, size: i32, edges: Edges) -> i32 {
    if edges == Edges::Wrap && distance.abs() * 2 > size {
        distance - distance.signum() * size
    } else {
        distance
    }
}

/// How many moves ahead the head would crash into a wall or the edge, 1
/// for the next cell; `None` where it can go all the way round.
fn wall_ahead(game: &Game) -> Option<u32> {
    let board = game.board();
    let mut cell = game.head();
    for distance in 1..=board.width().max(board.height()) {
        match board.next(cell, game.heading()) {
            Some(next) if !board.is_wall(next) => cell = next,
            _ => return u32::try_from(distance).ok(),
        }
    }
    None
}

/// How a menu row is read: its name, its value and its place among its
/// choices (counted from 1).
#[must_use]
pub fn menu_row(name: &str, value: &str, position: usize, count: usize) -> String {
    format!("{name}, {value}, {position} of {count}")
}

/// How a menu button is read.
#[must_use]
pub fn menu_button(name: &str) -> String {
    format!("{name}, button")
}

/// How the best score for the menu's choices is read.
#[must_use]
pub fn best(score: u32) -> String {
    format!("Best for these choices, {score}")
}

#[cfg(test)]
mod tests {
    use game_kit::random::Random;

    use super::*;
    use crate::game::{BoardSize, Setup, Speed};

    fn classic(edges: Edges, size: BoardSize) -> Game {
        Game::new(Setup::classic(Speed::Normal, edges, size), &mut Random::seeded(1))
    }

    #[test]
    fn the_start_is_told_with_the_level_of_a_maze() {
        assert_eq!(ready(None), "Press an arrow key to start.");
        assert_eq!(
            ready(Some((7, "Crossroads"))),
            "Level 7, Crossroads. Press an arrow key to start."
        );
    }

    #[test]
    fn a_speed_step_says_the_new_speed() {
        assert_eq!(speed_up(10), "Faster, 10 moves a second.");
    }

    #[test]
    fn a_cleared_level_says_its_bonus() {
        assert_eq!(level_cleared(3, 150), "Level 3 cleared. 150 bonus points.");
    }

    #[test]
    fn a_crash_says_its_cause_and_the_tries_left() {
        assert_eq!(crashed(Crash::Wall, None), "Hit the wall.");
        assert_eq!(crashed(Crash::Tail, None), "Hit your tail.");
        assert_eq!(crashed(Crash::Wall, Some(2)), "Hit the wall. 2 tries left.");
        assert_eq!(crashed(Crash::Tail, Some(1)), "Hit your tail. 1 try left.");
    }

    #[test]
    fn the_end_of_a_game_says_the_score_and_a_new_best() {
        assert_eq!(ended(Ending::Crashed, 470, true), "Game over. Score 470. New best.");
        assert_eq!(ended(Ending::Crashed, 80, false), "Game over. Score 80.");
        assert_eq!(
            ended(Ending::BoardFilled, 1110, false),
            "The board is full, you win. Score 1110."
        );
        assert_eq!(
            ended(Ending::RunCleared, 2400, true),
            "All 10 levels cleared. Score 2400. New best."
        );
    }

    #[test]
    fn the_food_is_placed_by_across_and_down() {
        assert_eq!(directions(4, -2), "4 right, 2 up");
        assert_eq!(directions(-3, 5), "3 left, 5 down");
        assert_eq!(directions(0, -1), "1 up");
        assert_eq!(directions(7, 0), "7 right");
    }

    #[test]
    fn the_wall_ahead_is_counted_in_moves() {
        // The head starts in column 15 of 28, heading right.
        let game = classic(Edges::Walls, BoardSize::Medium);
        assert_eq!(wall_ahead(&game), Some(13));
    }

    #[test]
    fn no_wall_is_ahead_where_the_edge_wraps() {
        assert_eq!(wall_ahead(&classic(Edges::Wrap, BoardSize::Medium)), None);
    }

    #[test]
    fn a_wrapping_board_sends_the_food_the_short_way_round() {
        assert_eq!(nearest(25, 28, Edges::Wrap), -3);
        assert_eq!(nearest(-20, 28, Edges::Wrap), 8);
        assert_eq!(nearest(25, 28, Edges::Walls), 25);
        assert_eq!(nearest(14, 28, Edges::Wrap), 14);
    }

    #[test]
    fn the_food_location_says_where_and_ends_with_the_wall() {
        let game = classic(Edges::Walls, BoardSize::Medium);
        let food = game.food().unwrap();
        let head = game.head();
        let words = food_location(&game);
        assert!(words.starts_with("Food "), "{words}");
        assert!(words.ends_with(" Wall 13 ahead."), "{words}");
        let expected = directions(food.x - head.x, food.y - head.y);
        assert_eq!(words, format!("Food {expected}. Wall 13 ahead."));
    }

    #[test]
    fn menu_rows_are_read_as_groups_of_radio_buttons() {
        assert_eq!(menu_row("Speed", "Normal", 2, 3), "Speed, Normal, 2 of 3");
        assert_eq!(menu_button("Play"), "Play, button");
        assert_eq!(best(320), "Best for these choices, 320");
    }
}
