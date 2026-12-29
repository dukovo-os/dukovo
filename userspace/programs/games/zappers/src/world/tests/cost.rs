// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the busiest frames cost, and how much of the sky they redraw.

use dukui::testing::FrameCosts;

use super::*;
use crate::rules::tests::busiest::busiest;

/// The frames before the Zap, and those in which it and the bursts are seen.
const PLAY: usize = 30;
const ZAP: usize = 30;

/// Has the busiest game begin in `world`, closes the ring and holds the fire.
fn begin(world: &mut TestFrame<World>) {
    let mut table = world.content().table.clone();
    table.number += 1;
    world.update(&table);
    world.frame([], FRAME);
    world.frame([], RING);
    world.frame([InputEvent::key_down(KeyCode::Space)], FRAME);
}

/// What the frames before the Zap cost and those after it, in `rounds` of the
/// busiest game in a window of `width` by `height` whose strip has 41 of its
/// rows, and what the first frame of all cost.
fn costs(width: f64, height: f64, rounds: usize) -> ([FrameCosts; 2], Duration) {
    let mut world = TestFrame::new(&table(busiest()));
    world.resize(Size::new(width, height - 41.0));
    world.measure();
    let first = world.frame([], FRAME).costs()[0].time();
    let mut costs = [FrameCosts::default(), FrameCosts::default()];
    for _ in 0..rounds {
        begin(&mut world);
        costs[0].extend(world.frames(PLAY, []).costs().iter().copied());
        assert_eq!(world.content().seen.zap, world.content().seen.zap_full, "the Zap waits");
        let zap = world.frames(ZAP, [InputEvent::key_down(KeyCode::KeyX)]);
        costs[1].extend(zap.costs().iter().copied());
        assert!(world.content().seen.zap < world.content().seen.zap_full, "the Zap was sent");
        world.frame([KeyCode::KeyX, KeyCode::Space].map(InputEvent::key_up), FRAME);
    }
    (costs, first)
}

#[test]
#[ignore = "a measurement, run by hand in release"]
fn the_busiest_frame() {
    println!("the middle | 99 of 100 | the worst");
    for (width, height) in [(944.0, 640.0), (1920.0, 1080.0), (3840.0, 2160.0)] {
        let ([play, zap], first) = costs(width, height, 8);
        println!("{width} x {height}: {play}; the first {first:.1?}");
        println!("{width} x {height}, a Zap: {zap}");
    }
}

#[test]
fn the_busiest_frames_redraw_a_small_part_of_the_sky() {
    let ([play, zap], _) = costs(944.0, 640.0, 1);
    // The light of 26 drones and 40 shots alone covers 12% of so small a sky,
    // and each is redrawn both where it was and where it is.
    assert!(play.redrawn(0.99) < 0.21, "{play}");
    assert!(zap.redrawn(0.99) < 0.35, "a Zap: {zap}");
}

#[test]
fn a_pause_in_the_middle_of_a_zap_redraws_nothing() {
    let mut world = TestFrame::new(&table(busiest()));
    world.resize(VIEW);
    world.measure();
    begin(&mut world);
    world.frames(4, [InputEvent::key_down(KeyCode::KeyX)]);
    assert!(world.content().effects.goes_on(), "the Zap is seen");
    let mut table = world.content().table.clone();
    table.paused = true;
    world.update(&table);
    let paused = world.frame([], FRAME);
    assert_eq!(paused.next(), Next::Idle);
    let costs: FrameCosts = world.frames(5, []).costs().iter().copied().collect();
    assert_eq!(costs.redrawn(1.0), 0.0, "{costs}");
    assert!(world.content().effects.goes_on(), "the Zap stands with the world");
}
