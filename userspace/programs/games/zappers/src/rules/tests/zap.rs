// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Zap: when it goes, how far it leaps, and what it takes.

use super::*;

/// A quiet game with a full meter and drones that hang at these places.
fn charged(stage: u8, drones: &[(Kind, i32, i32)]) -> Game {
    let mut game = quiet(stage);
    game.meter = 24;
    for &(kind, x, y) in drones {
        hang(&mut game, kind, x, y);
    }
    game
}

fn zap(game: &mut Game) -> Vec<Event> {
    let mut events = Vec::new();
    game.zap(&mut events);
    events
}

#[test]
fn twelve_dives_shot_down_fill_the_meter_and_the_twelfth_says_so() {
    let mut game = quiet(1);
    for number in 1..=13 {
        hang(&mut game, Kind::Dart, 240, 120);
        let mut random = game.random.clone();
        game.drones[1].dive(Place::units(240, 580), &mut random);
        let mut events = Vec::new();
        game.take_down(1, None, &mut events);
        assert_eq!(events.contains(&Event::ZapReady), number == 12, "after {number}");
    }
    let seen = game.seen();
    assert_eq!((seen.zap, seen.zap_full), (24, 24));
}

#[test]
fn it_goes_to_the_nearest_and_leaps_on_within_150_units() {
    let drones = [
        (Kind::Dart, 240, 300),
        (Kind::Kite, 340, 300),
        (Kind::Prism, 340, 160),
        // 151 units from the last.
        (Kind::Dart, 189, 160),
    ];
    let mut game = charged(1, &drones);
    let events = zap(&mut game);
    let ship = game.ship.place;
    let points = vec![ship, Place::units(240, 300), Place::units(340, 300), Place::units(340, 160)];
    let score = 60 + 120 + 240;
    assert_eq!(events[0], Event::Zapped { points, drones: 3, score });
    assert_eq!(events.len(), 4, "a Prism is gone at once");
    assert!(events[1..].iter().all(|event| matches!(event, Event::Down { zapped: true, .. })));
    assert_eq!((game.score, game.meter, game.drones.len()), (score, 0, 2));
}

#[test]
fn it_takes_six_and_each_beyond_the_third_brings_100_points_more() {
    let drones: Vec<(Kind, i32, i32)> =
        (0..7).map(|number| (Kind::Dart, 230 + 40 * number, 200)).collect();
    let mut game = charged(1, &drones);
    let events = zap(&mut game);
    assert!(matches!(events[0], Event::Zapped { drones: 6, score: 660, .. }), "{events:?}");
    assert_eq!(game.drones.len(), 2);
}

#[test]
fn shots_within_20_units_of_its_bolt_are_gone() {
    let mut game = charged(1, &[(Kind::Dart, 240, 300)]);
    game.shots = vec![shot(259, 400), shot(261, 400), shot(240, 279), shot(222, 300)];
    zap(&mut game);
    let left: Vec<Place> = game.shots.iter().map(|shot| shot.place).collect();
    assert_eq!(left, [Place::units(261, 400), Place::units(240, 279)]);
}

#[test]
fn it_takes_six_hits_off_a_part_of_a_boss_and_ends_there() {
    let mut game = begun(5, Speed::Normal);
    game.meter = 24;
    hang(&mut game, Kind::Dart, 156, 260);
    let events = zap(&mut game);
    assert!(matches!(&events[0], Event::Zapped { drones: 1, points, .. } if points.len() == 3));
    assert!(matches!(events[2], Event::Struck { part: Part::LeftPod, .. }), "{events:?}");
    let left: Vec<u16> = game.seen().boss.expect("a boss").parts.iter().map(|p| p.left).collect();
    assert_eq!(left, [6, 12, 30], "the lamp is shut");
}

#[test]
fn it_stays_until_it_is_full_and_has_something_to_go_to() {
    let mut game = charged(1, &[(Kind::Dart, 240, 300)]);
    game.meter = 23;
    assert!(zap(&mut game).is_empty());
    let mut game = charged(1, &[]);
    assert!(steps(&mut game, ZAP, 1).is_empty());
    assert_eq!(game.meter, 24);
}

#[test]
fn a_seed_it_takes_does_not_split() {
    let mut game = charged(12, &[(Kind::Seed, 240, 300)]);
    zap(&mut game);
    assert_eq!(game.drones.len(), 1);
}
