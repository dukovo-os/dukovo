// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop, driven a frame at a time with no window.

use std::time::Duration;

use dukui::testing::TestFrame;
use dukui::widget::{KeyCode, PointerButton};

use super::*;
use crate::rules::{BoardSize, Choice, Edges, Ending, Help, Speed};

mod cost;

const FRAME: Duration = Duration::from_nanos(16_666_667);
const CLASSIC: Choice =
    Choice::Classic { size: BoardSize::Medium, edges: Edges::Walls, speed: Speed::Normal };

fn table(choice: Choice) -> Table {
    let ways = [
        (KeyCode::ArrowUp, Direction::Up),
        (KeyCode::ArrowDown, Direction::Down),
        (KeyCode::ArrowLeft, Direction::Left),
        (KeyCode::ArrowRight, Direction::Right),
    ];
    Table {
        number: 1,
        game: Arc::new(
            Game::new(choice, Help::default(), 7).expect("the game's choice is one there is"),
        ),
        paused: false,
        steering: Steering::new(ways.map(|(key, way)| (key, Player::Leaf, way))),
        calm: false,
        above: 0.0,
        flowers: true,
        presses: true,
        help: Help::default(),
        asked: 0,
    }
}

fn world(choice: Choice) -> TestFrame<World> {
    let mut world = TestFrame::new(&table(choice));
    world.resize(Size::new(760.0, 590.0));
    world
}

fn key(code: KeyCode) -> [InputEvent; 1] {
    [InputEvent::key_down(code)]
}

/// The game in what a frame sent, if it sent one.
fn told(sends: &[AppCommand]) -> Option<Arc<Game>> {
    sends.iter().rev().find_map(|send| match send {
        AppCommand::Stands { game, .. } => Some(game.clone()),
        _ => None,
    })
}

#[test]
fn nothing_is_drawn_until_the_first_turn_and_after_a_pause() {
    let mut world = world(CLASSIC);
    let first = world.frame([], FRAME);
    assert_eq!(first.next(), Next::Idle, "a garden that waits draws no frames");

    // The snake starts going right: that way starts it too.
    let started = world.frame(key(KeyCode::ArrowRight), FRAME);
    assert!(matches!(started.sends(), [AppCommand::Moves]));
    assert_eq!(started.next(), Next::Frame);
    world.frames(60, []);
    let moved = world.content().seen.snakes[0].parts[0].cell;

    // Leaving the window pauses it, and the component hears how it stands.
    let left = world.frame([InputEvent::FocusLost], FRAME);
    assert!(matches!(left.sends(), [AppCommand::Stands { .. }, AppCommand::Pause]));
    let still = world.frame([], Duration::from_secs(5));
    assert!(still.next() == Next::Idle && still.sends().is_empty());
    assert!(world.content().seen.snakes[0].parts[0].cell.x.abs_diff(moved.x) <= 1);
}

#[test]
fn a_turn_counts_at_the_next_move_and_the_eyes_look_there_at_once() {
    let mut world = world(CLASSIC);
    world.frame(key(KeyCode::ArrowRight), FRAME);
    world.frame([], FRAME);
    let start = world.content().seen.snakes[0].parts[0].cell;
    world.frame(key(KeyCode::ArrowUp), FRAME);
    assert_eq!(world.content().looks[0], Some(Direction::Up));
    world.frames(30, []);
    let head = world.content().seen.snakes[0].parts[0];
    assert_eq!(head.heading, Direction::Up);
    assert!(head.cell.y < start.y && head.cell.x <= start.x + 1, "{head:?} from {start:?}");
    assert_eq!(world.content().looks[0], None);
}

#[test]
fn the_end_is_told_once_with_the_whole_game() {
    let mut world = world(CLASSIC);
    world.frame(key(KeyCode::ArrowUp), FRAME);
    let mut last = None;
    for _ in 0..300 {
        let frame = world.frame([], FRAME);
        if let Some(game) = told(frame.sends()) {
            assert!(last.replace(game).is_none(), "told once");
        }
    }
    let end = last.expect("the snake ran into the garden's wall").status();
    assert!(matches!(end, Status::Over(Ending::Crashed(_))), "{end:?}");
    assert_eq!(world.frame([], FRAME).next(), Next::Idle);
}

#[test]
fn a_lost_try_is_seen_before_the_snake_is_back() {
    let mut world = world(Choice::Maze { number: 1, speed: Speed::Fast });
    world.frame(key(KeyCode::ArrowUp), FRAME);
    let mut lost = false;
    for _ in 0..240 {
        lost |= told(world.frame([], FRAME).sends()).is_some_and(|game| {
            game.status() == Status::Waiting && game.seen().maze.is_some_and(|maze| maze.tries == 2)
        });
        if lost {
            break;
        }
    }
    assert!(lost, "the snake ran into the garden's wall");
    assert_eq!(world.content().seen.maze.map(|maze| maze.tries), Some(3), "the crash still shows");
    world.frame(key(KeyCode::ArrowLeft), FRAME);
    assert!(!world.content().goes, "a hasty turn does not count");
    world.frame([], BUMP);
    world.frame([], FRAME);
    assert_eq!(world.content().seen.maze.map(|maze| maze.tries), Some(2));
}

#[test]
fn a_night_maze_shows_for_two_seconds_and_then_gets_dark() {
    let mut world = world(Choice::Maze { number: 16, speed: Speed::Normal });
    world.frame([], FRAME);
    assert!(world.content().seen.tiles.iter().all(Option::is_some));
    for _ in 0..30 {
        world.frame([], Duration::from_millis(100));
    }
    assert!(world.content().seen.tiles.iter().any(Option::is_none));
    assert_eq!(world.frame([], FRAME).next(), Next::Idle);
}

#[test]
fn the_component_gets_the_game_to_keep_every_ten_seconds_and_at_the_last_frame() {
    // Round and round: no wall is met.
    let mut world = world(Choice::Classic {
        size: BoardSize::Large,
        edges: Edges::WrapAround,
        speed: Speed::Relaxed,
    });
    world.frame(key(KeyCode::ArrowRight), FRAME);
    let told_in = |frames: u32, world: &mut TestFrame<World>| {
        (0..frames).filter(|_| told(world.frame([], FRAME).sends()).is_some()).count()
    };
    assert_eq!(told_in(590, &mut world), 0);
    assert_eq!(told_in(20, &mut world), 1);
    let last = world.frame([InputEvent::Leaving], FRAME);
    assert!(told(last.sends()).is_some());
}

#[test]
fn a_press_and_a_swipe_turn_the_snake() {
    let mut world = world(CLASSIC);
    world.frame([], FRAME);
    let head = world.content().seen.snakes[0].parts[0].cell;
    let field = *world.content().easel.as_ref().expect("a frame was drawn").field();
    let above = field.middle(head) + Vector::new(10.0, -90.0);
    let frame = world.frame([InputEvent::pointer_down(above)], FRAME);
    assert!(matches!(frame.sends(), [AppCommand::Moves]));
    assert_eq!(world.content().looks[0], Some(Direction::Up));
}

#[test]
fn what_a_frame_looks_like_while_a_berry_is_eaten() {
    let mut world = world(CLASSIC);
    world.frame(key(KeyCode::ArrowRight), FRAME);
    // To the berry, by its row and then its column.
    for _ in 0..600 {
        let (seen, looks) = (&world.content().seen, world.content().looks[0]);
        let (head, berry) = (seen.snakes[0].parts[0], seen.berry.expect("a berry lies there"));
        if seen.score > 0 {
            break;
        }
        let way = match (berry.y.cmp(&head.cell.y), berry.x.cmp(&head.cell.x)) {
            (std::cmp::Ordering::Less, _) => KeyCode::ArrowUp,
            (std::cmp::Ordering::Greater, _) => KeyCode::ArrowDown,
            (_, std::cmp::Ordering::Less) => KeyCode::ArrowLeft,
            _ => KeyCode::ArrowRight,
        };
        let events = if looks.is_none() { vec![InputEvent::key_down(way)] } else { Vec::new() };
        world.frame(events, FRAME);
    }
    assert_eq!(world.content().seen.score, 10);
    let shown = world.frame([], Duration::from_millis(80));
    shown.snapshot("eaten");
}

/// Runs `world` until it tells of a game that is over, and answers how many
/// frames that took.
fn frames_to_the_end(world: &mut TestFrame<World>) -> usize {
    (0..1_000)
        .find(|_| {
            let sent = world.frame([], FRAME);
            told(sent.sends()).is_some_and(|game| matches!(game.status(), Status::Over(_)))
        })
        .expect("the snake runs into the wall")
}

#[test]
fn a_snake_that_help_holds_runs_into_the_wall_after_a_second() {
    let mut table = table(CLASSIC);
    let plain = {
        let mut world = TestFrame::<World>::new(&table);
        world.resize(Size::new(760.0, 590.0));
        world.frame(key(KeyCode::ArrowUp), FRAME);
        frames_to_the_end(&mut world)
    };
    table.help = Help { stop_before_crash: true, ..Help::default() };
    let mut world = TestFrame::<World>::new(&table);
    world.resize(Size::new(760.0, 590.0));
    world.frame(key(KeyCode::ArrowUp), FRAME);
    let held = frames_to_the_end(&mut world) - plain;
    assert!((50..=75).contains(&held), "it was held for {held} frames");
}

#[test]
fn a_turn_frees_a_snake_that_help_holds() {
    let mut table = table(CLASSIC);
    table.help = Help { stop_before_crash: true, ..Help::default() };
    let mut world = TestFrame::<World>::new(&table);
    world.resize(Size::new(760.0, 590.0));
    world.frame(key(KeyCode::ArrowUp), FRAME);
    while world.content().seen.snakes[0].parts[0].cell.y > 0 {
        world.frame([], FRAME);
    }
    let across = world.content().seen.snakes[0].parts[0].cell.x;
    world.frames(30, []);
    assert!((world.content().done() - 1.0).abs() < 1e-9, "a held snake lies still");
    world.frame(key(KeyCode::ArrowLeft), FRAME);
    world.frames(30, []);
    let head = world.content().seen.snakes[0].parts[0];
    assert!(head.cell.y == 0 && head.cell.x < across, "{head:?}");
}

#[test]
fn a_night_maze_after_a_lost_try_is_dark_from_the_first_frame() {
    let mut table = table(Choice::Maze { number: 16, speed: Speed::Normal });
    let mut game = Game::clone(&table.game);
    let _ = game.turn(Player::Leaf, Direction::Up);
    let _ = game.turn(Player::Leaf, Direction::Left);
    while game.status() == Status::Playing {
        game.step();
    }
    assert_eq!(game.status(), Status::Waiting, "a try is lost");
    table.game = Arc::new(game);
    let mut world = TestFrame::<World>::new(&table);
    world.resize(Size::new(760.0, 590.0));
    assert_eq!(world.frame([], FRAME).next(), Next::Idle, "no night falls again");
}

#[test]
fn only_a_press_of_the_first_button_turns_the_snake() {
    let mut world = world(CLASSIC);
    world.frame([], FRAME);
    let head = world.content().seen.snakes[0].parts[0].cell;
    let field = *world.content().easel.as_ref().expect("a frame was drawn").field();
    let above = field.middle(head) + Vector::new(10.0, -90.0);
    let press = InputEvent::button_down(PointerButton::Secondary, above);
    let frame = world.frame([press], FRAME);
    assert!(frame.sends().is_empty(), "a right press opens a menu");
}
