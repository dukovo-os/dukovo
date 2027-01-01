// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Games kept with serde: read back they go on as they would have, and a
//! file that somebody edited is refused or played, and never stops the
//! program.

use dukui::Random;
use serde_json::{Value, json};

use super::games::{Whims, choice};
use super::*;

fn kept(game: &Game) -> Value {
    serde_json::to_value(game).expect("a game can be kept")
}

fn read(value: Value) -> Result<Game, String> {
    serde_json::from_value(value).map_err(|error| error.to_string())
}

/// A game some way into its stage, with shots and dives.
fn under_way(number: u64) -> Game {
    let (choice, help) = choice(number);
    let mut game = Game::new(choice, help, number).expect("a stage");
    let mut whims = Whims::new(number);
    for _ in 0..OPENING + 6 * STEPS + (number as u32 * 97) % 2_000 {
        game.step(whims.next()).for_each(drop);
    }
    game
}

#[test]
fn a_game_kept_and_read_back_at_any_step_goes_on_the_same() {
    for number in 0..40 {
        let (choice, help) = choice(number);
        let mut game = Game::new(choice, help, number).expect("a stage");
        let mut whims = Whims::new(number);
        let mut other = game.clone();
        for step in 0..30 * STEPS {
            // Each game is kept at other steps, on every moment of a second.
            if step % 211 == number as u32 {
                other = read(kept(&other)).expect("a kept game can be read");
                assert_eq!(game, other, "game {number}, step {step}");
            }
            let input = whims.next();
            assert!(game.step(input).eq(other.step(input)), "game {number}, step {step}");
        }
        assert_eq!(game, other);
    }
}

#[test]
fn a_kept_game_that_cannot_be_played_is_refused() {
    let game = under_way(7);
    let good = kept(&game);
    assert!(read(good.clone()).is_ok());
    let edits = [
        ("/stage", json!(0)),
        ("/stage", json!(21)),
        ("/stage", json!(5)),
        ("/round", json!(0)),
        ("/ships", json!(0)),
        ("/ships", json!(6)),
        ("/meter", json!(25)),
        ("/help/speed", json!(20)),
        ("/help/ships", json!(4)),
        ("/helped", json!(1)),
        ("/volleys_hit", json!(4_000_000_000_u32)),
        ("/status", json!("Cleared")),
        ("/status", json!({ "Over": "Lost" })),
        ("/ship/place/y", json!(0)),
        ("/ship/cover", json!(481)),
        ("/powers/twin", json!(4801)),
        ("/drones", json!([])),
        ("/drones/0/hits", json!(0)),
        ("/drones/0/hits", json!(3)),
        ("/drones/0/seat", json!(26)),
        ("/drones/0/place/x", json!(i32::MIN)),
        ("/drones/1/seat", json!(game.drones[0].seat)),
        ("/groups", json!([1, 0])),
        ("/choice", json!({ "Stages": { "from": 21, "speed": "Normal" } })),
        ("/choice", json!({ "Endless": { "speed": "Normal" } })),
    ];
    for (place, value) in edits {
        let mut edited = good.clone();
        *edited.pointer_mut(place).unwrap_or_else(|| panic!("{place} is kept")) = value.clone();
        let error = read(edited).expect_err(&format!("{place} as {value}"));
        assert!(!error.is_empty());
    }
}

#[test]
fn a_kept_fight_that_cannot_be_is_refused() {
    let good = kept(&begun(20, Speed::Normal));
    let edits = [
        ("/fight", json!(null)),
        ("/fight/boss", json!("Loom")),
        ("/fight/pieces", json!([])),
        ("/fight/pieces/0/left", json!(16)),
        ("/fight/pieces/3/left", json!(0)),
        ("/fight/rings", json!([])),
        ("/fight/rings/0/gaps", json!(0)),
        ("/fight/shuttle", json!(i32::MIN)),
        ("/fight/darts", json!(200)),
        ("/fight/turns", json!(6)),
    ];
    for (place, value) in edits {
        let mut edited = good.clone();
        *edited.pointer_mut(place).unwrap_or_else(|| panic!("{place} is kept")) = value.clone();
        assert!(read(edited).is_err(), "{place} as {value}");
    }
}

/// The numbers in a kept game, by the way to each.
fn numbers(value: &Value, way: &str, found: &mut Vec<String>) {
    match value {
        Value::Number(_) => found.push(way.to_owned()),
        Value::Array(all) => {
            for (at, value) in all.iter().enumerate() {
                numbers(value, &format!("{way}/{at}"), found);
            }
        }
        Value::Object(all) => {
            for (name, value) in all {
                numbers(value, &format!("{way}/{name}"), found);
            }
        }
        _ => {}
    }
}

#[test]
fn no_edited_number_stops_the_program() {
    let mut random = Random::from_seed(17);
    let edits = [
        0,
        1,
        -1,
        2,
        255,
        65_535,
        524_288,
        -524_288,
        i64::from(i32::MAX),
        i64::from(i32::MIN),
        i64::from(u32::MAX),
        i64::from(u32::MAX) - 1,
    ];
    let mut played = 0;
    for number in 0..if cfg!(debug_assertions) { 60 } else { 600 } {
        let good = kept(&under_way(number));
        let mut ways = Vec::new();
        numbers(&good, "", &mut ways);
        for _ in 0..20 {
            let mut edited = good.clone();
            let way = random.pick(&ways).expect("a kept game has numbers");
            let edit = *random.pick(&edits).expect("an edit");
            *edited.pointer_mut(way).expect("a number") = json!(edit);
            let Ok(mut game) = read(edited) else { continue };
            let mut whims = Whims::new(number);
            for _ in 0..3 * STEPS {
                game.step(whims.next()).for_each(drop);
                let _ = game.seen();
            }
            played += 1;
        }
    }
    assert!(played > 100, "{played} of them can be played");
}
