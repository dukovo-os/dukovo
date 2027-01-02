// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a window's frames must arrive (`dukovo_frame_clock_v1`, ADR
//! 1078, dukovo-frame-clock(7)): a window's clock names the screen most
//! of the window is on, that screen's refresh and the lead, and names
//! the other screen once the window moves there.

use window_test::Paced;

use super::full::asks;
use super::{Program, World};

/// A refresh of 60 times a second, as the test card's screens have.
const PERIOD_NS: u32 = 16_666_667;

/// What `program` heard of its window's frame clock.
fn heard(world: &mut World, program: &Program) -> Paced {
    world.ask(program, |client| client.frame_clock_said().unwrap())
}

#[test]
fn a_window_s_clock_names_its_screen_its_refresh_and_the_lead() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.ask(&program, |client| client.hear_frame_clock().unwrap());
    world.settle();
    let paced = heard(&mut world, &program);
    assert_eq!(paced.screen.as_deref(), Some("virtio0/0"));
    let timing = paced.timing.unwrap();
    assert_eq!(timing.refresh_ns, PERIOD_NS);
    // At least the half millisecond windowd plans to draw in beyond
    // the longest of its last frames; how long those took is the test
    // machine's.
    assert!(timing.lead_ns >= 500_000, "{timing:?}");
    assert_eq!(timing.flags, 0);
}

#[test]
fn the_lead_holds_the_time_the_card_needs_before_a_beat() {
    let mut world = World::one_screen();
    // Longer than windowd takes to draw a frame of these tests on most
    // machines, so that a lead without it is too short.
    world.card.latch_ns.set(12_000_000);
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.ask(&program, |client| client.hear_frame_clock().unwrap());
    world.show(&program, (320, 200), 8);
    world.settle();
    let timing = heard(&mut world, &program).timing.unwrap();
    // The card's time and the half millisecond, and the longest of the
    // last frames, which is the test machine's.
    assert!(timing.lead_ns >= 12_500_000, "{timing:?}");
}

#[test]
fn a_clock_for_a_surface_that_is_no_toplevel_s_ends_the_program() {
    let mut world = World::one_screen();
    let program = world.program();
    let asked = world.ask(&program, window_test::Client::hear_frame_clock_of_a_plain_surface);
    let why = asked.unwrap_err();
    assert!(why.contains("not an xdg_toplevel's"), "{why}");
}

#[test]
fn a_clock_asked_for_before_the_window_shows_is_told_once_it_does() {
    let mut world = World::one_screen();
    let program = world.program();
    world.ask(&program, |client| {
        client.open(window_test::Open::default()).unwrap();
        client.hear_frame_clock().unwrap();
    });
    world.settle();
    assert_eq!(heard(&mut world, &program), Paced::default());
    world.show(&program, (320, 200), 7);
    world.settle();
    // It is told again when its frames take longer, as on a busy machine.
    let paced = heard(&mut world, &program);
    assert_eq!((paced.screen.as_deref(), paced.batches > 0), (Some("virtio0/0"), true));
}

#[test]
fn a_window_that_moves_to_another_screen_is_told_that_screen() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let program = world.program();
    world.show(&program, (320, 200), 7);
    world.ask(&program, |client| client.hear_frame_clock().unwrap());
    world.settle();
    let before = heard(&mut world, &program);
    assert_eq!(before.screen.as_deref(), Some("virtio0/0"));
    assert_eq!(asks(&mut world, &program, true, Some("virtio0/1")), (800, 600));
    world.show(&program, (800, 600), 8);
    world.settle();
    let after = heard(&mut world, &program);
    assert_eq!(after.screen.as_deref(), Some("virtio0/1"));
    assert!(after.batches > before.batches, "{before:?} {after:?}");
}

#[test]
fn a_second_clock_for_a_window_ends_the_program() {
    let mut world = World::one_screen();
    let program = world.program();
    world.show(&program, (320, 200), 7);
    let second = world.ask(&program, |client| {
        client.hear_frame_clock().unwrap();
        client.hear_frame_clock()
    });
    let why = second.unwrap_err();
    assert!(why.contains("frame clock already"), "{why}");
}
