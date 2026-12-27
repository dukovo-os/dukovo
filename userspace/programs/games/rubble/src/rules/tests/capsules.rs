// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Capsules and the powers in them, points and lives.

use super::*;
use crate::rules::capsule::is_in;

/// A game whose ball flies out of everybody's way for a while.
fn quiet() -> Game {
    let mut game = game(&["................", "c.............cc"]);
    throw(&mut game, (400, 540), 0, true);
    game
}

/// Whether a power is on, with the milliseconds it has left.
fn left(game: &Game, power: Power) -> Option<u32> {
    game.seen().powers.iter().find(|lasts| lasts.power == power).map(|lasts| lasts.left_ms)
}

#[test]
fn materials_have_capsules_as_often_as_they_should() {
    let mut random = Random::from_seed(31);
    let mut of_10_000 = |material| (0..10_000).filter(|_| is_in(material, &mut random)).count();
    assert_eq!(of_10_000(Material::MossyStone), 10_000);
    assert_eq!(of_10_000(Material::Iron), 0);
    assert!((2300..2700).contains(&of_10_000(Material::Sandstone)));
    for material in [Material::Clay, Material::Stone, Material::Glass] {
        assert!((900..1100).contains(&of_10_000(material)), "{material:?}");
    }
}

#[test]
fn life_is_drawn_seldom_and_never_with_all_lives() {
    let mut random = Random::from_seed(32);
    let drawn: Vec<Power> = (0..13_000).map(|_| Power::draw(&mut random, true)).collect();
    let count = |wanted: Power| drawn.iter().filter(|&&power| power == wanted).count();
    assert!((900..1100).contains(&count(Power::Life)));
    for power in [Power::Wide, Power::Easy, Power::Triple, Power::Catch] {
        assert!((2850..3150).contains(&count(power)), "{power:?}");
    }
    assert!((0..1000).all(|_| Power::draw(&mut random, false) != Power::Life));
}

#[test]
fn a_mossy_stone_drops_its_capsule_at_140_units_a_second() {
    let mut game = game(&[".......m.......c"]);
    game.bricks.hit(at(7, 0));
    throw(&mut game, (375, 70), 0, true);
    let events = wait_for(&mut game, |event| matches!(event, Event::CapsuleCame { .. }));
    assert!(events.iter().any(|event| matches!(event, Event::Broke { .. })));
    let from = game.capsules[0].at;
    assert_eq!(from, middle(at(7, 0)));
    game.paddle.at = 100 * UNIT;
    throw(&mut game, (700, 540), 0, true);
    wait(&mut game, STEPS);
    let way = game.capsules[0].at.y - from.y;
    assert!((way - 140 * UNIT).abs() < 200, "{way}");
    throw(&mut game, (700, 100), 0, false);
    game.capsules[0].at.y = 600 * UNIT;
    let events = wait(&mut game, STEPS / 4);
    assert!(events.iter().any(|event| matches!(event, Event::Missed { .. })));
    assert_eq!(game.score, 10);
}

#[test]
fn while_two_fall_a_hit_brick_has_none_unless_it_is_mossy() {
    let two = |letter: &str| {
        let mut drops = 0;
        for seed in 0..200 {
            let mut game = game(&[&format!(".......{letter}.......c")]);
            game.random = Random::from_seed(seed);
            let far = |number| {
                let at = point(100, 200);
                Capsule { number, power: Power::Easy, was: at, at }
            };
            game.capsules = vec![far(101), far(102)];
            game.bricks.hit(at(7, 0));
            throw(&mut game, (375, 70), 0, true);
            if game.bricks.at(at(7, 0)).is_some() {
                wait_for(&mut game, |event| matches!(event, Event::Broke { .. }));
                drops += game.waiting.len();
            }
            assert_eq!(game.capsules.len(), 2);
        }
        drops
    };
    assert_eq!(two("m"), 200);
    assert_eq!(two("t"), 0);
}

#[test]
fn a_capsule_brings_50_points_and_its_power() {
    let mut game = quiet();
    let events = give(&mut game, Power::Wide);
    assert!(matches!(events[0], Event::Caught { power: Power::Wide, points: 50, .. }));
    assert_eq!(game.score, 50);
    assert_eq!(left(&game, Power::Wide), Some(20_000));
    wait(&mut game, STEPS);
    assert_eq!(left(&game, Power::Wide), Some(19_000));
    give(&mut game, Power::Wide);
    assert_eq!(left(&game, Power::Wide), Some(20_000), "it starts over");
}

#[test]
fn easy_slows_the_balls_to_70_percent_for_15_seconds() {
    let mut game = quiet();
    let fast = game.length();
    give(&mut game, Power::Easy);
    assert!((game.length() - fast * 7 / 10).abs() <= 1);
    assert_eq!(left(&game, Power::Easy), Some(15_000));
    let mut events = Vec::new();
    for _ in 0..15 {
        throw(&mut game, (400, 540), 0, true);
        events.extend(wait(&mut game, STEPS));
    }
    assert_eq!(events, [Event::PowerOver(Power::Easy)]);
    assert_eq!(game.length(), fast);
}

#[test]
fn triple_makes_three_of_each_ball_and_nine_at_most() {
    let mut game = quiet();
    give(&mut game, Power::Triple);
    let ways: Vec<i32> = game.balls.iter().map(|ball| ball.way.aside()).collect();
    assert_eq!(ways, [0, -150, 150]);
    give(&mut game, Power::Triple);
    assert_eq!(game.balls.len(), 9);
    let mut numbers: Vec<u32> = game.balls.iter().map(|ball| ball.number).collect();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), 9, "each has a number of its own");
    give(&mut game, Power::Triple);
    assert_eq!(game.balls.len(), 9);
    game.balls.truncate(4);
    give(&mut game, Power::Triple);
    assert_eq!(game.balls.len(), 9, "the first two become three, the third two");
}

#[test]
fn triple_lays_three_beside_each_other_when_the_ball_rests() {
    let mut game = level(1);
    give(&mut game, Power::Triple);
    wait(&mut game, 1);
    let places: Vec<i32> = game.balls.iter().map(|ball| ball.at.x / UNIT).collect();
    assert_eq!(places, [400, 384, 416]);
    assert_eq!(game.status(), Status::Waiting);
    let events = game.step(Input { send: true, ..Input::default() });
    assert_eq!(events.count(), 3);
    let ways: Vec<i32> = game.balls.iter().map(|ball| ball.way.aside()).collect();
    assert_eq!(ways, [150, -192, 192]);
}

#[test]
fn catch_holds_a_ball_where_it_touched_the_paddle_and_lets_it_go_at_the_end() {
    let mut game = quiet();
    give(&mut game, Power::Catch);
    throw(&mut game, (420, 546), 300, false);
    let events = wait_for(&mut game, |event| matches!(event, Event::Held { .. }));
    assert_eq!(events, [Event::Held { ball: 1 }]);
    assert_eq!(game.status(), Status::Waiting);
    let aside = game.balls[0].at.x - game.paddle.at;
    for _ in 0..20 {
        let _ = game.step(Input { left: true, ..Input::default() });
    }
    assert_eq!(game.balls[0].at.x - game.paddle.at, aside, "it goes with the paddle");
    // The time of Catch goes by with another ball that flies.
    game.set_finds_last(false);
    game.balls.push(Ball { number: 2, ..game.balls[0] });
    game.balls.swap(0, 1);
    let mut events = Vec::new();
    for _ in 0..21 {
        throw(&mut game, (100, 540), 0, true);
        events.extend(wait(&mut game, STEPS));
    }
    assert_eq!(events, [Event::PowerOver(Power::Catch), Event::Sent { ball: 1 }]);
    assert_eq!(game.balls[1].way, Way::up(aside / (UNIT / 12)), "by its place on the paddle");
}

#[test]
fn a_held_ball_leaves_by_its_place_when_it_is_sent() {
    let mut game = quiet();
    give(&mut game, Power::Catch);
    throw(&mut game, (375, 547), 0, false);
    wait_for(&mut game, |event| matches!(event, Event::Held { .. }));
    let _ = game.step(Input { send: true, ..Input::default() });
    assert_eq!(game.balls[0].way, Way::up(-300));
    assert!(left(&game, Power::Catch).is_some(), "the next one is held too");
}

#[test]
fn losing_a_life_ends_what_lasts_and_the_wall_stays() {
    let mut game = quiet();
    for power in [Power::Wide, Power::Easy, Power::Catch] {
        give(&mut game, power);
    }
    assert_eq!(game.seen().powers.len(), 3);
    let bricks = game.bricks.clone();
    throw(&mut game, (100, 590), 0, false);
    let events = wait_for(&mut game, |event| matches!(event, Event::LostLife { .. }));
    assert!(matches!(events[..], [Event::BallLost { .. }, Event::LostLife { left: 2 }]));
    assert_eq!(game.seen().powers, []);
    assert_eq!(game.seen().paddle.width, 100 * UNIT);
    assert_eq!(game.bricks, bricks);
    assert_eq!(game.status(), Status::Waiting);
}

#[test]
fn a_life_is_lost_with_the_last_ball_and_the_game_with_the_last_life() {
    let mut game = quiet();
    give(&mut game, Power::Triple);
    game.balls[0].at = point(100, 607);
    game.balls[0].way = Way::up(0).off(false);
    let events = wait(&mut game, 1);
    assert!(matches!(events[..], [Event::BallLost { .. }]));
    assert_eq!((game.lives, game.balls.len()), (3, 2));
    for left in [2, 1, 0] {
        throw(&mut game, (100, 607), 0, false);
        game.balls.truncate(1);
        let events = wait(&mut game, 1);
        assert_eq!(events[1], Event::LostLife { left });
    }
    assert_eq!(game.status(), Status::Over(Ending::NoLives));
    assert_eq!(game.seen().balls, []);
    let before = game.clone();
    let _ = game.step(Input { send: true, right: true, ..Input::default() });
    assert_eq!(game, before, "nothing moves any more");
}

#[test]
fn a_life_comes_with_every_10_000_points_and_five_is_the_most() {
    let mut game = quiet();
    game.score = 9_960;
    let events = give(&mut game, Power::Easy);
    assert_eq!(events[1], Event::WonLife { lives: 4 });
    let events = give(&mut game, Power::Life);
    assert_eq!(events[1], Event::WonLife { lives: 5 });
    let events = give(&mut game, Power::Life);
    assert_eq!((events.len(), game.lives), (1, 5));
    game.score = 19_999;
    give(&mut game, Power::Easy);
    assert_eq!(game.lives, 5);
}

#[test]
fn help_gives_up_to_nine_lives_and_a_slower_ball_and_leaves_its_mark() {
    let choice = Choice::Level { number: 1, speed: Speed::Normal };
    let help = Help { lives: 9, speed: 60, ..Help::default() };
    let mut game = Game::new(choice.clone(), help, 1).expect("a level");
    assert_eq!((game.lives, game.seen().helped), (9, true));
    assert_eq!(game.length(), level(1).length() * 60 / 100);
    game.set_help(Help { lives: 5, ..Help::default() });
    assert_eq!((game.lives, game.seen().helped), (5, true));
    let wild = Help { lives: 200, speed: 1, ..Help::default() };
    let game = Game::new(choice, wild, 1).expect("a level");
    assert_eq!((game.lives, game.help.speed), (9, 60));
    let mut game = level(1);
    assert!(!game.seen().helped);
    game.mark_helped();
    assert!(game.seen().helped);
}

#[test]
fn a_power_waits_while_every_ball_lies_on_the_paddle() {
    let mut game = quiet();
    for power in [Power::Wide, Power::Catch] {
        give(&mut game, power);
    }
    throw(&mut game, (420, 546), 300, false);
    wait_for(&mut game, |event| matches!(event, Event::Held { .. }));
    let before = left(&game, Power::Catch);
    for _ in 0..30 * STEPS {
        let _ = game.step(Input { left: true, ..Input::default() });
    }
    assert_eq!((left(&game, Power::Catch), game.status()), (before, Status::Waiting));
    let _ = game.step(Input { send: true, ..Input::default() });
    wait(&mut game, STEPS / 2);
    assert!(left(&game, Power::Catch) < before, "it goes on with the ball");
}

#[test]
fn no_two_of_nine_balls_lie_in_one_place() {
    for (at, aside) in [(400, -50), (400, 0), (400, 13), (400, 50), (50, -50), (750, 44)] {
        let mut game = quiet();
        give(&mut game, Power::Catch);
        game.paddle.at = at * UNIT;
        game.balls[0].rest = Some(Rest::Held(aside * UNIT));
        for most in [3, 9] {
            give(&mut game, Power::Triple);
            wait(&mut game, 1);
            let mut places: Vec<i32> = game.balls.iter().map(|ball| ball.at.x / UNIT).collect();
            places.sort_unstable();
            places.dedup();
            assert_eq!(places.len(), most, "{at} {aside}: {places:?}");
        }
    }
}

#[test]
fn no_two_of_nine_balls_fly_as_one() {
    // The flattest way, and two capsules in one step.
    for aside in [-700, 0, 650, 700] {
        let mut game = quiet();
        throw(&mut game, (400, 300), aside, true);
        let on = Point { x: game.paddle.at, y: ON_PADDLE };
        let triple = |number| Capsule { number, power: Power::Triple, was: on, at: on };
        game.capsules = vec![triple(1000), triple(1001)];
        wait(&mut game, STEPS / 10);
        assert_eq!(game.balls.len(), 9);
        for (index, ball) in game.balls.iter().enumerate() {
            assert!(game.balls[..index].iter().all(|other| other.at != ball.at), "{aside}");
        }
    }
}
