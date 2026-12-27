// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Walls one after another: the journey, one level alone, a wall of one's
//! own.

use super::*;

/// Leaves a single brick of clay and breaks it.
fn clear(game: &mut Game) -> Vec<Event> {
    game.bricks = Bricks::of(&wall(&["c..............."]));
    throw(game, (25, 80), 0, true);
    wait_for(game, |event| matches!(event, Event::Cleared { .. }))
}

fn journey(level: u8) -> Game {
    let choice = Choice::Journey { level, speed: Speed::Normal };
    Game::new(choice, Help::default(), 1).expect("a level")
}

#[test]
fn a_cleared_level_brings_its_points_and_the_next_one() {
    let mut game = journey(8);
    game.lives = 4;
    give(&mut game, Power::Wide);
    game.touches = 20;
    let before = game.score;
    let events = clear(&mut game);
    assert_eq!(events.last(), Some(&Event::Cleared { points: 800 + 4 * 50 }));
    assert_eq!(game.status(), Status::Cleared);
    assert_eq!(game.seen().score_here, game.score);
    assert!(game.score >= before + 1010);
    let score = game.score;
    let _ = game.step(Input { send: true, right: true, ..Input::default() });
    assert_eq!(game.status(), Status::Cleared, "it waits");
    assert!(game.go_on());
    let seen = game.seen();
    assert_eq!((seen.level, seen.name.as_str()), (Some(9), "Row Houses"));
    assert_eq!((seen.score, seen.score_here, seen.lives), (score, 0, 4));
    assert_eq!((seen.status, seen.balls.len()), (Status::Waiting, 1));
    assert_eq!((seen.powers.len(), seen.capsules.len(), seen.largest_fall), (0, 0, 0));
    assert_eq!(game.length(), level(1).length(), "as slow as at first");
    assert!(!game.go_on(), "only from a cleared level");
}

#[test]
fn the_journey_ends_with_the_last_level() {
    let mut game = journey(24);
    let events = clear(&mut game);
    assert_eq!(events.last(), Some(&Event::Ended(Ending::JourneyDone)));
    assert!(events.contains(&Event::Cleared { points: 2400 + 150 }));
    assert_eq!(game.status(), Status::Over(Ending::JourneyDone));
    assert!(!game.go_on());
}

#[test]
fn one_level_alone_ends_when_it_is_cleared() {
    let mut game = level(3);
    let events = clear(&mut game);
    assert_eq!(events.last(), Some(&Event::Ended(Ending::WallCleared)));
    assert!(events.contains(&Event::Cleared { points: 300 + 150 }));
}

#[test]
fn a_wall_of_one_s_own_has_no_number() {
    let mut game = game(&[".......c........"]);
    assert_eq!((game.seen().level, game.seen().place), (None, Place::Summit));
    let events = clear(&mut game);
    assert!(events.contains(&Event::Cleared { points: 100 + 150 }));
}

#[test]
fn what_can_t_be_played_is_refused() {
    let refused = |choice| Game::new(choice, Help::default(), 1).err();
    for number in [0, 25, 255] {
        let speed = Speed::Normal;
        assert_eq!(refused(Choice::Level { number, speed }), Some(Refused::NoSuchLevel));
        let choice = Choice::Journey { level: number, speed };
        assert_eq!(refused(choice), Some(Refused::NoSuchLevel));
    }
    let loose = wall(&["................", "....c..........."]);
    assert!(!faults(&loose).is_empty());
    let choice = Choice::Wall { wall: Box::new(loose), speed: Speed::Normal };
    assert_eq!(refused(choice), Some(Refused::Faulty));
}
