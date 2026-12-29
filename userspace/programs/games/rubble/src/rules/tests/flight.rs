// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ball: its speed and bounces, the materials it hits, and the help with
//! circles and with the last bricks.

use super::*;

/// How far the first ball flies in a second.
fn units_a_second(game: &Game) -> i32 {
    (game.length() * STEPS as i32 + UNIT / 2) / UNIT
}

/// Sends the ball back `times` times from the middle of the paddle.
fn touch(game: &mut Game, times: u32) -> Vec<Event> {
    let mut events = Vec::new();
    for _ in 0..times {
        let x = game.paddle.at / UNIT;
        throw(game, (x, ON_PADDLE / UNIT - 1), 0, false);
        events.extend(wait(game, 1));
    }
    events
}

#[test]
fn the_ball_flies_at_the_speed_that_was_chosen() {
    for (speed, units) in [(Speed::Relaxed, 300), (Speed::Normal, 380), (Speed::Fast, 460)] {
        let choice = Choice::Level { number: 1, speed };
        let mut game = Game::new(choice, Help::default(), 1).expect("a level");
        throw(&mut game, (400, 100), 0, false);
        // Under the arch, straight down for a second.
        wait(&mut game, STEPS / 2);
        let way = (game.balls[0].at.y - 100 * UNIT) * 2;
        assert!((way - units * UNIT).abs() < 200, "{units}: {way}");
        assert_eq!(units_a_second(&game), units);
    }
}

#[test]
fn eight_touches_of_the_paddle_make_it_faster_twice_until_a_life_is_lost() {
    let mut game = level(1);
    assert!(!touch(&mut game, 7).contains(&Event::Faster));
    assert_eq!(units_a_second(&game), 380);
    assert!(touch(&mut game, 1).contains(&Event::Faster));
    assert_eq!(units_a_second(&game), 395);
    assert!(touch(&mut game, 8).contains(&Event::Faster));
    assert_eq!(units_a_second(&game), 411);
    assert!(!touch(&mut game, 40).contains(&Event::Faster));
    assert_eq!(units_a_second(&game), 411);
    throw(&mut game, (100, 590), 0, false);
    wait_for(&mut game, |event| matches!(event, Event::LostLife { .. }));
    assert_eq!(units_a_second(&game), 380);
}

#[test]
fn the_sides_and_the_top_turn_the_ball_and_keep_its_angle() {
    let mut game = game(&["................", "c..............."]);
    throw(&mut game, (700, 400), 450, true);
    let events = wait_for(&mut game, |e| matches!(e, Event::Bounced { off: Surface::Top, .. }));
    let offs: Vec<Surface> = events
        .iter()
        .filter_map(|event| match event {
            Event::Bounced { off, .. } => Some(*off),
            _ => None,
        })
        .collect();
    assert_eq!(offs, [Surface::Side, Surface::Top]);
    assert_eq!(game.balls[0].way, Way::up(-450).off(false));
}

#[test]
fn the_place_on_the_paddle_sets_the_way_from_0_to_60_degrees() {
    for (beside, aside) in [(0, 0), (10, 120), (25, 300), (-25, -300), (50, 600), (57, 600)] {
        let mut game = level(1);
        throw(&mut game, (400 + beside, 547), 0, false);
        let events = wait(&mut game, 1);
        assert!(
            matches!(events[..], [Event::Bounced { off: Surface::Paddle, .. }]),
            "{beside}: {events:?}"
        );
        assert_eq!(game.balls[0].way, Way::up(aside), "{beside}");
    }
    let mut game = level(1);
    throw(&mut game, (459, 547), 0, false);
    assert_eq!(wait(&mut game, 5), [], "beside the paddle");
}

#[test]
fn a_paddle_that_comes_from_the_side_still_sends_a_ball_up() {
    let push = |y: i32| {
        let mut game = level(1);
        throw(&mut game, (600, y), 0, false);
        let events = game.step(Input { place: Some(580 * UNIT), ..Input::default() });
        (events.count(), game.balls[0].way.goes_up())
    };
    assert_eq!(push(560), (1, true));
    assert_eq!(push(566), (0, false), "it is past the paddle's middle");
}

#[test]
fn clay_and_sandstone_break_at_a_hit_and_turn_the_ball() {
    for (letter, material) in [("c", Material::Clay), ("s", Material::Sandstone)] {
        let mut game = game(&[&format!(".......{letter}........"), "...............c"]);
        throw(&mut game, (375, 70), 0, true);
        let events = wait_for(&mut game, |event| matches!(event, Event::Broke { .. }));
        let brick = Brick { material, cracked: false };
        let ball = game.balls[0].number;
        assert_eq!(events[0], Event::Broke { ball, cell: at(7, 0), brick, points: 10 });
        assert!(!game.balls[0].way.goes_up());
        assert_eq!(game.score, 10);
    }
}

#[test]
fn stone_cracks_first_and_then_breaks() {
    for letter in ["t", "m"] {
        let mut game = game(&[&format!(".......{letter}........"), "...............c"]);
        throw(&mut game, (375, 70), 0, true);
        let events = wait_for(&mut game, |event| matches!(event, Event::Cracked { .. }));
        assert_eq!(events[0], Event::Cracked { ball: 1, cell: at(7, 0) });
        assert!(!game.balls[0].way.goes_up());
        assert!(game.seen().bricks[7].is_some_and(|brick| brick.cracked));
        assert_eq!(game.score, 0);
        throw(&mut game, (375, 70), 0, true);
        wait_for(&mut game, |event| matches!(event, Event::Broke { .. }));
        assert_eq!((game.score, game.bricks.at(at(7, 0))), (10, None));
    }
}

#[test]
fn glass_breaks_and_the_ball_flies_on() {
    let glass = ".......gg.......";
    let mut game = game(&[glass, glass, glass, "...............c"]);
    throw(&mut game, (375, 110), 0, true);
    let events = wait_for(&mut game, |e| matches!(e, Event::Bounced { off: Surface::Top, .. }));
    let broke = events.iter().filter(|event| matches!(event, Event::Broke { .. })).count();
    assert_eq!(broke, 3, "{events:?}");
}

#[test]
fn iron_never_breaks_and_turns_the_ball() {
    let mut game = game(&["................", ".......i.......c"]);
    throw(&mut game, (375, 100), 0, true);
    let events = wait_for(&mut game, |event| matches!(event, Event::Bounced { .. }));
    assert!(
        matches!(events[0], Event::Bounced { off: Surface::Iron(cell), .. } if cell == at(7, 1))
    );
    assert!(!game.balls[0].way.goes_up());
    assert!(game.bricks.at(at(7, 1)).is_some());
}

#[test]
fn a_ball_in_a_circle_is_turned_out_of_it() {
    // Two irons between which the ball would go up and down for ever.
    let circle = [
        "................",
        ".......i.......c",
        "................",
        "................",
        "................",
        ".......i........",
    ];
    let mut game = game(&circle);
    throw(&mut game, (375, 100), 0, false);
    let events = wait(&mut game, ASTRAY - 1);
    assert!(events.iter().all(|event| matches!(event, Event::Bounced { .. })));
    assert_eq!(game.balls[0].way.aside(), 0, "not before ten seconds");
    wait_for(&mut game, |event| matches!(event, Event::Bounced { off: Surface::Iron(_), .. }));
    assert_eq!(game.balls[0].way.aside(), 40);
    wait_for(&mut game, |event| matches!(event, Event::Bounced { off: Surface::Iron(_), .. }));
    assert_eq!(game.balls[0].way.aside(), 80);
    let out = |game: &Game| game.balls.iter().any(|ball| ball.astray < ASTRAY);
    let steps = (0..).find(|_| wait(&mut game, 1).len() > 100 || out(&game)).expect("steps");
    assert!(steps < 5 * STEPS, "it takes {steps} steps");
}

#[test]
fn the_way_out_of_a_circle_goes_through_every_angle_and_back() {
    let mut game = game(&["................", "c..............."]);
    let help = Help { solid_ground: true, ..Help::default() };
    game.set_help(help);
    game.paddle.at = 750 * UNIT;
    throw(&mut game, (300, 300), 0, true);
    let mut angles = Vec::new();
    for _ in 0..200 * STEPS {
        game.paddle.at = 750 * UNIT;
        game.balls[0].astray = ASTRAY;
        for event in game.step(Input::default()) {
            if matches!(event, Event::Bounced { off, .. } if off != Surface::Paddle) {
                angles.push(game.balls[0].way.aside().abs());
            }
        }
        if game.balls[0].rest.is_some() || game.status() != Status::Playing {
            break;
        }
    }
    let highest = angles.iter().copied().max();
    assert!(highest > Some(600) && highest <= Some(700), "{angles:?}");
    let top = angles.iter().position(|angle| Some(*angle) == highest).expect("a top");
    assert!(angles[..top].is_sorted(), "{angles:?}");
}

#[test]
fn the_last_bricks_draw_the_ball_when_nothing_was_hit_for_fifteen_seconds() {
    // The way up from the middle of the paddle misses the brick by little.
    let sends = |rows: &[&str], unhit: u32, finds: bool| {
        let mut game = game(rows);
        game.set_finds_last(finds);
        game.unhit = unhit;
        throw(&mut game, (400, 547), 0, false);
        wait(&mut game, 1);
        game.balls[0].way.aside()
    };
    let few = ["..........c....."];
    let seconds = 15 * STEPS;
    assert_eq!(sends(&few, seconds - 2, true), 0);
    assert_eq!(sends(&few, seconds, false), 0, "it is turned off");
    assert_eq!(sends(&["ccc.......c....."], seconds, true), 0, "four are left");
    let aside = sends(&few, seconds, true);
    assert_eq!(aside, 90, "the least that hits it, here by the top");
    // By a wall: iron covers the brick from below on every way but that one.
    let far = ["................", "c..............."];
    assert_eq!(sends(&far, seconds, true), 0, "too far off for a straight way");
}

#[test]
fn a_ball_gets_to_a_last_brick_by_a_bounce_off_a_side() {
    let mut game = game(&[".............c..", "............ii.."]);
    let from = point(400, 548);
    game.unhit = 15 * STEPS;
    assert!(!game.leads_to_brick(from, Way::up(350)));
    let ways: Vec<i32> = (0..=70).filter(|&d| game.leads_to_brick(from, Way::up(d * 10))).collect();
    assert!(!ways.is_empty(), "by the right side");
    let near = Way::up((ways[0] - 9) * 10);
    let found = game.toward_the_last(from, near);
    assert!(game.leads_to_brick(from, found));
    assert!((found.aside() - near.aside()).abs() <= 120);
}

#[test]
fn solid_ground_sends_every_ball_back() {
    let help = Help { solid_ground: true, ..Help::default() };
    let choice = Choice::Level { number: 1, speed: Speed::Fast };
    let mut game = Game::new(choice, help, 1).expect("a level");
    throw(&mut game, (30, 500), -300, false);
    let events =
        wait_for(&mut game, |event| matches!(event, Event::Bounced { off: Surface::Ground, .. }));
    assert_eq!(events.len(), 2, "off the side, then off the ground: {events:?}");
    assert!(game.balls[0].way.goes_up());
    assert_eq!(game.lives, 3);
}
