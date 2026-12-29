// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop, driven a frame at a time with no window.

use std::time::Duration;

use dukui::layout::Size;
use dukui::testing::TestFrame;
use dukui::widget::{KeyCode, KeySet};

use super::*;
use crate::draw::Loose;
use crate::rules::field::middle;
use crate::rules::tests::busiest::drawn;
use crate::rules::tests::player::Player;
use crate::rules::{Choice, Ending, Speed};
use crate::walls::{Wall, read};

mod cost;

const FRAME: Duration = Duration::from_nanos(16_666_667);

fn table(game: Game) -> Table {
    Table {
        number: 1,
        game: Arc::new(game),
        paused: false,
        controls: Controls {
            left: vec![KeyCode::ArrowLeft],
            right: vec![KeyCode::ArrowRight],
            send: vec![KeyCode::Space],
            small_steps: vec![KeyCode::ShiftLeft],
            mouse_speed: 1.0,
        },
        calm: false,
        above: 0.0,
        help: Help::default(),
        finds_last: true,
    }
}

fn level(number: u8) -> Game {
    let choice = Choice::Level { number, speed: Speed::Normal };
    Game::new(choice, Help::default(), 7).expect("a level")
}

/// A game with a wall of these `rows`.
fn walled(rows: &str) -> Game {
    let wall: Wall =
        read(format!("rubble 1\nname: Test\nplace: Quarry\n\n{rows}").as_bytes()).expect("a wall");
    let choice = Choice::Wall { wall: Box::new(wall), speed: Speed::Normal };
    Game::new(choice, Help::default(), 7).expect("a good wall")
}

fn world(game: Game) -> TestFrame<World> {
    let mut world = TestFrame::new(&table(game));
    world.resize(Size::new(924.0, 578.0));
    world
}

fn key(code: KeyCode) -> [InputEvent; 1] {
    [InputEvent::key_down(code)]
}

/// The pointer over the field where it puts the middle of the paddle at
/// `place`.
fn steered(world: &TestFrame<World>, place: i32) -> InputEvent {
    let field = *world.content().easel.as_ref().expect("a frame was drawn").field();
    InputEvent::pointer_moved(field.at(Point::new(length(place), 500.0)))
}

/// What `player` does in the next frame.
fn by_player(player: &mut Player, world: &TestFrame<World>) -> Vec<InputEvent> {
    let input = player.plays(&world.content().game);
    let moves = input.place.map(|place| steered(world, place));
    moves.into_iter().chain(input.send.then(|| InputEvent::key_down(KeyCode::Space))).collect()
}

/// The game in what a frame sent, if it sent one.
fn told(sends: &[AppCommand]) -> Option<Arc<Game>> {
    sends.iter().rev().find_map(|send| match send {
        AppCommand::Stands { game, .. } => Some(game.clone()),
        _ => None,
    })
}

#[test]
fn nothing_is_drawn_while_the_ball_rests_and_while_the_game_is_paused() {
    let mut world = world(level(1));
    world.frame([], FRAME);
    let rests = world.frame([], FRAME);
    assert_eq!(rests.next(), Next::Idle, "a ball that rests draws no frames");
    let sent = world.frame(key(KeyCode::Space), FRAME);
    assert_eq!(sent.next(), Next::Frame);
    world.frames(30, []);
    let up = world.content().seen.balls[0].at.y;

    let left = world.frame([InputEvent::FocusLost], FRAME);
    assert!(matches!(left.sends(), [AppCommand::Pause, AppCommand::Stands { .. }]));
    let still = world.frame([], Duration::from_secs(5));
    assert!(still.next() == Next::Idle && still.sends().is_empty());
    assert_eq!(world.content().seen.balls[0].at.y, up, "nothing moves meanwhile");
}

#[test]
fn after_a_pause_the_ring_closes_for_a_second_before_the_ball_goes_on() {
    let mut world = world(level(1));
    world.frame(key(KeyCode::Space), FRAME);
    world.frames(30, []);
    let mut table = world.content().table.clone();
    table.paused = true;
    world.update(&table);
    world.frame([], FRAME);
    let at = world.content().seen.balls[0].at;
    table.paused = false;
    world.update(&table);
    let mut moved = None;
    for frame in 0..90 {
        if world.frame([], FRAME).sends().iter().any(|send| matches!(send, AppCommand::Moves)) {
            moved = Some(frame);
            break;
        }
        assert_eq!(world.content().seen.balls[0].at, at);
    }
    let moved = moved.expect("the ring closes");
    assert!((58..=62).contains(&moved), "after {moved} frames");
}

#[test]
fn a_hasty_press_during_the_ring_sends_no_ball_later() {
    let mut game = level(1);
    let _ = game.step(crate::rules::Input { send: true, ..Default::default() }).count();
    let mut world = world(game);
    for _ in 0..58 {
        world.frame(key(KeyCode::Space), FRAME);
    }
    let input = world.content().hand.clone().input(&Controls::default(), &KeySet::default());
    assert!(!input.send);
}

#[test]
fn keys_move_the_paddle_as_fast_as_the_rules_say_and_small_steps_are_small() {
    let mut fast = world(level(1));
    fast.frame(key(KeyCode::ArrowRight), FRAME);
    fast.frames(15, []);
    let mut slow = world(level(1));
    slow.frame([KeyCode::ArrowRight, KeyCode::ShiftLeft].map(InputEvent::key_down), FRAME);
    slow.frames(15, []);
    let went = |world: &TestFrame<World>| length(world.content().seen.paddle.at) - 400.0;
    assert!((120.0..=240.0).contains(&went(&fast)), "{}", went(&fast));
    assert!(went(&slow) * 2.0 < went(&fast), "{} and {}", went(&slow), went(&fast));
}

#[test]
fn a_frame_sends_one_value_of_each_kind_at_most() {
    let mut world = world(level(8));
    let mut player = Player::new(3, 0);
    world.frame([], FRAME);
    for _ in 0..60 * 40 {
        let does = by_player(&mut player, &world);
        let sent = world.frame(does, FRAME);
        let count = |is: fn(&AppCommand) -> bool| sent.sends().iter().filter(|one| is(one)).count();
        assert!(count(|send| matches!(send, AppCommand::Counts { .. })) <= 1);
        assert!(count(|send| matches!(send, AppCommand::Stands { .. })) <= 1);
    }
    assert!(world.content().seen.score > 0);
}

#[test]
fn a_fall_is_told_with_its_bricks_and_its_words_stand_over_it() {
    // One brick holds eight.
    let mut world = world(walled(".......c........\n...ccccccccc....\n................\n"));
    world.frame(key(KeyCode::Space), FRAME);
    let mut loose = None;
    for _ in 0..60 * 20 {
        let ball = world.content().seen.balls.first().map(|ball| ball.at.x);
        let sent = world.frame(ball.map(|ball| steered(&world, ball)), FRAME);
        loose = sent.sends().iter().find_map(|send| match send {
            AppCommand::Counts { loose, .. } => *loose,
            _ => None,
        });
        if loose.is_some() {
            break;
        }
    }
    assert!(loose.is_some(), "something came loose");
    let shown = world.frame([], Duration::from_millis(120));
    shown.snapshot("loose");
}

#[test]
fn the_end_is_told_once_after_it_was_seen() {
    let mut world = world(walled("c...............\n"));
    let mut ends = Vec::new();
    for frame in 0..60 * 60 {
        let waits = world.content().seen.status == Status::Waiting;
        let press = if waits { key(KeyCode::Space).to_vec() } else { Vec::new() };
        let sent = world.frame(press, FRAME);
        let over = told(sent.sends()).filter(|game| matches!(game.status(), Status::Over(_)));
        ends.extend(over.map(|game| (frame, game.status())));
    }
    let [(_, Status::Over(Ending::NoLives | Ending::WallCleared))] = ends[..] else {
        panic!("{ends:?}")
    };
    assert_eq!(world.frame([], FRAME).next(), Next::Idle);
}

#[test]
fn the_component_gets_the_game_every_ten_seconds_and_in_the_last_frame() {
    let mut start = table(level(1));
    start.help = Help { solid_ground: true, ..Help::default() };
    let mut world = TestFrame::<World>::new(&start);
    world.resize(Size::new(924.0, 578.0));
    world.frame(key(KeyCode::Space), FRAME);
    let told_in = |frames: u32, world: &mut TestFrame<World>| {
        (0..frames).filter(|_| told(world.frame([], FRAME).sends()).is_some()).count()
    };
    let _ = told_in(5, &mut world);
    assert_eq!(told_in(580, &mut world), 0);
    assert_eq!(told_in(30, &mut world), 1);
    let last = world.frame([InputEvent::Leaving], FRAME);
    assert!(told(last.sends()).is_some());
}

/// Plays level `number` for `frames` frames as a simple player does.
fn play(world: &mut TestFrame<World>, frames: usize) {
    let mut player = Player::new(3, 0);
    world.frame([], FRAME);
    for _ in 0..frames {
        let does = by_player(&mut player, world);
        world.frame(does, FRAME);
    }
}

#[test]
fn a_game_in_the_middle_of_it() {
    let mut world = world(level(8));
    play(&mut world, 60 * 24);
    world.frame([], FRAME).snapshot("playing");
}

#[test]
fn a_calm_game_has_no_splinters_and_the_same_bricks() {
    let mut calm = table(level(8));
    calm.calm = true;
    let mut calm = TestFrame::<World>::new(&calm);
    calm.resize(Size::new(924.0, 578.0));
    let mut full = world(level(8));
    for world in [&mut calm, &mut full] {
        let mut player = Player::new(3, 0);
        world.frame([], FRAME);
        while !world.content().motion.is_shattering() {
            let does = by_player(&mut player, world);
            world.frame(does, FRAME);
        }
    }
    let (calm, full) = (calm.content(), full.content());
    assert_eq!(calm.seen, full.seen, "the game is the same");
    let show = calm.motion.show(&calm.seen, 1.0, true);
    assert!(show.splinters.is_empty() && show.bursts.is_empty() && show.clouds.is_empty());
}

/// The loose bricks of the drawing's game after `frames` more of it.
fn loose_after(frames: usize, change: impl FnOnce(&mut Table)) -> Vec<Loose> {
    let mut table = table(drawn());
    change(&mut table);
    let mut world = TestFrame::<World>::new(&table);
    world.resize(Size::new(924.0, 578.0));
    world.frame([], FRAME);
    world.frame([], Duration::from_secs(1));
    world.frames(frames, []);
    let world = world.content();
    world.motion.show(&world.seen, 1.0, world.table.calm).loose
}

#[test]
fn loose_bricks_turn_and_drift_each_its_own_way_the_same_in_the_same_game() {
    let (soon, later) = (loose_after(2, |_| ()), loose_after(16, |_| ()));
    assert_eq!(soon.len(), 7);
    assert_eq!(later, loose_after(16, |_| ()), "the same game shows the same");
    let turns: Vec<f64> = later.iter().map(|loose| loose.turn).collect();
    for (at, turn) in turns.iter().enumerate() {
        assert!(turns[..at].iter().all(|other| (turn - other).abs() > 0.01), "{turns:?}");
    }
    let aside = |loose: &Loose| (loose.at.x - placed(middle(loose.cell)).x).abs();
    for (soon, later) in soon.iter().zip(&later) {
        assert!(soon.turn.abs() < later.turn.abs() && aside(soon) < aside(later));
        assert!(aside(later) < 34.0, "it stays near where the rules have it");
    }
}

#[test]
fn a_calm_game_has_its_bricks_fall_straight() {
    let calm = loose_after(16, |table| table.calm = true);
    let down = calm[0].at.y - placed(middle(calm[0].cell)).y;
    for loose in &calm {
        assert_eq!(loose.turn, 0.0);
        assert_eq!(loose.at, placed(middle(loose.cell)) + Vector::new(0.0, down));
    }
}

#[test]
fn a_fall_under_way_with_its_words_and_dust() {
    let table = table(drawn());
    let mut world = TestFrame::<World>::new(&table);
    world.resize(Size::new(924.0, 578.0));
    world.frame([], FRAME);
    world.frame([], Duration::from_secs(1));
    world.frames(8, []).snapshot("falling");
}

#[test]
fn frames_that_come_late_for_three_seconds_are_told_once() {
    let mut world = world(level(1));
    world.frame(key(KeyCode::Space), FRAME);
    let is_told =
        |sent: &[AppCommand]| sent.iter().any(|one| matches!(one, AppCommand::FramesLate));
    world.set_late_for(Duration::from_millis(2900));
    assert!(!is_told(world.frame([], FRAME).sends()));
    world.set_late_for(Duration::from_secs(3));
    assert!(is_told(world.frame([], FRAME).sends()));
    assert!(!is_told(world.frame([], FRAME).sends()));
}
