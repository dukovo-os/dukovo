// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shortcuts that work in every window on the whole desktop
//! (`dukovo_global_shortcuts_v1`, ADR 1087): which keys are the card's
//! while it asks, and an app that is started for its key.

use display::screen_link::{Opens, Says};
use input::abi::{KEY_A, KEY_L, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_N};
use window_frame::consent::Spot;
use window_protocols::client::{GlobalShortcuts, ShortcutTold as Told};
use window_test::Heard;

use super::desks::chord;
use super::who::app;
use super::{Program, World};
use crate::keys::Chord;

const NOTES: &str = "org.example.notes";

/// Starts the app, which proposes a key for a command.
pub(super) fn proposes(world: &mut World) -> (Program, GlobalShortcuts) {
    let program = world.program_as(app(NOTES));
    let shortcuts = world.ask(&program, |client| {
        let shortcuts = client.proposes_shortcuts().unwrap();
        shortcuts.propose("quick", "Quick note", "Ctrl+Alt+N").unwrap();
        client.caught_up().unwrap();
        shortcuts
    });
    world.settle();
    (program, shortcuts)
}

fn accepted() -> Told {
    Told::Accepted { command: "quick".to_owned(), key: "Ctrl+Alt+N".to_owned() }
}

/// What the app was told once it has all the desktop sent it.
fn told(world: &mut World, program: &Program, shortcuts: &GlobalShortcuts) -> Vec<Told> {
    world.settle();
    world.ask(program, |client| client.caught_up().unwrap());
    shortcuts.told()
}

#[test]
fn while_the_card_waits_for_a_key_the_desktop_s_chords_act_and_no_window_hears_a_key() {
    let mut world = World::one_screen();
    world.desktop.serve_a_screen_session();
    let typed_in = world.program();
    world.show(&typed_in, (320, 200), 7);
    let (notes, shortcuts) = proposes(&mut world);
    world.answers(Spot::Button(1));
    world.ask(&typed_in, window_test::Client::take_heard);
    chord(&mut world, &[KEY_LEFTMETA], KEY_L);
    assert_eq!(world.desktop.asked(), [Chord::Lock]);
    world.tap(KEY_A);
    chord(&mut world, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_N);
    world.settle();
    let heard = world.ask(&typed_in, |client| {
        client.caught_up().unwrap();
        client.take_heard()
    });
    let modifiers = [KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTALT].map(u32::from);
    let key = |heard: &Heard| match heard {
        Heard::Key { code, .. } if !modifiers.contains(code) => Some(*code),
        _ => None,
    };
    assert_eq!(heard.iter().filter_map(key).collect::<Vec<_>>(), Vec::<u32>::new());
    assert_eq!(told(&mut world, &notes, &shortcuts), []);
    world.answers(Spot::Button(0));
    assert_eq!(told(&mut world, &notes, &shortcuts), [accepted()]);
}

#[test]
fn a_key_starts_its_app_and_reaches_it() {
    let mut world = World::one_screen();
    let (notes, shortcuts) = proposes(&mut world);
    world.answers(Spot::Button(0));
    assert_eq!(told(&mut world, &notes, &shortcuts), [accepted()]);
    drop((shortcuts, notes));
    world.settle();
    let keys = [KEY_LEFTCTRL, KEY_LEFTALT];
    chord(&mut world, &keys, KEY_N);
    let starts = Says::App { serial: 1, id: NOTES.to_owned(), opens: Opens::InFront };
    assert_eq!(world.desktop.take_says(), [starts]);
    let (notes, shortcuts) = proposes(&mut world);
    let quick = || "quick".to_owned();
    let all = [accepted(), Told::Pressed(quick()), Told::Released(quick())];
    assert_eq!(told(&mut world, &notes, &shortcuts), all);
    // One that could not be started is forgotten.
    drop((shortcuts, notes));
    world.settle();
    chord(&mut world, &keys, KEY_N);
    world.desktop.app_started(2, Err("it is not installed"));
    let (notes, shortcuts) = proposes(&mut world);
    assert_eq!(told(&mut world, &notes, &shortcuts), [accepted()]);
}
