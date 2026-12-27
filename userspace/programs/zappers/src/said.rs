// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the screen reader hears (the design's Accessibility
//! section), and the numbers the window writes.
//!
//! The menu's rows are said as a group of radio buttons with their
//! position, "Speed, Relaxed, 1 of 3". While playing, the reader hears
//! each stage's start and name, a boss's name and each part it loses, a
//! pause, a life lost and the lives left, a capsule caught, a stage
//! cleared, the final score and a new best, and is not told of every
//! drone, which would talk over the game.

use crate::game::Speed;
use crate::records::Effects;
use crate::world::Power;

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

/// How a stage is named in the status strip and the cards: "Stage 12,
/// Chevron".
pub fn stage_name(number: u32, name: &str) -> String {
    format!("Stage {number}, {name}")
}

/// What is said when a stage starts. A boss stage says so, and names the
/// boss.
pub fn stage_start(number: u32, name: &str, boss: bool) -> String {
    if boss { format!("Stage {number}, boss, {name}") } else { stage_name(number, name) }
}

/// What is said when a boss loses a part, and `left` parts are still in
/// the fight.
pub fn part_lost(part: &str, left: usize) -> String {
    match left {
        0 => format!("{part} lost, no parts left"),
        1 => format!("{part} lost, 1 part left"),
        _ => format!("{part} lost, {left} parts left"),
    }
}

/// What is said when the boss is beaten, for `points` points.
pub fn boss_beaten(name: &str, points: u32) -> String {
    format!("{name} beaten, {} points", grouped(points))
}

/// What is said when a life is lost and `lives` are left, which may be 0.
pub fn life_lost(lives: u32) -> String {
    match lives {
        0 => "Life lost, no lives left".to_owned(),
        1 => "Life lost, 1 life left".to_owned(),
        _ => format!("Life lost, {lives} lives left"),
    }
}

/// What a capsule is called when it is caught.
pub fn capsule(power: Power) -> &'static str {
    power.name()
}

/// What is said when a score brings a life.
pub fn extra_life() -> &'static str {
    "Extra life"
}

/// What is said when the game pauses, by a key or by itself.
pub fn paused() -> &'static str {
    "Paused"
}

/// What is said when a stage is cleared with `bonus` points.
pub fn cleared(number: u32, bonus: u32) -> String {
    format!("Stage {number} cleared, {} points", grouped(bonus))
}

/// What is said when the game ends with `score`, and a new best if it is
/// one.
pub fn game_over(score: u32, new_best: bool) -> String {
    let said = format!("Game over, score {}", grouped(score));
    if new_best { format!("{said}, new best score") } else { said }
}

/// What the Start at choice for `stage` is called.
pub fn stage_label(stage: u32) -> String {
    format!("Stage {stage}")
}

/// What is said for the Start at row: "Start at, Stage 6, 2 of 4", where 4
/// is how many stages can be chosen.
pub fn start_row(place: usize, stage: u32, offered: usize) -> String {
    format!("Start at, {}, {place} of {offered}", stage_label(stage))
}

/// What is said for the Speed row: "Speed, Relaxed, 1 of 3".
pub fn speed_row(speed: Speed) -> String {
    let place = Speed::ALL.iter().position(|&one| one == speed).map_or(1, |index| index + 1);
    format!("Speed, {}, {place} of {}", speed.name(), Speed::ALL.len())
}

/// What is said for the Effects row: "Effects, Full, 1 of 2".
pub fn effects_row(effects: Effects) -> String {
    let place = Effects::ALL.iter().position(|&one| one == effects).map_or(1, |index| index + 1);
    format!("Effects, {}, {place} of {}", effects.name(), Effects::ALL.len())
}

/// The status line under the menu's rows.
pub fn best_line(speed: Speed, score: u32, stage: u32) -> String {
    format!("Best at {} {}, furthest stage {stage}", speed.name(), grouped(score))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_grouped_in_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(48_210), "48,210");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn the_menu_rows_say_their_name_their_choice_and_their_place() {
        assert_eq!(speed_row(Speed::Relaxed), "Speed, Relaxed, 1 of 3");
        assert_eq!(speed_row(Speed::Normal), "Speed, Normal, 2 of 3");
        assert_eq!(speed_row(Speed::Fast), "Speed, Fast, 3 of 3");
        assert_eq!(effects_row(Effects::Full), "Effects, Full, 1 of 2");
        assert_eq!(effects_row(Effects::Calm), "Effects, Calm, 2 of 2");
        assert_eq!(start_row(2, 6, 4), "Start at, Stage 6, 2 of 4");
    }

    #[test]
    fn the_best_score_is_a_status_line() {
        assert_eq!(
            best_line(Speed::Normal, 48_210, 17),
            "Best at Normal 48,210, furthest stage 17"
        );
    }

    #[test]
    fn a_stage_starts_with_its_number_and_name_and_a_boss_says_so() {
        assert_eq!(stage_start(12, "Chevron", false), "Stage 12, Chevron");
        assert_eq!(stage_start(5, "The Lantern", true), "Stage 5, boss, The Lantern");
    }

    #[test]
    fn a_boss_says_each_part_it_loses_and_when_it_is_beaten() {
        assert_eq!(part_lost("Left pod", 2), "Left pod lost, 2 parts left");
        assert_eq!(part_lost("Right pod", 1), "Right pod lost, 1 part left");
        assert_eq!(part_lost("Lamp", 0), "Lamp lost, no parts left");
        assert_eq!(boss_beaten("The Lantern", 3_000), "The Lantern beaten, 3,000 points");
    }

    #[test]
    fn a_lost_life_says_how_many_are_left() {
        assert_eq!(life_lost(2), "Life lost, 2 lives left");
        assert_eq!(life_lost(1), "Life lost, 1 life left");
        assert_eq!(life_lost(0), "Life lost, no lives left");
    }

    #[test]
    fn a_capsule_is_named_when_caught() {
        assert_eq!(capsule(Power::Twin), "Twin shot");
        let names: std::collections::HashSet<_> =
            Power::WEIGHTS.iter().map(|&(power, _)| capsule(power)).collect();
        assert_eq!(names.len(), 5);
    }

    #[test]
    fn the_end_of_a_stage_and_of_a_game_are_told() {
        assert_eq!(cleared(3, 1_300), "Stage 3 cleared, 1,300 points");
        assert_eq!(game_over(4_260, false), "Game over, score 4,260");
        assert_eq!(game_over(4_260, true), "Game over, score 4,260, new best score");
        assert_eq!(paused(), "Paused");
        assert_eq!(extra_life(), "Extra life");
    }
}
