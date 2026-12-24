// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program says its taskbar button shows (`dukovo_taskbar_v1`), and
//! what desktopd is told of that.

use input::abi::{KEY_LEFTALT, KEY_TAB};
use window_protocols::shell::{Progress, state};

use super::desks::chord;
use super::desktopd::{Desktopd, titled};
use super::{Program, World};

/// Says `count` times in one turn of the program's what `progress` gives for
/// each.
fn says(world: &mut World, program: &Program, count: u32, progress: fn(u32) -> u32) {
    world.ask(program, move |client| {
        client
            .on_taskbar(|taskbar, toplevel| {
                (0..count).try_for_each(|at| {
                    taskbar.set_progress(toplevel, Progress::Normal, progress(at))
                })
            })
            .unwrap();
    });
}

#[test]
fn a_window_s_progress_and_badge_are_told_and_go_as_they_are_taken_away() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    world.ask(&program, |client| {
        client
            .on_taskbar(|taskbar, toplevel| {
                taskbar.set_progress(toplevel, Progress::Paused, 4000)?;
                taskbar.set_badge(7)
            })
            .unwrap();
    });
    world.settle();
    let window = desktopd.window(&mut world, 0);
    assert_eq!((window.progress, window.badge), ((Progress::Paused, 1000), 7));
    world.ask(&program, |client| {
        client
            .on_taskbar(|taskbar, toplevel| {
                taskbar.set_progress(toplevel, Progress::None, 500)?;
                taskbar.set_badge(0)
            })
            .unwrap();
    });
    world.settle();
    let window = desktopd.window(&mut world, 0);
    assert_eq!((window.progress, window.badge), ((Progress::None, 0), 0));
}

#[test]
fn thousands_of_words_cost_desktopd_an_event_a_frame_at_most_and_the_last_is_told() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    desktopd.catches_up(&mut world);
    let (batches, frames) = (desktopd.windows.batches(), world.showed());
    for turn in 0..20 {
        says(&mut world, &program, 200, if turn == 19 { |_| 999 } else { |at| at });
    }
    world.settle();
    assert_eq!(desktopd.window(&mut world, 0).progress, (Progress::Normal, 999));
    // The first is told at once, and what waited once a frame is due, though
    // nothing of it is drawn.
    let batches = desktopd.windows.batches() - batches;
    let frames = (world.showed() - frames) as u64;
    assert!(batches <= frames + 2, "{batches} batches in {frames} frames");
}

#[test]
fn what_is_said_again_tells_desktopd_nothing() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    says(&mut world, &program, 1, |_| 500);
    world.settle();
    desktopd.catches_up(&mut world);
    let batches = desktopd.windows.batches();
    says(&mut world, &program, 100, |_| 500);
    world.settle();
    desktopd.catches_up(&mut world);
    assert_eq!(desktopd.windows.batches(), batches);
}

#[test]
fn a_window_asks_for_the_person_until_it_has_the_keyboard_and_not_while_it_does() {
    let mut world = World::one_screen();
    let first = titled(&mut world, "Letter");
    let second = titled(&mut world, "Numbers");
    let desktopd = Desktopd::on(&mut world);
    let asks = |world: &mut World, program: &Program| {
        world.ask(program, |client| {
            client.on_taskbar(window_protocols::client::Taskbar::request_attention).unwrap();
        });
        world.settle();
    };
    asks(&mut world, &second);
    asks(&mut world, &first);
    assert_eq!(desktopd.window(&mut world, 0).state, state::ATTENTION);
    assert_eq!(desktopd.window(&mut world, 1).state, state::ACTIVE);
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    let list = desktopd.list(&mut world);
    assert_eq!(list.windows[0].state, state::ACTIVE);
}

#[test]
fn a_count_is_every_window_s_of_the_program_and_goes_with_its_last() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let other = titled(&mut world, "Other");
    let desktopd = Desktopd::on(&mut world);
    world.ask(&program, |client| {
        client.on_taskbar(|taskbar, _| taskbar.set_badge(3)).unwrap();
    });
    world.settle();
    let badges = |world: &mut World| -> Vec<u32> {
        desktopd.list(world).windows.iter().map(|window| window.badge).collect()
    };
    assert_eq!(badges(&mut world), [3, 0]);
    program.ends(&mut world);
    assert_eq!(badges(&mut world), [0]);
    drop(other);
}

#[test]
fn a_kind_of_progress_that_is_not_named_ends_the_program() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let ended = world.ask(&program, |client| {
        let _ =
            client.on_taskbar(|taskbar, toplevel| taskbar.set_progress_numbered(toplevel, 9, 0));
        client.caught_up().is_err()
    });
    assert!(ended);
}
