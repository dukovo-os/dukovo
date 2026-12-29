// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Turning, ways and what meets, in whole numbers.

use crate::rules::Kind;
use crate::rules::drone::{Drone, Flight};
use crate::rules::place::{Place, Turn, meet};
use crate::rules::shot::{WIDEST_AIM, aim};
use crate::rules::way::Way;
use crate::stages;

/// Many turns at even distances, none of them a round number.
fn turns() -> impl Iterator<Item = Turn> {
    (0..40_000u32).map(|number| Turn(number.wrapping_mul(107_374)))
}

/// The ways by which all drones of all stages come, and those by which
/// drones dive from everywhere. A Prism looks the same all round, and stands
/// where its way bends.
fn ways() -> Vec<Way> {
    let mut ways = Vec::new();
    let mut random = dukui::Random::from_seed(5);
    for (at, kind) in [Kind::Dart, Kind::Kite, Kind::Seed].repeat(120).iter().enumerate() {
        let mut drone = Drone::of_seat(*kind, 0, Flight::InPlace { leaves: None });
        let at = at as i32;
        drone.place = Place::units(20 + at * 37 % 440, 30 + at * 53 % 330);
        drone.dive(Place::units(16 + at * 71 % 448, 444 + at * 29 % 168), &mut random);
        let Flight::Dives { way, .. } = drone.flight else { panic!("it dives") };
        ways.push(way);
    }
    for number in 1..=stages::COUNT {
        let stage = stages::stage(number).expect("a stage");
        for wave in &stage.waves {
            for (at, &seat) in wave.seats.iter().enumerate() {
                ways.push(wave.way(at, stage.seats[usize::from(seat)].place));
            }
        }
    }
    ways
}

#[test]
fn a_sine_is_right_to_the_last_of_its_14_bits() {
    for turn in turns() {
        let angle = f64::from(turn.0) / f64::from(u32::MAX) * std::f64::consts::TAU;
        let off = f64::from(turn.sine()) - angle.sin() * f64::from(Turn::ONE);
        assert!(off.abs() < 1.6, "{turn:?} is {off} off");
        assert_eq!(turn.sine(), -(-turn).sine());
    }
    let quarters = [0, 90, 180, 270].map(|degrees| Turn::degrees(degrees).sine());
    assert_eq!(quarters, [0, Turn::ONE, 0, -Turn::ONE]);
}

#[test]
fn what_is_turned_keeps_its_length() {
    let way = Place::units(300, -400);
    for turn in turns() {
        let turned = way.turned(turn);
        assert!((turned.length() - way.length()).abs() <= 24, "{turn:?}: {turned:?}");
    }
    assert_eq!(Turn::degrees(90).way(Place::UNIT), Place::units(1, 0), "it grows to the right");
}

#[test]
fn every_way_is_flown_at_an_even_speed_to_its_end() {
    let speed = 448;
    let (mut uneven, mut steps) = (0, 0);
    for mut way in ways() {
        assert!(way.to_end() > 0);
        let mut last = way.place();
        for step in 0.. {
            way.go(speed);
            if way.is_over() {
                break;
            }
            let gone = (way.place() - last).length();
            // The last stretch may be so short that it lands softly.
            let is_even = (speed * 7 / 10..=speed * 5 / 4).contains(&gone);
            assert!(is_even || way.to_end() < 16 * Place::UNIT, "{gone} in a step");
            uneven += u32::from((gone - speed).abs() > speed / 20);
            steps += 1;
            last = way.place();
            assert!(step < 2_000, "the way comes to its end");
        }
        assert_eq!(way.to_end(), 0);
    }
    assert!(uneven * 100 < steps, "{uneven} of {steps} steps are more than a twentieth off");
}

#[test]
fn no_way_turns_on_the_spot() {
    // Nine degrees in a step are a bend of 11 units.
    let sharpest = i64::from(Turn::degrees(9).cosine());
    for mut way in ways() {
        let mut places = vec![way.place()];
        // Close to its seat a drone turns back to how it hangs there.
        while way.to_end() > 60 * Place::UNIT {
            way.go(448);
            places.push(way.place());
        }
        for three in places.windows(3) {
            let (one, two) = (three[1] - three[0], three[2] - three[1]);
            let along = i64::from(one.x) * i64::from(two.x) + i64::from(one.y) * i64::from(two.y);
            let straight = i64::from(one.length()) * i64::from(two.length());
            assert!(along * i64::from(Turn::ONE) >= straight * sharpest, "{three:?}");
        }
    }
}

#[test]
fn what_crosses_within_a_step_meets_however_fast_it_is() {
    let still = |place: Place| (place, place);
    let through = (Place::units(0, -500), Place::units(0, 500));
    assert!(meet(through, still(Place::units(9, 0)), 10 * Place::UNIT));
    assert!(!meet(through, still(Place::units(11, 0)), 10 * Place::UNIT));
    // The way ends 11 units before it.
    let short = (Place::units(0, -500), Place::units(0, -11));
    assert!(!meet(short, still(Place::units(0, 0)), 10 * Place::UNIT));
    // Two that go side by side never meet, and two that change places do.
    let beside = (Place::units(20, -500), Place::units(20, 500));
    assert!(!meet(through, beside, 10 * Place::UNIT));
    assert!(meet(through, (through.1, through.0), 1));
}

#[test]
fn nothing_is_aimed_farther_than_35_degrees_from_straight_down() {
    let ship = Place::units(240, 580);
    for x in 0..=48 {
        for y in 0..=60 {
            let from = Place::units(x * 10, y * 10);
            let way = aim(from, ship, WIDEST_AIM);
            let (sine, cosine) =
                (Turn::degrees(WIDEST_AIM).sine(), Turn::degrees(WIDEST_AIM).cosine());
            assert!(way.y > 0, "down from {from:?}");
            // A ten-thousandth of a way may be lost to whole numbers.
            let (across, down) = (i64::from(way.x.abs() - 40), i64::from(way.y));
            assert!(across * i64::from(cosine) <= down * i64::from(sine), "from {from:?}");
        }
    }
    let over = Place::units(240, 100);
    assert_eq!(aim(over, ship, WIDEST_AIM), ship - over, "at the ship where that is not far");
}
