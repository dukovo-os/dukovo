// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the busiest frames cost, and how much of the garden they redraw.

use dukui::testing::FrameCosts;

use super::*;
use crate::app::samples::played;

/// A large garden with a long snake, which many flowers grew behind.
const LARGE: Choice =
    Choice::Classic { size: BoardSize::Large, edges: Edges::WrapAround, speed: Speed::Fast };
const POINTS: u32 = 600;

/// The frames of a round, which the snake survives.
const GOES: usize = 20;

/// What the frames of `rounds` cost in a window of `width` by `height` whose
/// strip has 41 of its rows, and the first of all.
fn costs(width: f64, height: f64, rounds: u64) -> (FrameCosts, Duration) {
    let mut table = Table { game: played(LARGE, POINTS), ..table(LARGE) };
    let mut world = TestFrame::<World>::new(&table);
    world.resize(Size::new(width, height - 41.0));
    world.measure();
    let first = world.frame([], FRAME).costs()[0].time();
    let way = world.content().seen.snakes[0].parts[0].heading;
    let code = match way {
        Direction::Up => KeyCode::ArrowUp,
        Direction::Down => KeyCode::ArrowDown,
        Direction::Left => KeyCode::ArrowLeft,
        Direction::Right => KeyCode::ArrowRight,
    };
    let mut costs = FrameCosts::default();
    for _ in 0..rounds {
        table.number += 1;
        world.update(&table);
        world.frame([], FRAME);
        world.frame([], Duration::from_secs(1));
        world.frame(key(code), FRAME);
        let goes = world.frames(GOES, []);
        assert_eq!(goes.next(), Next::Frame, "the snake is on its way");
        costs.extend(goes.costs().iter().copied());
    }
    (costs, first)
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_busiest_frame() {
    println!("the middle | 99 of 100 | the worst");
    for (width, height) in [(944.0, 640.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
        let (costs, first) = costs(width, height, 15);
        println!("{width} x {height}: {costs}; the first {first:.1?}");
    }
}

#[test]
fn a_long_snake_redraws_a_small_part_of_the_garden() {
    let (costs, _) = costs(944.0, 640.0, 1);
    assert!(costs.redrawn(0.99) < 0.12, "{costs}");
}
