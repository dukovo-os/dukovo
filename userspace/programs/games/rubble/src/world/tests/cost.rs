// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the busiest frames cost, and how much of the field they redraw.

use dukui::testing::FrameCosts;

use super::*;
use crate::rules::tests::busiest::busiest;

/// The frames in which the twenty bricks fall and burst.
const FALLS: usize = 120;

/// What the frames of `rounds` of the busiest game cost in a window of
/// `width` by `height` whose strip has 41 of its rows, and the first of all.
fn costs(width: f64, height: f64, rounds: usize) -> (FrameCosts, Duration) {
    let mut table = table(busiest());
    table.help = table.game.help();
    let mut world = TestFrame::<World>::new(&table);
    world.resize(Size::new(width, height - 41.0));
    world.measure();
    let first = world.frame([], FRAME).costs()[0].time();
    let mut costs = FrameCosts::default();
    for _ in 0..rounds {
        begin(&mut world);
        costs.extend(world.frames(FALLS, []).costs().iter().copied());
    }
    (costs, first)
}

/// Has the busiest game begin in `world`, and closes the ring.
fn begin(world: &mut TestFrame<World>) {
    let mut table = world.content().table.clone();
    table.number += 1;
    world.update(&table);
    world.frame([], FRAME);
    world.frame([], Duration::from_secs(1));
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_busiest_frame() {
    println!("the middle | 99 of 100 | the worst");
    for (width, height) in [(944.0, 640.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
        let (costs, first) = costs(width, height, 5);
        println!("{width} x {height}: {costs}; the first {first:.1?}");
    }
}

#[test]
fn a_great_fall_redraws_a_third_of_the_field_at_most() {
    let (costs, _) = costs(944.0, 640.0, 1);
    assert!(costs.redrawn(0.99) < 0.35, "{costs}");
}

#[test]
fn nine_balls_redraw_a_small_part_of_the_field() {
    let mut game = table(busiest());
    game.help = game.game.help();
    let mut world = TestFrame::<World>::new(&game);
    world.resize(Size::new(944.0, 599.0));
    begin(&mut world);
    // The fall is over by then, and its dust gone.
    world.frames(150, []);
    world.measure();
    world.frames(1, []);
    let costs: FrameCosts = world.frames(60, []).costs().iter().copied().collect();
    assert!(costs.redrawn(0.99) < 0.12, "{costs}");
}

#[test]
fn a_pause_in_the_middle_of_a_burst_redraws_nothing() {
    let mut table = table(busiest());
    table.help = table.game.help();
    let mut world = TestFrame::<World>::new(&table);
    world.resize(Size::new(944.0, 599.0));
    world.measure();
    begin(&mut world);
    while !world.content().motion.is_shattering() {
        world.frames(1, []);
    }
    world.frames(4, []);
    table = Table { paused: true, ..world.content().table.clone() };
    world.update(&table);
    assert_eq!(world.frames(1, []).next(), Next::Idle);
    let costs: FrameCosts = world.frames(60, []).costs().iter().copied().collect();
    assert_eq!(costs.redrawn(1.0), 0.0, "{costs}");
    assert!(world.content().motion.is_shattering(), "what flies stands with the world");
}
