// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The four bosses: their parts, what can be hit when, and that there is a
//! way through whatever they do.

use super::*;
use crate::rules::boss::Fight;
use crate::rules::choice::Press;
use crate::rules::place::Turn;
use crate::rules::seen::SeenBoss;
use crate::rules::shot::WARNING;

const SPEEDS: [Speed; 3] = [Speed::Relaxed, Speed::Normal, Speed::Fast];

/// A boss's stage past its card, whose ship nothing can hit.
fn watched(stage: u8, speed: Speed) -> Game {
    let mut game = begun(stage, speed);
    game.set_help(Help { nothing_hits: true, ..Help::default() });
    game
}

fn fight(game: &mut Game) -> &mut Fight {
    game.fight.as_mut().expect("a fight")
}

fn boss(game: &Game) -> SeenBoss {
    game.seen().boss.expect("a boss")
}

/// Shoots a part away as bolts would, and answers what happened.
fn shoot_away(game: &mut Game, part: Part) -> Vec<Event> {
    let pieces = &fight(game).pieces;
    let number = pieces.iter().position(|piece| piece.part == part).expect("the part");
    let (left, place) = (pieces[number].left, pieces[number].place);
    let mut events = Vec::new();
    for _ in 0..left {
        game.hurt(number, 1, place, &mut events);
    }
    events
}

#[test]
fn each_has_the_parts_strength_and_points_of_the_table() {
    use Part::*;
    type Parts = &'static [(Part, u16)];
    let table: [(u8, Boss, Parts, u32); 4] = [
        (5, Boss::Lantern, &[(LeftPod, 12), (RightPod, 12), (Lamp, 30)], 3_000),
        (10, Boss::Loom, &[(Shuttle, 40)], 5_000),
        (
            15,
            Boss::Orrery,
            &[(OuterMoon, 10), (MiddleMoon, 10), (InnerMoon, 10), (Core, 45)],
            7_000,
        ),
        (20, Boss::Zenith, &[(LeftWing, 15), (RightWing, 15), (Crossbar, 30), (Core, 40)], 10_000),
    ];
    for (stage, which, parts, points) in table {
        let mut game = watched(stage, Speed::Normal);
        let seen = boss(&game);
        assert_eq!(seen.boss, which);
        let strengths: Vec<_> = seen.parts.iter().map(|part| (part.part, part.of)).collect();
        assert_eq!(strengths, parts);
        for (number, &(part, _)) in parts.iter().enumerate() {
            let events = shoot_away(&mut game, part);
            let is_last = number + 1 == parts.len();
            let end = events.iter().find_map(|event| match event {
                Event::PartDown { points, .. } => Some((false, *points)),
                Event::Beaten { points, .. } => Some((true, *points)),
                _ => None,
            });
            assert_eq!(end, Some((is_last, if is_last { points } else { 500 })), "{part:?}");
        }
        assert_eq!(game.score, points + 500 * (parts.len() as u32 - 1));
        let events = steps(&mut game, REST, 1);
        let cleared = matches!(events[0], Event::Cleared { none_lost: 2_000, .. });
        assert!(cleared, "2,000 more when no ship was lost: {events:?}");
    }
}

#[test]
fn a_part_opens_when_those_before_it_are_gone() {
    let open = |game: &Game| -> Vec<Part> {
        boss(game).parts.iter().filter(|part| part.open).map(|part| part.part).collect()
    };
    let mut game = watched(5, Speed::Normal);
    assert_eq!(open(&game), [Part::LeftPod, Part::RightPod]);
    shoot_away(&mut game, Part::RightPod);
    assert_eq!(open(&game), [Part::LeftPod]);
    shoot_away(&mut game, Part::LeftPod);
    assert_eq!(open(&game), [Part::Lamp]);

    let mut game = watched(20, Speed::Normal);
    assert_eq!(open(&game), [Part::LeftWing, Part::RightWing]);
    for (gone, next) in [
        (vec![Part::LeftWing, Part::RightWing], Part::Crossbar),
        (vec![Part::Crossbar], Part::Core),
    ] {
        for part in gone {
            shoot_away(&mut game, part);
        }
        assert_eq!(open(&game), [], "first comes a wave of Darts");
        let events = steps(&mut game, REST, 5 * STEPS);
        assert!(!events.is_empty());
        assert_eq!(open(&game), [next]);
    }
}

#[test]
fn a_bolt_rings_on_what_is_shut_and_strikes_what_is_open() {
    let mut game = watched(5, Speed::Normal);
    let events = steps(&mut game, FIRE, STEPS);
    let lamp = boss(&game).at.place;
    let rang = events.iter().find_map(|event| match event {
        Event::Rang { place } => Some(*place),
        _ => None,
    });
    assert!(rang.is_some_and(|place| (place - lamp).length() < 80 * Place::UNIT), "{events:?}");
    assert_eq!(game.volleys_hit, 0, "it is no hit");
    shoot_away(&mut game, Part::LeftPod);
    shoot_away(&mut game, Part::RightPod);
    let events = steps(&mut game, FIRE, 2 * STEPS);
    assert!(events.iter().any(|event| matches!(event, Event::Struck { part: Part::Lamp, .. })));
}

#[test]
fn the_lantern_sends_rings_of_eight_each_turned_from_the_last() {
    let mut game = watched(5, Speed::Normal);
    shoot_away(&mut game, Part::LeftPod);
    shoot_away(&mut game, Part::RightPod);
    let mut ways: Vec<Vec<Place>> = Vec::new();
    while ways.len() < 4 {
        game.shots.clear();
        steps(&mut game, REST, 1);
        if !game.shots.is_empty() {
            ways.push(game.shots.iter().map(|shot| shot.by).collect());
        }
    }
    assert!(ways.iter().all(|ring| ring.len() == 8));
    for (number, ring) in ways.iter().enumerate() {
        let turned = Turn::degrees(15 * (number as i32 % 3)).way(ring[0].length());
        assert!((ring[0] - turned).length() <= 3, "ring {number}: {:?}, {turned:?}", ring[0]);
    }
}

#[test]
fn the_gap_of_a_thread_is_always_within_reach_of_the_one_before() {
    for (stage, speed) in [(10, Speed::Relaxed), (10, Speed::Normal), (10, Speed::Fast)] {
        let mut game = watched(stage, speed);
        let (mut last, mut since, mut threads) = (None, 0, 0);
        while threads < 200 {
            since += 1;
            game.shots.clear();
            let events = steps(&mut game, REST, 1);
            let Some(gap) = events.iter().find_map(|event| match event {
                Event::Fired { place } if game.shots.len() > 12 => Some(place.x),
                _ => None,
            }) else {
                continue;
            };
            let free = game.shots.iter().map(|shot| (shot.place.x - gap).abs()).min();
            assert!(free.is_some_and(|free| free > 48 * Place::UNIT), "the gap is free");
            if let Some(last) = last.replace(gap) {
                let way: i32 = gap - last;
                // The ship goes 7 quarters of a unit in a step, and has the
                // time from one thread to the next.
                assert!(way.abs() < since * 448 * 2 / 3, "{speed:?}: {way} in {since} steps");
            }
            (since, threads) = (0, threads + 1);
        }
    }
}

#[test]
fn the_loom_at_half_strength_runs_faster_leaves_a_capsule_and_sends_pairs_of_darts() {
    let mut game = watched(10, Speed::Normal);
    let by = |game: &mut Game| {
        let from = fight(game).shuttle;
        steps(game, REST, 10);
        (fight(game).shuttle - from).abs()
    };
    let slow = by(&mut game);
    let place = fight(&mut game).pieces[0].place;
    let mut events = Vec::new();
    for _ in 0..20 {
        game.hurt(0, 1, place, &mut events);
    }
    let dropped = events.iter().filter(|event| matches!(event, Event::Dropped { .. })).count();
    assert_eq!(dropped, 1);
    assert!(by(&mut game) > slow * 3 / 2);
    let mut darts = 0;
    for _ in 0..10 * STEPS {
        steps(&mut game, REST, 1);
        darts = darts.max(game.drones.len());
    }
    assert_eq!(darts, 2);
}

/// The steps between the times when the way to the Orrery's core opens, and
/// how many of all steps it is open.
fn openings(game: &mut Game, seconds: u32) -> (Vec<u32>, u32) {
    let (mut last, mut was_open, mut open) = (None, true, 0);
    let mut between = Vec::new();
    for step in 0..seconds * STEPS {
        steps(game, REST, 1);
        let is_open = fight(game).is_way_open(0);
        open += u32::from(is_open);
        if is_open && !was_open {
            between.extend(last.replace(step).map(|last| step - last));
        }
        was_open = is_open;
    }
    (between, open * 100 / (seconds * STEPS))
}

#[test]
fn the_orrerys_rings_line_up_about_once_in_two_and_a_half_seconds() {
    let mut game = watched(15, Speed::Normal);
    let (between, open) = openings(&mut game, 300);
    let tenths = between.iter().sum::<u32>() * 10 / between.len() as u32 / STEPS;
    assert!((21..=28).contains(&tenths), "every {tenths} tenths of a second");
    let longest = between.iter().max().map(|steps| steps / STEPS);
    assert!(longest.is_some_and(|seconds| seconds < 8), "{longest:?} seconds at the longest");
    assert!((25..=45).contains(&open), "open for {open} percent of the time");
}

#[test]
fn the_orrerys_rings_turn_at_20_31_and_47_degrees_one_against_the_others() {
    let mut game = watched(15, Speed::Normal);
    let turned = |game: &Game| boss(game).rings.iter().map(|ring| ring.gaps[0]).collect::<Vec<_>>();
    let before = turned(&game);
    steps(&mut game, REST, STEPS);
    for ((before, after), degrees) in before.iter().zip(turned(&game)).zip([20, -31, 47]) {
        let off = (after + -*before + Turn::degrees(-degrees)).0.cast_signed();
        assert!(off.unsigned_abs() < Turn::degrees(1).0, "{degrees} degrees");
    }
}

#[test]
fn a_moon_shot_away_stops_its_ring_with_a_gap_at_its_foot() {
    let mut game = watched(15, Speed::Normal);
    let moons = [Part::OuterMoon, Part::MiddleMoon, Part::InnerMoon];
    for (gone, part) in moons.into_iter().enumerate() {
        shoot_away(&mut game, part);
        steps(&mut game, REST, 7 * STEPS);
        for (number, ring) in boss(&game).rings.iter().enumerate() {
            let stands = ring.by == Turn::default() && ring.gaps[0] == Turn::default();
            assert_eq!(stands, number <= gone, "ring {number} after {part:?}");
        }
    }
    let (_, open) = openings(&mut game, 10);
    assert_eq!(open, 100, "the way stays open once all moons are gone");
}

#[test]
fn the_zeniths_plates_circle_faster_the_weaker_its_core_is() {
    let mut game = watched(20, Speed::Normal);
    for part in [Part::LeftWing, Part::RightWing, Part::Crossbar] {
        shoot_away(&mut game, part);
    }
    steps(&mut game, REST, 5 * STEPS);
    let slow = boss(&game).rings[0].by;
    let place = fight(&mut game).pieces[3].place;
    for _ in 0..39 {
        game.hurt(3, 1, place, &mut Vec::new());
    }
    steps(&mut game, REST, 1);
    assert!(boss(&game).rings[0].by.0 > slow.0 * 2);
}

#[test]
fn a_lost_ship_leaves_a_boss_as_weak_as_it_was() {
    let mut game = begun(5, Speed::Normal);
    let place = fight(&mut game).pieces[0].place;
    for _ in 0..5 {
        game.hurt(0, 1, place, &mut Vec::new());
    }
    game.shots = vec![shot(240, 578)];
    assert!(matches!(steps(&mut game, REST, 1)[..], [Event::LostShip { .. }]));
    let left: Vec<u16> = boss(&game).parts.iter().map(|part| part.left).collect();
    assert_eq!(left, [7, 12, 30]);
    let mut events = steps(&mut game, REST, 359 + 480);
    events.retain(|event| matches!(event, Event::Fired { .. }));
    assert!(events.is_empty(), "nothing fires until its cover is over: {events:?}");
}

#[test]
fn a_boss_is_a_quarter_stronger_with_each_round_and_attacks_sooner() {
    for speed in SPEEDS {
        let press = |round| Press::new(speed, 5, round);
        assert_eq!([1, 2, 3, 4, 5].map(|round| press(round).strength(12)), [12, 15, 18, 21, 21]);
        assert_eq!(press(2).between_attacks(100), press(1).between_attacks(100) * 9 / 10);
        assert!(press(4).between_attacks(14) >= u32::from(WARNING), "still told in time");
    }
}
