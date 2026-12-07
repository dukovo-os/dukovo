// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the screen reader hears (the design's Accessibility
//! section), and the numbers the window writes.
//!
//! The menu's rows are said as a group of radio buttons with their
//! position, "Speed, Relaxed, 1 of 3". While playing, the reader hears
//! each level's start and name, a pause, a life lost and the lives left,
//! a capsule caught, a level cleared, the final score and a new best, and
//! is not told of every brick, which would talk over the game.

use crate::game::Speed;
use crate::physics::Power;

/// `number` written with a comma between thousands: 12,480.
pub fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let mut written = String::with_capacity(digits.len() + digits.len() / 3);
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            written.push(',');
        }
        written.push(digit);
    }
    written
}

/// How a level is named in the status strip and the cards: "Level 7,
/// Keystone".
pub fn level_name(number: usize, name: &str) -> String {
    format!("Level {number}, {name}")
}

/// What is said when a level starts.
pub fn level_start(number: usize, name: &str) -> String {
    level_name(number, name)
}

/// What is said when a ball is lost and `lives` are left, which may be 0.
pub fn life_lost(lives: u32) -> String {
    match lives {
        0 => "Life lost, no lives left".to_owned(),
        1 => "Life lost, 1 life left".to_owned(),
        _ => format!("Life lost, {lives} lives left"),
    }
}

/// What a capsule is called when it is caught.
pub fn capsule(power: Power) -> &'static str {
    match power {
        Power::Wide => "Wide paddle",
        Power::Easy => "Easy, slower ball",
        Power::Triple => "Triple, three balls",
        Power::Catch => "Catch, the paddle holds the ball",
        Power::Life => "Life, one more life",
    }
}

/// What is said when a score brings a life.
pub fn extra_life() -> &'static str {
    "Extra life"
}

/// What is said when the game pauses, by a key or by itself.
pub fn paused() -> &'static str {
    "Paused"
}

/// What is said when a level is cleared with `bonus` points.
pub fn cleared(number: usize, bonus: u32) -> String {
    format!("Level {number} cleared, {} points", grouped(bonus))
}

/// What is said when the game ends with `score`, and a new best if it is
/// one.
pub fn game_over(score: u32, new_best: bool) -> String {
    let said = format!("Game over, score {}", grouped(score));
    if new_best { format!("{said}, new best score") } else { said }
}

/// What is said for the Start at row: "Start at, Level 7 Keystone, 7 of
/// 12", where 12 is how many levels can be chosen.
pub fn start_row(number: usize, name: &str, reached: usize) -> String {
    format!("Start at, Level {number} {name}, {number} of {reached}")
}

/// What is said for the Speed row: "Speed, Relaxed, 1 of 3".
pub fn speed_row(speed: Speed) -> String {
    let place = Speed::ALL.iter().position(|&one| one == speed).map_or(1, |index| index + 1);
    format!("Speed, {}, {place} of {}", speed.name(), Speed::ALL.len())
}

/// What is said for the Shards row: "Shards, On, 1 of 2".
pub fn shards_row(on: bool) -> String {
    format!("Shards, {}, {} of 2", if on { "On" } else { "Off" }, if on { 1 } else { 2 })
}

/// The status line under the menu's rows.
pub fn best_line(speed: Speed, score: u32, level: u32) -> String {
    format!("Best at {} {}, furthest level {level}", speed.name(), grouped(score))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_grouped_in_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(12_480), "12,480");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn the_menu_rows_say_their_name_their_choice_and_their_place() {
        assert_eq!(speed_row(Speed::Relaxed), "Speed, Relaxed, 1 of 3");
        assert_eq!(speed_row(Speed::Normal), "Speed, Normal, 2 of 3");
        assert_eq!(speed_row(Speed::Fast), "Speed, Fast, 3 of 3");
        assert_eq!(shards_row(true), "Shards, On, 1 of 2");
        assert_eq!(shards_row(false), "Shards, Off, 2 of 2");
        assert_eq!(start_row(7, "Keystone", 12), "Start at, Level 7 Keystone, 7 of 12");
    }

    #[test]
    fn the_best_score_is_a_status_line() {
        assert_eq!(
            best_line(Speed::Normal, 12_480, 12),
            "Best at Normal 12,480, furthest level 12"
        );
    }

    #[test]
    fn a_level_starts_with_its_number_and_name() {
        assert_eq!(level_start(7, "Keystone"), "Level 7, Keystone");
    }

    #[test]
    fn a_lost_life_says_how_many_are_left() {
        assert_eq!(life_lost(2), "Life lost, 2 lives left");
        assert_eq!(life_lost(1), "Life lost, 1 life left");
        assert_eq!(life_lost(0), "Life lost, no lives left");
    }

    #[test]
    fn a_capsule_is_named_when_caught() {
        assert_eq!(capsule(Power::Wide), "Wide paddle");
        let names: std::collections::HashSet<_> =
            Power::ALL.iter().map(|&power| capsule(power)).collect();
        assert_eq!(names.len(), 5);
    }

    #[test]
    fn the_end_of_a_level_and_of_a_game_are_told() {
        assert_eq!(cleared(3, 300), "Level 3 cleared, 300 points");
        assert_eq!(game_over(4_260, false), "Game over, score 4,260");
        assert_eq!(game_over(4_260, true), "Game over, score 4,260, new best score");
    }
}
