// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The drones: what they bring, how they dive and fire, and the capsules
//! they leave.

use std::collections::HashMap;

use super::player::{Hands, Player, THINKS};
use super::*;
use crate::rules::choice::Press;
use crate::rules::place::Turn;
use crate::rules::ship::Ship;
use crate::rules::shot::WARNING;
use crate::stages;

const KINDS: [Kind; 4] = [Kind::Dart, Kind::Kite, Kind::Seed, Kind::Prism];

/// A game at a stage that is past its card, whose ship nothing can hit.
fn watched(stage: u8, speed: Speed) -> Game {
    let mut game = begun(stage, speed);
    game.set_help(Help { nothing_hits: true, ..Help::default() });
    game
}

/// A quiet game with a drone that dives at the ship from the middle.
fn diving(stage: u8, kind: Kind) -> Game {
    let mut game = quiet(stage);
    let number = hang(&mut game, kind, 240, 120);
    let ship = game.ship.place;
    let mut random = game.random.clone();
    game.drones[number].dive(ship, &mut random);
    game
}

#[test]
fn a_drone_brings_twice_the_points_when_it_dives() {
    for (kind, points) in KINDS.into_iter().zip([30, 60, 90, 120]) {
        let mut game = quiet(1);
        let mut events = Vec::new();
        let number = hang(&mut game, kind, 100, 100);
        game.take_down(number, None, &mut events);
        assert_eq!((game.score, game.meter), (points, 0), "{kind:?} in place");

        let mut game = diving(1, kind);
        game.take_down(1, None, &mut events);
        assert_eq!((game.score, game.meter), (2 * points, 2), "{kind:?} in a dive");
    }
}

#[test]
fn a_prism_cracks_at_the_first_hit_and_is_gone_with_the_second() {
    let mut game = quiet(1);
    let number = hang(&mut game, Kind::Prism, 240, 300);
    let place = game.drones[number].place;
    let mut events = Vec::new();
    for hits in [1, 2] {
        game.ship.reloads = 0;
        game.fire(FIRE, &mut events);
        while !game.bolts.is_empty() {
            game.bolts_go(&mut events);
        }
        assert_eq!(game.volleys_hit, hits);
    }
    assert_eq!(events[1], Event::Cracked { place });
    assert!(matches!(events[3], Event::Down { kind: Kind::Prism, points: 120, .. }));
}

#[test]
fn a_seed_splits_into_two_darts_from_stage_11_on() {
    for (stage, darts) in [(9, 0), (11, 2)] {
        let mut game = quiet(stage);
        let number = hang(&mut game, Kind::Seed, 200, 200);
        let mut events = Vec::new();
        game.take_down(number, None, &mut events);
        let split = matches!(events[0], Event::Down { splits, .. } if splits);
        assert_eq!((game.drones.len() - 1, split), (darts, darts > 0), "on stage {stage}");
        assert!(game.drones[1..].iter().all(|dart| dart.kind == Kind::Dart && dart.is_diving()));
        let gone = steps(&mut game, to(16, 612), 6 * STEPS);
        assert!(gone.iter().all(|event| !matches!(event, Event::Fired { .. })), "they do not fire");
        assert_eq!(game.drones.len(), 1, "they leave for good");
    }
}

#[test]
fn a_dart_fires_once_in_a_dive_a_kite_twice_and_a_seed_never() {
    for (kind, times) in [(Kind::Dart, 1), (Kind::Kite, 2), (Kind::Seed, 0)] {
        let mut game = diving(1, kind);
        let events = steps(&mut game, to(16, 612), 6 * STEPS);
        let fired = events.iter().filter(|event| matches!(event, Event::Fired { .. })).count();
        assert_eq!(fired, times, "{kind:?}");
    }
}

#[test]
fn a_prism_stands_halfway_and_fires_a_fan_of_three() {
    let mut game = diving(1, Kind::Prism);
    let mut stood = 0;
    let mut fan = Vec::new();
    while game.drones.len() > 1 {
        let place = game.drones[1].place;
        let fired = steps(&mut game, REST, 1).iter().any(|e| matches!(e, Event::Fired { .. }));
        if fired {
            fan = game.shots.iter().map(|shot| shot.by).collect();
        }
        stood += u32::from(game.drones.get(1).is_some_and(|drone| drone.place == place));
    }
    assert!((168..=170).contains(&stood), "it stood for {stood} steps");
    let [left, middle, right] = fan[..] else { panic!("{fan:?}") };
    let shots = Press::new(Speed::Normal, 1, 1).shots();
    for shot in [left, middle, right] {
        assert!((shot.length() - shots).abs() <= 2, "{shot:?}");
    }
    let turned = |degrees| middle.turned(Turn::degrees(degrees));
    assert!((turned(-14) - left).length() <= 3 && (turned(14) - right).length() <= 3);
}

#[test]
fn shots_go_200_260_and_320_units_a_second_and_faster_by_8_percent_a_round() {
    for (speed, units) in [(Speed::Relaxed, 200), (Speed::Normal, 260), (Speed::Fast, 320)] {
        for (round, percent) in [(1, 100), (2, 108), (3, 116), (4, 124), (5, 124), (90, 124)] {
            let a_second = Press::new(speed, 1, round).shots() * STEPS as i32 / Place::UNIT;
            let wanted = units * percent / 100;
            assert!((wanted - 2..=wanted).contains(&a_second), "{speed:?} {round}: {a_second}");
        }
    }
}

#[test]
fn dives_come_as_fast_after_each_other_as_the_table_says_and_sooner_when_few_are_left() {
    let table = [(Speed::Relaxed, 34, 18, 3), (Speed::Normal, 24, 12, 4), (Speed::Fast, 18, 9, 5)];
    for (speed, first, last, most) in table {
        let tenths =
            |stage, round| Press::new(speed, stage, round).between_dives(20, 20) * 10 / STEPS;
        assert_eq!((tenths(1, 1), tenths(20, 1)), (first, last), "{speed:?}");
        assert_eq!(tenths(20, 3), last * 8 / 10, "a tenth shorter with each round");
        assert_eq!(tenths(20, 9), tenths(20, 4));
        let press = Press::new(speed, 1, 1);
        assert!(press.between_dives(1, 20) < press.between_dives(20, 20) / 2);
        assert_eq!((press.divers(), Press::new(speed, 20, 1).divers()), (1, most));
    }
}

#[test]
fn never_more_dive_at_once_than_the_speed_allows_and_each_comes_home() {
    for (speed, most) in [(Speed::Relaxed, 3), (Speed::Normal, 4), (Speed::Fast, 5)] {
        for stage in [1, 8, 18, 19] {
            let mut game = watched(stage, speed);
            let all = game.drones.len();
            let mut at_once = 0;
            for _ in 0..40 * STEPS {
                game.step(REST).for_each(drop);
                let dive = game.drones.iter().filter(|drone| drone.is_diving()).count();
                at_once = at_once.max(dive);
            }
            assert!((1..=most).contains(&at_once), "{speed:?} {stage}: {at_once} at once");
            assert_eq!(game.drones.len(), all, "none is lost by itself");
        }
    }
}

#[test]
fn a_later_wave_comes_once_few_of_the_first_are_left() {
    let number = (1..=stages::COUNT)
        .find(|&number| {
            stages::stage(number).is_ok_and(|stage| stage.waves.iter().any(|wave| wave.later))
        })
        .expect("a stage with two waves");
    let mut game = watched(number, Speed::Normal);
    steps(&mut game, REST, 20 * STEPS);
    let waits = |game: &Game| {
        game.drones.iter().filter(|drone| matches!(drone.flight, Flight::Waits { .. })).count()
    };
    let later = waits(&game);
    assert!(later > 0, "the second waits for as long as the first is there");
    while game.drones.len() > later + 4 {
        let first = game.drones.iter().position(Drone::is_there).expect("one of the first");
        game.drones.remove(first);
    }
    steps(&mut game, REST, 5 * STEPS);
    assert_eq!(waits(&game), 0);
}

/// What brightens before it fires, by what tells it from the others.
fn bright(game: &Game) -> HashMap<String, (u8, Place)> {
    let seen = game.seen();
    let mut bright = HashMap::new();
    for drone in &seen.drones {
        // Two loose Darts are told apart by where they are now.
        let name = match drone.star {
            Some(star) => format!("star {star}"),
            None => format!("loose {:?}", drone.at.before),
        };
        bright.insert(name, (drone.bright, drone.at.place));
    }
    if let Some(boss) = seen.boss {
        for part in boss.parts {
            bright.insert(format!("{:?}", part.part), (part.bright, part.at.place));
        }
        if let Some(gap) = boss.gap {
            bright.insert("gap".into(), (gap.bright, gap.place));
        }
    }
    bright
}

#[test]
fn whatever_fires_has_brightened_evenly_for_half_a_second() {
    let steepest = 255 / u8::try_from(WARNING).expect("half a second") + 1;
    for stage in 1..=stages::COUNT {
        let mut game = watched(stage, Speed::Fast);
        let mut player = Player::new(Hands::Careless, 1);
        let mut before = bright(&game);
        let mut fired = 0;
        for step in 0..40 * STEPS {
            let input = if step % THINKS == 0 { player.plays(&game) } else { FIRE };
            let events = steps(&mut game, input, 1);
            let now = bright(&game);
            for (name, (bright, _)) in &now {
                let last = before.get(name).map_or(0, |(bright, _)| *bright);
                let loose = name.starts_with("loose");
                assert!(loose || *bright <= last.saturating_add(steepest), "stage {stage}: {name}");
            }
            for place in events.iter().filter_map(|event| match event {
                Event::Fired { place } => Some(*place),
                _ => None,
            }) {
                let near = |at: &Place| (*at - place).length() < 8 * Place::UNIT;
                let told = before.values().any(|(bright, at)| *bright >= 250 && near(at));
                assert!(told, "stage {stage}, step {step}: a shot from {place:?}");
                fired += 1;
            }
            before = now;
        }
        assert!(fired > 0 || game.status() != Status::Playing, "stage {stage}");
    }
}

#[test]
fn one_diving_drone_in_eight_and_one_prism_in_three_leave_a_capsule_two_at_most() {
    let mut game = quiet(1);
    let mut left = |kind: Kind, dives: bool| {
        let mut capsules = 0;
        for _ in 0..8_000 {
            game.capsules.clear();
            let number = hang(&mut game, kind, 240, 120);
            if dives {
                let mut random = game.random.clone();
                game.drones[number].dive(Place::units(240, 580), &mut random);
            }
            game.take_down(number, None, &mut Vec::new());
            capsules += game.capsules.len();
        }
        capsules
    };
    assert_eq!(left(Kind::Dart, false), 0);
    assert!((900..1_100).contains(&left(Kind::Dart, true)));
    assert!((2_500..2_830).contains(&left(Kind::Prism, false)));
    for _ in 0..100 {
        let number = hang(&mut game, Kind::Prism, 240, 120);
        game.take_down(number, None, &mut Vec::new());
        assert!(game.capsules.len() <= 2);
    }
}

/// With a lost turn nothing would happen in the first five seconds of some.
#[test]
fn the_first_dive_comes_within_a_second_of_the_first_drone_in_place() {
    for (speed, stage) in [(Speed::Relaxed, 1), (Speed::Normal, 4), (Speed::Fast, 6)] {
        let mut game = watched(stage, speed);
        let hangs = |drone: &Drone| matches!(drone.flight, Flight::InPlace { .. });
        while !game.drones.iter().any(hangs) {
            steps(&mut game, REST, 1);
        }
        let events = steps(&mut game, REST, STEPS);
        let dives = events.iter().any(|event| matches!(event, Event::Dives { .. }));
        assert!(dives, "stage {stage} at {speed:?}: {events:?}");
    }
}

/// A drone that is hit on its way in may be half outside.
#[test]
fn every_capsule_falls_where_the_ship_can_catch_it() {
    for x in [-20, 0, 480, 500] {
        let mut game = quiet(1);
        while game.capsules.is_empty() {
            let number = hang(&mut game, Kind::Prism, x, 120);
            game.take_down(number, None, &mut Vec::new());
        }
        let falls = game.capsules[0].place.x;
        let below = Input { steer: Steer::To(Place { x: falls, y: Ship::TO.y }), ..REST };
        let events = steps(&mut game, below, 10 * STEPS);
        assert!(events.iter().any(|event| matches!(event, Event::Caught { .. })), "at {x}");
    }
}

#[test]
fn a_life_falls_only_when_there_is_room_for_a_ship() {
    let mut random = dukui::Random::from_seed(3);
    let mut chances = |room| {
        let mut counts = HashMap::new();
        for _ in 0..10_000 {
            *counts.entry(format!("{:?}", Power::by_chance(&mut random, room))).or_insert(0) += 1;
        }
        counts
    };
    let (with, without) = (chances(true), chances(false));
    assert_eq!((with.len(), without.len()), (5, 4), "{with:?} {without:?}");
    assert!(!without.contains_key("Life"));
}

#[test]
fn a_shot_that_passes_near_fills_half_a_part_once_and_one_that_touches_none() {
    // The core reaches 3.5 units, and near is within 14 of it.
    for (aside, halves) in [(7, 1), (17, 1), (18, 0)] {
        let mut game = quiet(1);
        game.shots = vec![shot(240 + aside, 500)];
        let events = steps(&mut game, REST, 150);
        let near = events.iter().filter(|event| matches!(event, Event::Near { .. })).count();
        assert_eq!((near, game.meter), (halves, halves as u8), "{aside} units aside");
        assert_eq!(game.ships, 3);
    }
    let mut game = quiet(1);
    game.shots = vec![shot(243, 500)];
    let events = steps(&mut game, REST, 100);
    assert!(matches!(events[..], [Event::LostShip { .. }]), "{events:?}");
}
