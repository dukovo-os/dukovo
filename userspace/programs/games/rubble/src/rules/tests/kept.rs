// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game that is kept and read back, and edits that make it none.

use serde_json::{Value, json};

use super::player::Player;
use super::*;

/// A game with something of everything in it.
fn busy() -> Game {
    for seed in 0..100 {
        let choice = Choice::Journey { level: 5, speed: Speed::Fast };
        let mut game = Game::new(choice, Help::default(), seed).expect("a level");
        let mut player = Player::new(seed, 0);
        for _ in 0..60 * STEPS {
            let input = player.plays(&game);
            let _ = game.step(input);
            if game.falls.len() == 1 && game.balls.len() > 1 && !game.capsules.is_empty() {
                return game;
            }
        }
    }
    panic!("no such moment");
}

#[test]
fn a_kept_game_reads_back_whole_and_small() {
    let game = busy();
    let kept = serde_json::to_string(&game).expect("kept");
    assert!(kept.len() < 8 * 1024, "{}", kept.len());
    assert_eq!(serde_json::from_str::<Game>(&kept).expect("read back"), game);
}

#[test]
fn a_game_that_came_to_its_end_with_every_power_on_is_kept_too() {
    let read = |game: &Game| {
        let kept = serde_json::to_string(game).expect("kept");
        serde_json::from_str::<Game>(&kept).expect("read back")
    };
    let powers = [Power::Wide, Power::Easy, Power::Catch];
    let mut game = game(&[".......c........"]);
    for power in powers {
        give(&mut game, power);
    }
    let mut lost = game.clone();
    throw(&mut game, (375, 80), 0, true);
    wait_for(&mut game, |event| matches!(event, Event::Ended(Ending::WallCleared)));
    assert_eq!(read(&game), game);
    lost.lives = 1;
    throw(&mut lost, (700, 590), 0, false);
    wait_for(&mut lost, |event| matches!(event, Event::Ended(Ending::NoLives)));
    assert_eq!(read(&lost), lost);
    assert_eq!((game.seen().powers, lost.seen().powers), (vec![], vec![]));
}

#[test]
fn what_can_t_be_a_game_is_refused() {
    let game = busy();
    let kept = serde_json::to_value(&game).expect("kept");
    let edited = |path: &str, value: Value| {
        let mut kept = kept.clone();
        *kept.pointer_mut(path).unwrap_or_else(|| panic!("no {path}")) = value;
        serde_json::from_value::<Game>(kept).is_ok()
    };
    assert!(edited("/score", json!(game.score + 1)), "a score can be anything");
    let ball = kept.pointer("/balls/0").expect("a ball").clone();
    let bricks = kept["bricks"].as_str().expect("letters").to_owned();
    // A brick in the empty first row, one of another kind, one too many.
    let floating = format!("c{}", &bricks[1..]);
    let edits = [
        ("/bricks", json!(floating)),
        ("/bricks", json!(bricks.replace('c', "i"))),
        ("/bricks", json!(bricks.replace('c', "C"))),
        ("/bricks", json!(format!("{bricks}."))),
        ("/bricks", json!(".".repeat(CELLS))),
        ("/wall", json!("rubble 1\nname: A\nplace: Quarry\n\n")),
        ("/level", json!(0)),
        ("/level", json!(25)),
        ("/balls", json!([])),
        ("/balls", json!(vec![ball; 10])),
        ("/balls/0/at/x", json!(0)),
        ("/balls/0/at/y", json!(i32::MAX)),
        ("/balls/0/way/aside", json!(701)),
        ("/paddle/at", json!(-1)),
        ("/paddle/speed", json!(i32::MAX)),
        ("/paddle/helped", json!(true)),
        ("/paddle/wide", json!(!game.paddle.wide)),
        ("/capsules/0/at/x", json!(-5)),
        ("/capsules/0/at/y", json!(i32::MIN)),
        ("/falls/0/bricks", json!([])),
        ("/falls/0/bricks/0/0/row", json!(14)),
        ("/falls/0/bricks/0/1", json!("i")),
        ("/falls/0/down", json!(-1)),
        ("/falls/0/speed", json!(i32::MAX)),
        ("/lasting/easy", json!(15 * STEPS + 1)),
        ("/lives", json!(0)),
        ("/lives", json!(6)),
        ("/stage", json!("Cleared")),
        ("/stage", json!({ "Over": "NoLives" })),
        ("/score_before", json!(game.score + 1)),
        ("/help/speed", json!(10)),
        ("/help/speed", json!(60)),
        ("/random", json!("0")),
    ];
    for (path, value) in edits {
        assert!(!edited(path, value.clone()), "{path} = {value}");
    }
}

#[test]
fn a_wall_that_is_cleared_as_another_ball_falls_is_kept() {
    let mut game = game(&[".......c........"]);
    let choice = Choice::Journey { level: 1, speed: Speed::Normal };
    let journey = Game::new(choice, Help::default(), 1).expect("a level");
    (game.choice, game.level) = (journey.choice, 1);
    throw(&mut game, (375, 80), 0, true);
    let hits = game.balls[0];
    throw(&mut game, (700, 590), 0, false);
    let falls = Ball { number: 2, ..game.balls[0] };
    // The one that falls leaves the field in the step in which the other
    // hits the last brick.
    for ahead in 0..100 {
        let mut game = game.clone();
        let mut falls = falls;
        falls.at.y += ahead * UNIT / 4;
        game.balls = vec![falls, hits];
        wait_for(&mut game, |event| matches!(event, Event::Cleared { .. }));
        let kept = serde_json::to_string(&game).expect("kept");
        assert_eq!(serde_json::from_str::<Game>(&kept).ok(), Some(game), "{ahead}");
    }
}
