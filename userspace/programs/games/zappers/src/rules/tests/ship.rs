// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ship: where it goes, how it fires, what it catches, and how it is
//! lost and won.

use super::*;
use crate::rules::hits::BOLT;
use crate::rules::ship::{AWAY, COVER, Ship};
use crate::rules::shot::Capsule;

fn volleys(events: &[Event]) -> usize {
    events.iter().filter(|event| matches!(event, Event::Volley { .. })).count()
}

#[test]
fn by_keys_it_goes_420_units_a_second_and_no_faster_aslant() {
    let mut game = quiet(1);
    steps(&mut game, to(20, 460), 60);
    steps(&mut game, keys(1, 0), 60);
    let from = game.ship.place;
    steps(&mut game, keys(1, 0), STEPS / 2);
    assert_eq!(game.ship.place - from, Place::units(210, 0));

    steps(&mut game, to(20, 460), 60);
    steps(&mut game, keys(1, 1), 60);
    let before = game.ship.place;
    game.step(keys(1, 1)).for_each(drop);
    let gone = (game.ship.place - before).length();
    assert!((446..=448).contains(&gone), "{gone} 256ths of a unit in a step");
}

#[test]
fn a_short_press_makes_a_short_way_and_a_fine_move_is_slower() {
    let mut game = quiet(1);
    steps(&mut game, to(100, 580), 60);
    steps(&mut game, keys(1, 0), 10);
    let gone = game.ship.place.x - 100 * Place::UNIT;
    assert!((2 * Place::UNIT..6 * Place::UNIT).contains(&gone), "{gone} in a 24th of a second");

    let slow = Input { steer: Steer::Keys { x: 1, y: 0, slow: true }, ..REST };
    steps(&mut game, slow, 60);
    let from = game.ship.place.x;
    steps(&mut game, slow, STEPS / 4);
    let gone = (game.ship.place.x - from) / Place::UNIT;
    assert_eq!(gone, 41, "two fifths of 420 units a second");
}

#[test]
fn it_follows_the_pointer_and_never_leaves_the_lowest_third() {
    let mut game = quiet(1);
    steps(&mut game, to(300, 500), 20);
    assert_eq!(game.ship.place, Place::units(300, 500));
    for (x, y) in [(-900, -900), (900, 900), (240, 0), (0, 560), (480, 640)] {
        steps(&mut game, to(x, y), 60);
        let place = game.ship.place;
        assert!((Ship::FROM.x..=Ship::TO.x).contains(&place.x), "{place:?}");
        assert!((Ship::FROM.y..=Ship::TO.y).contains(&place.y), "{place:?}");
    }
    const { assert!(Ship::FROM.y >= crate::rules::HEIGHT * 2 / 3) };
}

#[test]
fn help_slows_the_game_down_and_not_the_ship() {
    let mut game = quiet(1);
    game.set_help(Help { speed: 60, ..Help::default() });
    assert_eq!(game.steps_a_second(), 144);
    steps(&mut game, to(20, 580), 60);
    steps(&mut game, keys(1, 0), 60);
    let from = game.ship.place.x;
    let second = game.steps_a_second();
    steps(&mut game, keys(1, 0), second / 2);
    let gone = (game.ship.place.x - from) / Place::UNIT;
    assert!((209..=210).contains(&gone), "{gone} units in half a second");
}

#[test]
fn held_fire_sends_two_volleys_into_the_air_and_a_third_once_one_is_gone() {
    let mut game = quiet(1);
    steps(&mut game, to(240, 612), 30);
    assert_eq!(volleys(&steps(&mut game, FIRE, 36)), 1);
    assert_eq!(volleys(&steps(&mut game, FIRE, 1)), 1, "0.15 seconds after the first");
    // 588 units and the edge take a bolt 200 steps.
    assert_eq!(volleys(&steps(&mut game, FIRE, 160)), 0);
    assert_eq!(volleys(&steps(&mut game, FIRE, 45)), 2);
    assert!(volleys(&steps(&mut game, REST, 400)) == 0 && game.bolts.is_empty());
}

#[test]
fn rapid_sends_four_volleys_sooner_after_each_other() {
    let mut game = quiet(1);
    game.powers.take(Power::Rapid);
    assert_eq!(volleys(&steps(&mut game, FIRE, 100)), 4);
    let over = steps(&mut game, REST, 20 * STEPS - 100);
    assert!(over.contains(&Event::RanOut(Power::Rapid)), "after 20 seconds");
}

#[test]
fn a_twin_fires_two_bolts_and_a_fan_three_and_each_takes_the_others_place() {
    let mut game = quiet(1);
    game.powers.take(Power::Twin);
    assert_eq!(steps(&mut game, FIRE, 1), [Event::Volley { bolts: 2 }]);
    let xs: Vec<i32> = game.bolts.iter().map(|bolt| bolt.place.x / Place::UNIT).collect();
    assert_eq!(xs, [230, 250]);
    steps(&mut game, REST, 300);
    game.powers.take(Power::Fan);
    assert_eq!(steps(&mut game, FIRE, 1), [Event::Volley { bolts: 3 }]);
    let sides: Vec<i32> = game.bolts.iter().map(|bolt| bolt.by.x.signum()).collect();
    assert_eq!(sides, [0, -1, 1]);
    let over = steps(&mut game, REST, 15 * STEPS);
    assert_eq!(over, [Event::RanOut(Power::Fan)], "15 seconds, and no Twin after it");
}

#[test]
fn no_bolt_goes_through_a_drone_wherever_it_hangs() {
    for up in 0..2 * BOLT / 8 {
        let mut game = quiet(1);
        let number = hang(&mut game, Kind::Dart, 252, 200);
        game.drones[number].place.y += up * 8;
        game.drones[number].before = game.drones[number].place;
        let mut events = Vec::new();
        game.fire(FIRE, &mut events);
        while !game.bolts.is_empty() {
            game.bolts_go(&mut events);
        }
        let downs = events.iter().filter(|event| matches!(event, Event::Down { .. })).count();
        assert_eq!((downs, game.volleys_hit), (1, 1), "{up} eighths lower");
    }
}

#[test]
fn a_lost_ship_clears_the_shots_and_is_back_after_a_second_and_a_half_under_cover() {
    let mut game = quiet(1);
    game.meter = 21;
    game.powers.take(Power::Twin);
    game.shots = vec![shot(240, 570), shot(20, 100), shot(460, 300)];
    let events = steps(&mut game, REST, 20);
    let place = game.ship.place;
    assert_eq!(events, [Event::LostShip { place, left: 2 }]);
    assert!(game.shots.is_empty() && game.powers.twin == 0);
    assert_eq!(game.meter, 10, "half the meter stays");
    assert_eq!(game.seen().ship, None);

    let mut away = 1;
    while !game.step(FIRE).any(|event| event == Event::ShipBack) {
        away += 1;
    }
    assert!((i32::from(AWAY) - 20..=i32::from(AWAY)).contains(&away), "{away} steps");
    let mut covered = 0;
    while game.ship.cover > 1 {
        game.shots = vec![shot(240, 578)];
        assert!(steps(&mut game, REST, 1).is_empty(), "nothing hits it, nor is it a near miss");
        covered += 1;
    }
    assert_eq!(covered, COVER - 1, "up to the last step of it");
    game.shots = vec![shot(240, 578)];
    assert!(matches!(steps(&mut game, REST, 1)[..], [Event::LostShip { left: 1, .. }]));
}

#[test]
fn the_game_ends_with_the_last_ship() {
    let mut game = quiet(1);
    game.ships = 1;
    game.shots = vec![shot(240, 578)];
    let events = steps(&mut game, REST, 1);
    assert!(matches!(events[..], [Event::LostShip { left: 0, .. }, Event::Ended(Ending::Lost)]));
    assert_eq!(game.status(), Status::Over(Ending::Lost));
    let over = game.clone();
    assert!(steps(&mut game, FIRE, 100).is_empty());
    assert_eq!(game, over, "nothing happens any more");
}

#[test]
fn a_drone_that_touches_the_core_takes_the_ship() {
    for (aside, lost) in [(12, true), (13, false)] {
        let mut game = quiet(1);
        hang(&mut game, Kind::Dart, 240 + aside, 580);
        let mut events = Vec::new();
        game.meet_drones(&mut events);
        assert_eq!(!events.is_empty(), lost, "{aside} units aside");
    }
}

#[test]
fn a_shield_takes_one_hit() {
    let mut game = quiet(1);
    game.powers.take(Power::Shield);
    assert!(game.seen().ship.is_some_and(|ship| ship.shield));
    game.shots = vec![shot(240, 578), shot(244, 570)];
    let place = game.ship.place;
    assert_eq!(steps(&mut game, REST, 1), [Event::ShieldBroke { place }]);
    assert!(game.shots.is_empty(), "what is near goes with it");
    assert_eq!((game.ships, game.ship.cover), (3, 120));
}

#[test]
fn capsules_fall_and_bring_what_they_show_and_50_points() {
    let powers = [Power::Twin, Power::Fan, Power::Rapid, Power::Shield, Power::Life];
    for power in powers {
        let mut game = quiet(1);
        let place = Place::units(250, 500);
        game.capsules.push(Capsule { power, before: place, place });
        let events = steps(&mut game, REST, STEPS);
        assert!(matches!(events[0], Event::Caught { points: 50, .. }), "{power:?}: {events:?}");
        assert_eq!(game.score, 50);
        let seen = game.seen();
        match power {
            Power::Shield => assert!(seen.ship.is_some_and(|ship| ship.shield)),
            Power::Life => assert_eq!((seen.ships, &events[1]), (4, &Event::WonShip { ships: 4 })),
            _ => assert!(seen.powers.iter().any(|seen| seen.power == power)),
        }
    }
    let mut game = quiet(1);
    let place = Place::units(100, 500);
    game.capsules.push(Capsule { power: Power::Life, before: place, place });
    assert!(steps(&mut game, REST, 2 * STEPS).is_empty() && game.capsules.is_empty(), "missed");
}

#[test]
fn ships_come_at_15_000_and_every_40_000_points_and_five_are_the_most() {
    let mut game = quiet(1);
    let mut won = Vec::new();
    for _ in 0..200 {
        let mut events = Vec::new();
        game.earn(1_000, &mut events);
        if !events.is_empty() {
            won.push((game.score, events[0].clone()));
        }
    }
    let ship = |ships| Event::WonShip { ships };
    assert_eq!(won, [(15_000, ship(4)), (55_000, ship(5))]);
    game.ships = 4;
    game.earn(20_000, &mut won.into_iter().map(|(_, event)| event).collect());
    assert_eq!((game.score, game.ships), (220_000, 5), "at 215,000 again");
}

#[test]
fn help_gives_up_to_nine_ships_and_marks_the_game() {
    let help = Help { ships: 200, speed: 3, ..Help::default() };
    let game = Game::new(one(1, Speed::Normal), help, 0).expect("a stage");
    assert_eq!((game.help().ships, game.help().speed, game.seen().ships), (9, 60, 9));
    assert!(game.seen().helped);

    let mut game = quiet(1);
    game.ships = 5;
    game.set_help(Help { ships: 4, ..Help::default() });
    assert_eq!(game.ships, 5, "never more than there can be");
    game.set_help(Help { ships: 9, ..Help::default() });
    assert_eq!(game.ships, 9);
    game.set_help(Help::default());
    assert_eq!((game.ships, game.seen().helped), (3, true), "the mark stays");
}

#[test]
fn with_help_it_fires_by_itself_when_something_is_ahead() {
    let mut game = quiet(1);
    game.set_help(Help { fire_by_itself: true, ..Help::default() });
    assert_eq!(volleys(&steps(&mut game, REST, 60)), 0);
    hang(&mut game, Kind::Dart, 270, 100);
    let mut events = Vec::new();
    game.fire(REST, &mut events);
    assert_eq!(volleys(&events), 1);
}

#[test]
fn with_help_nothing_hits_the_ship() {
    let mut game = quiet(1);
    game.set_help(Help { nothing_hits: true, ..Help::default() });
    game.shots = vec![shot(240, 570)];
    assert!(steps(&mut game, REST, 60).is_empty(), "nor does it fill the meter");
    assert_eq!((game.ships, game.meter), (3, 0));
}
