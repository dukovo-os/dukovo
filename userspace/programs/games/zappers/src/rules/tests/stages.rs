// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a stage begins and ends, and what comes after it.

use super::*;
use crate::rules::hits::BOLT;
use crate::rules::shot::{Bolt, Capsule};
use crate::stages;

/// Shoots away what is left of a stage at once, and answers what the step
/// after it says.
fn clear(game: &mut Game) -> Vec<Event> {
    game.drones.clear();
    game.fight = None;
    steps(game, REST, 1)
}

#[test]
fn a_stage_begins_with_two_seconds_of_its_card() {
    let mut game = Game::new(one(3, Speed::Fast), Help::default(), 1).expect("a stage");
    assert_eq!(steps(&mut game, FIRE, 1), [Event::Began { stage: 3, round: 1 }]);
    assert!(steps(&mut game, FIRE, 2 * STEPS - 1).is_empty(), "nothing fires or comes");
    assert!(game.seen().opening && game.seen().drones.is_empty());
    steps(&mut game, REST, 1);
    let seen = game.seen();
    assert!(!seen.opening && seen.drones.len() == 1);
    assert_eq!((seen.name, seen.stage), ("The Hook", 3));
}

#[test]
fn every_drone_comes_to_its_place_and_hangs_there_as_the_figure_moves() {
    for stage in (1..=stages::COUNT).filter(|stage| stage % 5 != 0) {
        let mut game = begun(stage, Speed::Normal);
        game.set_help(Help { nothing_hits: true, ..Help::default() });
        let first = game
            .drones
            .iter()
            .filter(|drone| matches!(drone.flight, Flight::Waits { group: 0, .. }));
        let first = first.count();
        let mut hung = std::collections::HashSet::new();
        for _ in 0..12 * STEPS {
            steps(&mut game, REST, 1);
            let seen = game.seen();
            for drone in &game.drones {
                let (Flight::InPlace { .. }, Some(seat)) = (&drone.flight, drone.seat) else {
                    continue;
                };
                hung.insert(seat);
                let star = seen.stars[usize::from(seat)];
                assert_eq!((drone.place, star.lit), (star.place, false), "stage {stage}");
            }
        }
        assert_eq!(hung.len(), first, "stage {stage}");
    }
}

#[test]
fn a_drone_gone_leaves_its_star_lit_and_the_last_joins_the_lines() {
    let mut game = begun(1, Speed::Normal);
    steps(&mut game, REST, 8 * STEPS);
    let number = game.drones.iter().position(|drone| drone.seat == Some(4)).expect("its drone");
    let mut events = Vec::new();
    game.take_down(number, None, &mut events);
    assert!(matches!(events[0], Event::Down { star: Some(4), .. }));
    let lit: Vec<usize> =
        (0..).zip(game.seen().stars).filter(|(_, star)| star.lit).map(|(at, _)| at).collect();
    assert_eq!(lit, [4]);

    let events = clear(&mut game);
    let Event::Cleared { stage: 1, lines, .. } = &events[0] else { panic!("{events:?}") };
    let seen = game.seen();
    assert!(seen.stars.iter().all(|star| star.lit));
    let ends: Vec<(Place, Place)> = seen
        .lines
        .iter()
        .map(|&(a, b)| (seen.stars[usize::from(a)].place, seen.stars[usize::from(b)].place))
        .collect();
    assert_eq!(*lines, ends);
}

#[test]
fn a_stage_brings_a_thousand_times_its_accuracy_and_500_for_no_ship_lost() {
    for (volleys, hit, lost, points, none_lost) in
        [(8, 6, false, 750, 500), (3, 3, true, 1_000, 0), (0, 0, false, 0, 500)]
    {
        let mut game = begun(1, Speed::Normal);
        (game.volleys, game.volleys_hit, game.lost_one) = (volleys, hit, lost);
        let events = clear(&mut game);
        let Event::Cleared { accuracy, points: earned, none_lost: more, .. } = events[0] else {
            panic!("{events:?}")
        };
        assert_eq!((u32::from(accuracy) * 10, earned, more), (points, points, none_lost));
        assert_eq!(game.score, points + none_lost);
        let brought = game.seen().brought.expect("a cleared stage shows what it brought");
        assert_eq!((brought.points, brought.none_lost), (points, none_lost));
        assert_eq!(events[1], Event::Ended(Ending::Cleared), "a stage alone ends there");
    }
}

#[test]
fn a_volley_that_is_still_in_the_air_at_the_end_counts_neither_way() {
    let mut game = begun(1, Speed::Normal);
    steps(&mut game, FIRE, 1);
    (game.volleys_hit, game.volleys) = (1, 2);
    game.bolts[0].volley = 2;
    let events = clear(&mut game);
    assert!(matches!(events[0], Event::Cleared { accuracy: 100, .. }), "{events:?}");
}

#[test]
fn the_next_stage_comes_after_four_seconds_or_when_the_person_goes_on() {
    let begins = |input: Input| {
        let choice = Choice::Stages { from: 1, speed: Speed::Normal };
        let mut game = Game::new(choice, Help::default(), 1).expect("a stage");
        steps(&mut game, REST, OPENING + 1);
        clear(&mut game);
        assert_eq!(game.status(), Status::Cleared);
        (1..)
            .find(|_| {
                let began = Event::Began { stage: 2, round: 1 };
                game.step(input).any(|event| event == began)
            })
            .expect("the next stage")
    };
    // The last step sets the stage up, and the one after it says so.
    assert_eq!(begins(REST), 4 * STEPS + 1);
    assert_eq!(begins(Input { go_on: true, ..REST }), STEPS / 2 + 1, "a hasty press waits");
}

#[test]
fn after_the_last_stage_endless_begins_a_step_harder() {
    let choice = Choice::Stages { from: stages::COUNT, speed: Speed::Normal };
    let mut game = Game::new(choice, Help::default(), 1).expect("a stage");
    let on = Input { go_on: true, ..REST };
    let mut began = Vec::new();
    while began.len() < 62 {
        for event in steps(&mut game, on, 1) {
            if let Event::Began { stage, round } = event {
                began.push((stage, round));
            }
        }
        if game.status() == Status::Playing && game.steps > OPENING {
            clear(&mut game);
        }
    }
    assert_eq!(began[..3], [(20, 1), (1, 2), (2, 2)]);
    assert_eq!((began[20], began[21], began[61]), ((20, 2), (1, 3), (1, 5)));

    let endless = Choice::Endless { speed: Speed::Normal };
    let mut game = Game::new(endless, Help::default(), 1).expect("a stage");
    assert_eq!(steps(&mut game, REST, 1), [Event::Began { stage: 1, round: 2 }]);
}

#[test]
fn a_shield_ends_with_its_stage_and_other_powers_go_on() {
    let choice = Choice::Stages { from: 1, speed: Speed::Normal };
    let mut game = Game::new(choice, Help::default(), 1).expect("a stage");
    steps(&mut game, REST, OPENING + 1);
    game.powers.take(Power::Shield);
    game.powers.take(Power::Rapid);
    clear(&mut game);
    let left = game.powers.rapid;
    steps(&mut game, REST, 4 * STEPS);
    assert_eq!((game.powers.rapid, game.powers.shield), (left, false), "the card takes no time");
}

/// A bolt that meets what is at `place` in the next step.
fn bolt_at(game: &mut Game, place: Place) {
    game.volleys += 1;
    let before = place + Place::units(0, 4);
    let by = Place { x: 0, y: -BOLT };
    game.bolts.push(Bolt { before, place: before, by, volley: game.volleys, hit: false });
}

#[test]
fn a_boss_beaten_in_the_step_of_a_hit_costs_no_ship() {
    let mut game = begun(10, Speed::Normal);
    let shuttle = &mut game.fight.as_mut().expect("the Loom").pieces[0];
    shuttle.left = 1;
    let place = shuttle.place;
    bolt_at(&mut game, place);
    game.shots = vec![shot(240, 578)];
    let events = steps(&mut game, REST, 1);
    let lost = |event: &Event| matches!(event, Event::LostShip { .. });
    assert!(!events.iter().any(lost), "{events:?}");
    assert!(events.iter().any(|event| matches!(event, Event::Cleared { none_lost: 2_000, .. })));
}

#[test]
fn a_ship_lost_in_the_step_that_clears_a_figure_is_lost() {
    let mut game = quiet(1);
    let last = Drone::of_seat(Kind::Dart, 0, Flight::InPlace { leaves: None });
    let place = game.stage.seats[0].place;
    game.drones = vec![Drone { before: place, place, ..last }];
    bolt_at(&mut game, place);
    game.shots = vec![shot(240, 578)];
    let events = steps(&mut game, REST, 1);
    assert!(events.iter().any(|event| matches!(event, Event::LostShip { left: 2, .. })));
    assert!(events.iter().any(|event| matches!(event, Event::Cleared { none_lost: 0, .. })));
}

#[test]
fn a_seed_that_splits_last_keeps_the_stage_open_until_its_darts_are_gone() {
    let mut game = quiet(11);
    let last = Drone::of_seat(Kind::Seed, 0, Flight::InPlace { leaves: None });
    let place = game.stage.seats[0].place;
    game.drones = vec![Drone { before: place, place, ..last }];
    bolt_at(&mut game, place);
    let events = steps(&mut game, REST, 1);
    assert!(matches!(events[..], [Event::Down { splits: true, .. }]), "{events:?}");
    assert_eq!((game.status(), game.drones.len()), (Status::Playing, 2));
    game.set_help(Help { nothing_hits: true, ..Help::default() });
    let events = steps(&mut game, REST, 6 * STEPS);
    assert!(events.iter().any(|event| matches!(event, Event::Cleared { .. })), "{events:?}");
}

/// It fell from the last drone, and would be gone before anything can hit.
#[test]
fn a_shield_caught_while_the_card_stands_is_there_in_the_next_stage() {
    let choice = Choice::Stages { from: 1, speed: Speed::Normal };
    let mut game = Game::new(choice, Help::default(), 1).expect("a stage");
    steps(&mut game, REST, OPENING + 1);
    let place = Place::units(240, 540);
    clear(&mut game);
    game.capsules.push(Capsule { power: Power::Shield, before: place, place });
    let events = steps(&mut game, REST, STEPS);
    assert!(events.iter().any(|event| matches!(event, Event::Caught { .. })));
    steps(&mut game, REST, 4 * STEPS);
    assert!(game.stage.number == 2 && game.powers.shield);
}

#[test]
fn a_stage_that_is_not_there_is_refused() {
    for stage in [0, 21, 255] {
        assert!(Game::new(one(stage, Speed::Normal), Help::default(), 0).is_err());
        let choice = Choice::Stages { from: stage, speed: Speed::Normal };
        assert!(Game::new(choice, Help::default(), 0).is_err());
    }
}
