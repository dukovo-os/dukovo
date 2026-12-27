// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The paddle by the pointer and by the keys, and sending a ball.

use super::*;

/// Holds `input` for `steps`, and answers how many units the paddle went.
fn hold(game: &mut Game, input: Input, steps: u32) -> f64 {
    let from = game.paddle.at;
    for _ in 0..steps {
        let _ = game.step(input);
    }
    f64::from(game.paddle.at - from) / f64::from(UNIT)
}

const LEFT: Input = Input { left: true, right: false, slow: false, send: false, place: None };
const RIGHT: Input = Input { left: false, right: true, ..LEFT };

#[test]
fn the_paddle_stands_where_the_pointer_is_and_stays_in_the_field() {
    let mut game = level(1);
    for (place, stands) in [(200, 200), (700, 700), (0, 50), (800, 750), (30_000, 750)] {
        let _ = game.step(Input { place: Some(place * UNIT), ..Input::default() });
        assert_eq!(game.seen().paddle.at, stands * UNIT);
    }
    let _ = game.step(Input { place: Some(i32::MIN), ..Input::default() });
    assert_eq!((game.seen().paddle.at, game.seen().paddle.was), (50 * UNIT, 750 * UNIT));
    let _ = game.step(Input::default());
    assert_eq!(game.paddle.at, 50 * UNIT, "it stays there");
}

#[test]
fn the_keys_bring_the_paddle_to_900_units_a_second_in_an_eighth() {
    let mut game = level(1);
    hold(&mut game, LEFT, 90);
    let eighth = hold(&mut game, RIGHT, 30);
    assert!((eighth - 900.0 / 16.0).abs() < 2.0, "half of what it goes later: {eighth}");
    assert_eq!(hold(&mut game, RIGHT, 24), 90.0);
    assert_eq!(hold(&mut game, Input::default(), 1), 0.0, "it stops at once");
    let back = hold(&mut game, LEFT, 1);
    assert_eq!(back, -0.125, "from a stand");
    let both = Input { left: true, right: true, ..LEFT };
    assert_eq!(hold(&mut game, both, 9), 0.0);
}

#[test]
fn shift_makes_small_steps() {
    let mut game = level(1);
    let slow = Input { slow: true, ..RIGHT };
    hold(&mut game, slow, 30);
    assert_eq!(hold(&mut game, slow, 24), 18.0, "180 units a second");
    hold(&mut game, RIGHT, 30);
    assert_eq!(hold(&mut game, slow, 24), 18.0, "also from full speed");
}

#[test]
fn a_new_ball_waits_in_the_middle_until_it_is_sent() {
    let mut game = level(1);
    assert_eq!(game.status(), Status::Waiting);
    let _ = game.step(Input { place: Some(300 * UNIT), ..Input::default() });
    wait(&mut game, 500);
    assert_eq!((game.status(), game.played), (Status::Waiting, 0));
    assert_eq!(game.balls[0].at, Point { x: 300 * UNIT, y: ON_PADDLE });
    assert!(game.seen().balls[0].rests);
    let events: Vec<Event> = game.step(Input { send: true, ..Input::default() }).collect();
    assert_eq!(events, [Event::Sent { ball: 1 }]);
    assert_eq!(game.status(), Status::Playing);
    assert_eq!(game.balls[0].way, Way::up(-150), "to where the paddle came from the right");
    let events: Vec<Event> = game.step(Input { send: true, ..Input::default() }).collect();
    assert_eq!(events, [], "nothing lies there");
    let mut other = level(1);
    let _ = other.step(Input { send: true, ..Input::default() });
    assert_eq!(other.balls[0].way, Way::up(150));
}

#[test]
fn help_makes_the_paddle_wider_and_wide_wider_still() {
    let mut game = level(1);
    let width = |game: &Game| game.seen().paddle.width / UNIT;
    assert_eq!(width(&game), 100);
    give(&mut game, Power::Wide);
    assert_eq!(width(&game), 150);
    let _ = game.step(Input { place: Some(0), ..Input::default() });
    game.set_help(Help { wide_paddle: true, ..Help::default() });
    assert_eq!(width(&game), 225);
    assert_eq!(game.paddle.at, 225 * UNIT / 2, "it stays in the field");
    game.set_help(Help::default());
    assert_eq!(width(&game), 150);
    assert!(game.helped);
}

#[test]
fn no_ball_gets_through_the_paddle_at_any_speed() {
    let mut random = Random::from_seed(41);
    for round in 0..if cfg!(debug_assertions) { 500 } else { 20_000 } {
        let speed = [Speed::Relaxed, Speed::Normal, Speed::Fast][round % 3];
        let choice = Choice::Level { number: 1, speed };
        let mut game = Game::new(choice, Help::default(), 1).expect("a level");
        // From no touch to more than make the balls as fast as they get.
        game.touches = random.below(20);
        let way = Way::up(random.below(1401) as i32 - 700).off(false);
        let ball = &mut game.balls[0];
        ball.rest = None;
        ball.way = way;
        // Where it touches the paddle, and from there back up its way.
        let touches = Point {
            x: 400 * UNIT + random.below(115 * UNIT as u32) as i32 - 57 * UNIT,
            y: ON_PADDLE,
        };
        let back = way.off(false).off(true).go(random.below(20 * UNIT as u32) as i32);
        ball.at = Point { x: touches.x + back.0, y: touches.y + back.1 };
        let events = wait(&mut game, 60);
        let bounce = |event: &Event| matches!(event, Event::Bounced { off: Surface::Paddle, .. });
        assert!(events.iter().any(bounce), "{way:?} at {touches:?}: {events:?}");
        assert!(game.balls[0].at.y < ON_PADDLE, "{way:?} at {touches:?}");
    }
}
