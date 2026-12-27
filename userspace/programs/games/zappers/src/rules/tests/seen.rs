// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is seen of a game: enough to draw every frame between two steps.

use super::games::Whims;
use super::*;
use crate::rules::seen::{Moving, Seen};
use crate::rules::shot::WARNING;
use crate::stages;

/// Everything that is seen to move and can be told from the others.
fn moving(seen: &Seen) -> Vec<(String, Moving)> {
    let mut all: Vec<(String, Moving)> = Vec::new();
    all.extend(seen.ship.map(|ship| ("ship".into(), ship.at)));
    for drone in &seen.drones {
        all.extend(drone.star.map(|star| (format!("star {star}"), drone.at)));
    }
    if let Some(boss) = &seen.boss {
        all.push(("boss".into(), boss.at));
        all.extend(boss.parts.iter().map(|part| (format!("{:?}", part.part), part.at)));
    }
    all
}

#[test]
fn each_step_begins_where_the_one_before_ended() {
    for stage in 1..=stages::COUNT {
        let mut game = Game::new(one(stage, Speed::Fast), Help::default(), 2).expect("a stage");
        let mut whims = Whims::new(stage.into());
        let mut last = game.seen();
        for _ in 0..20 * STEPS {
            game.step(whims.next()).for_each(drop);
            let seen = game.seen();
            let before = moving(&last);
            for (name, now) in moving(&seen) {
                let Some((_, then)) = before.iter().find(|(other, _)| *other == name) else {
                    // It came with this step, and stands still in it.
                    continue;
                };
                // One that left at the foot is over the top, and a frame
                // must not draw it on its way there.
                let anew = now.before == now.place;
                assert!(now.before == then.place || anew, "stage {stage}, {name}: {now:?}");
            }
            for shot in &seen.shots {
                let known = last.shots.iter().any(|then| then.place == shot.before);
                assert!(known || last.shots.len() <= seen.shots.len(), "stage {stage}: {shot:?}");
            }
            last = seen;
            if matches!(last.status, Status::Over(_)) {
                break;
            }
        }
    }
}

#[test]
fn a_drone_hangs_with_its_point_down_and_flies_with_it_ahead() {
    let mut game = begun(1, Speed::Normal);
    game.set_help(Help { nothing_hits: true, ..Help::default() });
    let (mut hangs, mut dives) = (0, 0);
    for _ in 0..20 * STEPS {
        steps(&mut game, REST, 1);
        for (drone, seen) in game.drones.iter().filter(|d| d.is_there()).zip(game.seen().drones) {
            match &drone.flight {
                Flight::InPlace { .. } => {
                    assert_eq!((seen.turned, seen.dives), (0, false));
                    hangs += 1;
                }
                Flight::Dives { way, .. } if way.to_start() > 60 * Place::UNIT => {
                    assert_eq!((seen.turned, seen.dives), (255, true));
                    dives += 1;
                }
                _ => {}
            }
        }
    }
    assert!(hangs > 0 && dives > 0);
}

#[test]
fn the_gap_of_a_thread_is_marked_for_half_a_second_where_it_then_falls() {
    let mut game = begun(10, Speed::Fast);
    game.set_help(Help { nothing_hits: true, ..Help::default() });
    let (mut marked, mut threads) = (Vec::new(), 0);
    while threads < 20 {
        let fell = steps(&mut game, REST, 1).into_iter().find_map(|event| match event {
            Event::Fired { place } if place.y == game.fight.as_ref()?.threads_from() => Some(place),
            _ => None,
        });
        if let Some(fell) = fell {
            // The mark is dark in the first of these steps.
            assert_eq!(marked.len(), usize::from(WARNING) - 1);
            assert!(marked.iter().all(|&place| place == fell));
            marked.clear();
            threads += 1;
        }
        let gap = game.seen().boss.expect("the boss").gap;
        marked.extend(gap.map(|gap| gap.place));
    }
}

#[test]
fn the_time_played_is_that_of_a_clock_however_slow_the_game_is() {
    for speed in [60, 75, 100] {
        let help = Help { speed, nothing_hits: true, ..Help::default() };
        let mut game = Game::new(one(1, Speed::Normal), help, 1).expect("a stage");
        let a_minute = 60 * game.steps_a_second();
        steps(&mut game, REST, a_minute);
        let off = game.seen().played_ms.abs_diff(60_000);
        assert!(off <= 20, "{off} ms in a minute");
    }
}

#[test]
fn a_power_is_seen_with_what_is_left_of_it() {
    let mut game = quiet(1);
    game.powers.take(Power::Fan);
    steps(&mut game, REST, 5 * STEPS);
    let seen = game.seen();
    let [fan] = seen.powers[..] else { panic!("{:?}", seen.powers) };
    assert_eq!((fan.power, u32::from(fan.left), u32::from(fan.of)), (Power::Fan, 2_400, 3_600));
}
