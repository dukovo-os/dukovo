// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bricks that come loose, how they fall and what they bring.

use super::*;

/// A wall that hangs on the brick at column 7 of the top row, and hits that
/// brick from the left. It answers all that happened until the wall came
/// loose.
fn cut(rows: &[&str]) -> (Game, Vec<Event>) {
    let mut game = game(rows);
    throw(&mut game, (330, 40), 700, true);
    let events = wait_for(&mut game, |event| matches!(event, Event::Loose { .. }));
    (game, events)
}

fn loose(events: &[Event]) -> Option<(u32, u32)> {
    events.iter().find_map(|event| match event {
        Event::Loose { bricks, points, .. } => Some((*bricks, *points)),
        _ => None,
    })
}

#[test]
fn a_brick_that_breaks_brings_down_what_hung_on_it() {
    let (game, events) = cut(&[".......c.......c", ".......cc.......", "........c......."]);
    assert_eq!(loose(&events), Some((3, 60)));
    assert_eq!(game.score, 10 + 60);
    let seen = game.seen();
    assert_eq!(seen.falls.len(), 1);
    let cells: Vec<Cell> = seen.falls[0].bricks.iter().map(|(cell, _)| *cell).collect();
    assert_eq!(cells, [at(7, 1), at(8, 1), at(8, 2)]);
    assert_eq!(seen.left, 1, "what falls no longer counts");
    assert_eq!((seen.broken, seen.fallen, seen.largest_fall), (1, 3, 3));
}

#[test]
fn what_iron_a_side_or_another_brick_holds_stays() {
    let mut game = game(&["................", "ccc....i........", "..c....cc......."]);
    throw(&mut game, (60, 120), 0, true);
    let events = wait_for(&mut game, |event| matches!(event, Event::Broke { .. }));
    assert_eq!(loose(&events), Some((2, 40)), "{events:?}");
    let stand: Vec<Cell> = game.bricks.which(|_| true).iter().collect();
    assert_eq!(stand, [at(0, 1), at(7, 1), at(7, 2), at(8, 2)]);
}

#[test]
fn a_brick_brings_20_and_from_five_on_40_and_from_ten_on_60() {
    let hanging = |bricks: usize| {
        let row: String = (0..16).map(|c| if c < bricks { 'c' } else { '.' }).collect();
        let rows = ["......c.........", &row];
        let mut game = game(&rows[..]);
        // Held by the side as well, until that brick goes.
        let _ = game.bricks.take(at(0, 1));
        throw(&mut game, (280, 40), 700, true);
        loose(&wait_for(&mut game, |event| matches!(event, Event::Loose { .. })))
    };
    assert_eq!(hanging(8), Some((7, 280)), "as in the drawing");
    assert_eq!(hanging(10), Some((9, 360)));
    assert_eq!(hanging(11), Some((10, 600)));
    let (_, four) = cut(&[".......c.......c", ".......cccc....."]);
    assert_eq!(loose(&four), Some((4, 80)));
    let (_, five) = cut(&[".......c.......c", ".......ccccc...."]);
    assert_eq!(loose(&five), Some((5, 200)));
}

#[test]
fn a_fall_gets_faster_by_900_units_a_second_each_second() {
    let (mut game, _) = cut(&[".......c.......c", ".......c........"]);
    throw(&mut game, (700, 300), 0, true);
    game.paddle.at = 100 * UNIT;
    let from = game.falls[0].down;
    assert_eq!(from, 0, "it begins with the next step");
    wait(&mut game, STEPS / 2);
    let half_a_second = game.falls[0].down / UNIT;
    assert!((112..=114).contains(&half_a_second), "{half_a_second}");
    let fall = &game.seen().falls[0];
    assert!(fall.was < fall.down);
}

#[test]
fn falling_bricks_burst_on_the_ground_and_on_the_paddle_and_hurt_nobody() {
    let row = "......ccc.......";
    let (mut game, _) = cut(&[".......c.......c", row]);
    game.paddle.at = 320 * UNIT;
    throw(&mut game, (700, 300), 0, true);
    let events = wait(&mut game, 2 * STEPS);
    let burst: Vec<(i32, i32, Floor)> = events
        .iter()
        .filter_map(|event| match event {
            Event::Burst { at, on, .. } => Some((at.x / UNIT, at.y / UNIT, *on)),
            _ => None,
        })
        .collect();
    assert_eq!(burst.len(), 3);
    // Two are over the paddle, whose end is at 370.
    assert_eq!(burst.iter().filter(|(.., on)| *on == Floor::Paddle).count(), 2);
    let (x, y, _) = *burst.iter().find(|(.., on)| *on == Floor::Ground).expect("one beside it");
    assert_eq!(x, 425);
    assert!((588..594).contains(&y), "{y}");
    assert!(game.seen().falls.is_empty());
    assert_eq!(game.lives, 3);
}

#[test]
fn a_ball_flies_through_what_falls() {
    let (mut game, _) = cut(&[".......c.......c", "......ccc.......", "......ccc......."]);
    throw(&mut game, (375, 400), 0, true);
    let events = wait(&mut game, STEPS / 2);
    assert!(!events.iter().any(|e| matches!(e, Event::Bounced { .. } | Event::Broke { .. })));
    assert!(game.balls[0].at.y < 220 * UNIT);
}

#[test]
fn a_capsule_in_a_falling_brick_always_drops() {
    let (mut game, _) = cut(&[".......c.......c", "......mmmm......"]);
    assert_eq!(game.capsules.len() + game.waiting.len(), 4);
    game.paddle.at = 700 * UNIT;
    throw(&mut game, (700, 547), 0, true);
    let mut came = 0;
    for _ in 0..12 * STEPS {
        // The ball goes up and down over the paddle.
        let events = game.step(Input { place: Some(game.balls[0].at.x), ..Input::default() });
        came += events.filter(|event| matches!(event, Event::CapsuleCame { .. })).count();
        assert!(game.capsules.len() <= 2);
    }
    assert_eq!(came, 4);
}

#[test]
fn a_fall_of_the_last_bricks_clears_the_wall() {
    let mut game = game(&[".......c........", ".......cccccc..."]);
    throw(&mut game, (330, 40), 700, true);
    let events = wait_for(&mut game, |event| matches!(event, Event::Ended(_)));
    let names: Vec<bool> = events.iter().map(|e| matches!(e, Event::Loose { .. })).collect();
    let loose = names.iter().position(|&is| is).expect("a fall");
    assert_eq!(
        events[loose + 1..],
        [Event::Cleared { points: 100 + 3 * 50 }, Event::Ended(Ending::WallCleared),]
    );
    // What fell is still seen until it bursts.
    assert_eq!(game.seen().falls[0].bricks.len(), 6);
    let events = wait(&mut game, 2 * STEPS);
    assert_eq!(events.len(), 6);
    assert!(events.iter().all(|event| matches!(event, Event::Burst { .. })));
    assert!(game.seen().falls.is_empty());
}
