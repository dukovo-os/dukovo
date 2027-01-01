// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whatever comes, some way through it is safe. The search takes the ship
//! everywhere it can go: for each part of the lowest third it keeps one game
//! in which the ship came there without ever being hit, and goes on from all
//! of them at once.

use super::*;
use crate::rules::ship::Ship;
use crate::stages;

/// The parts of the lowest third from side to side and from top to bottom.
const PARTS: (i32, i32) = (14, 3);
/// The steps the ship goes one way: an eighth of a second.
const GOES: u32 = 30;
/// The seconds each search looks ahead, and how many stages it is done for.
const SECONDS: u32 = if cfg!(debug_assertions) { 6 } else { 40 };
const SKIPS: usize = if cfg!(debug_assertions) { 9 } else { 1 };
/// The fewest parts that may be safe at any time, of all 42.
const FEWEST: usize = 21;

/// The part of the lowest third a place is in.
fn part(place: Place) -> usize {
    let share = |at: i32, from: i32, to: i32, parts: i32| (at - from) * parts / (to - from + 1);
    let x = share(place.x, Ship::FROM.x, Ship::TO.x, PARTS.0);
    let y = share(place.y, Ship::FROM.y, Ship::TO.y, PARTS.1);
    (y * PARTS.0 + x) as usize
}

/// The fewest parts that could be reached safely at any time from `start`.
fn fewest_safe(start: Game) -> usize {
    let mut games = vec![start];
    let mut fewest = usize::MAX;
    for turn in 0..SECONDS * STEPS / GOES {
        let mut there: Vec<Option<Game>> = vec![None; (PARTS.0 * PARTS.1) as usize];
        for game in &games {
            for (x, y) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                let mut game = game.clone();
                let hit = |event| matches!(event, Event::LostShip { .. });
                if (0..GOES).any(|_| game.step(keys(x, y)).any(hit)) {
                    continue;
                }
                let place = &mut there[part(game.ship.place)];
                if place.is_none() {
                    *place = Some(game);
                }
            }
        }
        games = there.into_iter().flatten().collect();
        // The ship begins at one place, and needs a second to get around.
        if turn * GOES >= STEPS {
            fewest = fewest.min(games.len());
        }
        if games.is_empty() {
            return 0;
        }
    }
    fewest
}

/// A fight whose first `gone` parts are shot away.
fn fight(stage: u8, gone: usize) -> Game {
    let mut game = begun(stage, Speed::Fast);
    for number in 0..gone {
        let piece = game.fight.as_ref().expect("a fight").pieces[number];
        game.hurt(number, piece.left, piece.place, &mut Vec::new());
    }
    game.capsules.clear();
    game
}

/// Every pattern: each figure whole, half of it, and its second wave, and
/// each boss with ever more of its parts gone.
fn patterns() -> Vec<(String, Game)> {
    let mut patterns = Vec::new();
    for number in 1..=stages::COUNT {
        let stage = stages::stage(number).expect("a stage");
        if stage.boss.is_some() {
            let parts = begun(number, Speed::Fast).seen().boss.map_or(0, |boss| boss.parts.len());
            for gone in 0..parts {
                patterns
                    .push((format!("{} with {gone} parts gone", stage.name), fight(number, gone)));
            }
            continue;
        }
        let whole = begun(number, Speed::Fast);
        let mut half = whole.clone();
        let mut at = 0;
        half.drones.retain(|_| {
            at += 1;
            at % 2 == 0
        });
        if stage.waves.iter().any(|wave| wave.later) {
            let mut later = whole.clone();
            later.drones.retain(|drone| !matches!(drone.flight, Flight::Waits { group: 0, .. }));
            patterns.push((format!("{}, its second wave", stage.name), later));
        }
        patterns.push((format!("{}, half of it", stage.name), half));
        patterns.push((stage.name.clone(), whole));
    }
    // The Loom at half its strength, with its Darts.
    let mut weak = begun(10, Speed::Fast);
    weak.hurt(0, 20, Place::units(240, 100), &mut Vec::new());
    weak.capsules.clear();
    patterns.push(("The Loom, weak".into(), weak));
    patterns
}

#[test]
fn some_way_is_always_safe_whatever_a_wave_or_a_boss_fires_at_fast() {
    let hardest = patterns().into_iter().map(|(name, mut game)| {
        game.round = 4;
        (format!("{name}, in the fourth round"), game)
    });
    let patterns: Vec<_> = patterns().into_iter().chain(hardest).step_by(SKIPS).collect();
    let fewest = each(patterns.len(), |number| fewest_safe(patterns[number].1.clone()));
    for ((name, _), fewest) in patterns.iter().zip(&fewest) {
        println!("{name}: {fewest} parts at the fewest");
    }
    for ((name, _), fewest) in patterns.iter().zip(fewest) {
        assert!(fewest >= FEWEST, "{name}: {fewest} parts of the lowest third are safe");
    }
}

#[test]
fn the_search_finds_no_way_where_there_is_none() {
    let mut game = quiet(1);
    game.shots.extend((0..49).map(|at| shot(10 * at, 430)));
    assert_eq!(fewest_safe(game), 0, "a row of shots without a gap");
}
