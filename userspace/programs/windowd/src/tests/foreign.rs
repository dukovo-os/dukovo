// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A dialog of another program's window (`xdg_foreign`, ADR 1226), as the
//! chooser is: who may put one there, and that it takes the keyboard only
//! from the window it is of, and from none where that is not there.

use display_pattern::pattern;
use window_test::{Client, Open, Surface};

use super::dialogs::dimmed;
use super::who::app;
use super::{Program, World, middle};
use crate::clients::Kind;

/// The size of the windows' own pixels.
const SIZE: (u32, u32) = (320, 200);

/// The size of the chooser's.
const CHOOSER: (u32, u32) = (200, 100);

/// Whether the keyboard is on `program`'s window.
pub(super) fn has_keys(world: &mut World, program: &Program) -> bool {
    world.ask(program, Client::keyboard_on).unwrap() == Some(Surface::Window)
}

/// Has `chooser` show a window for the one named `name`.
pub(super) fn shows_for(world: &mut World, chooser: &Program, name: String) {
    world.ask(chooser, move |client| {
        client.open(Open::default()).unwrap();
        client.belong_to(&name).unwrap();
        client.show(CHOOSER, 30).unwrap();
    });
    world.settle();
}

/// A program that shows a chooser for the window named `name`.
fn chooser(world: &mut World, name: String) -> Program {
    let chooser = world.program_as(Kind::Own);
    shows_for(world, &chooser, name);
    chooser
}

#[test]
fn a_chooser_is_a_dialog_of_the_app_s_window_and_has_its_keys() {
    let mut world = World::one_screen();
    let draw = world.window_of(app("org.example.draw"), 7);
    let name = world.ask(&draw, |client| client.export().unwrap());
    let chooser = chooser(&mut world, name);
    assert!(has_keys(&mut world, &chooser));
    // It is fastened under the title bar, and what is around it is veiled.
    let (left, top) = middle(SIZE);
    let (x, y) = (left + (SIZE.0 - CHOOSER.0) / 2, top);
    assert_eq!(world.colour(x + 30, y + 40), pattern::colour(30, 30, 40));
    assert!(dimmed(world.colour(left + 4, top + 150), pattern::colour(7, 4, 150)));
    chooser.ends(&mut world);
    assert!(has_keys(&mut world, &draw));
    assert_eq!(world.colour(left + 4, top + 150), pattern::colour(7, 4, 150));
}

/// The app's own dialog is larger than the chooser, and both are fastened to
/// its window.
#[test]
fn a_chooser_is_in_front_of_the_dialog_that_the_person_asked_for_it_in() {
    let mut world = World::one_screen();
    let draw = world.window_of(app("org.example.draw"), 7);
    let name = world.ask(&draw, |client| client.export().unwrap());
    world.ask(&draw, |client| client.dialog((300, 180), 31, None, true)).unwrap();
    world.settle();
    let chooser = chooser(&mut world, name);
    assert!(has_keys(&mut world, &chooser));
    let (left, top) = middle(SIZE);
    let x = left + (SIZE.0 - CHOOSER.0) / 2;
    assert_eq!(world.colour(x + 30, top + 40), pattern::colour(30, 30, 40));
}

#[test]
fn a_chooser_waits_at_its_window_while_the_person_works_in_another() {
    let mut world = World::one_screen();
    let draw = world.window_of(app("org.example.draw"), 7);
    let name = world.ask(&draw, |client| client.export().unwrap());
    let notes = world.window_of(app("org.example.notes"), 8);
    let chooser = chooser(&mut world, name);
    assert!(has_keys(&mut world, &notes));
    // The person goes to the app: the chooser is there.
    world.switch();
    assert!(has_keys(&mut world, &chooser));
}

#[test]
fn only_the_person_s_own_programs_put_a_dialog_on_another_s_window() {
    let mut world = World::one_screen();
    for (kind, exports, imports) in [
        (Kind::Own, true, true),
        (app("org.example.draw"), true, false),
        (Kind::Elevated, false, false),
    ] {
        let program = world.window_of(kind.clone(), 7);
        let offered = world.ask(&program, |client| client.offered());
        let has = |name: &str| offered.iter().any(|offered| offered == name);
        assert_eq!(has("zxdg_exporter_v2"), exports, "{kind:?}");
        assert_eq!(has("zxdg_importer_v2"), imports, "{kind:?}");
    }
}

#[test]
fn a_dialog_of_a_window_that_is_not_there_takes_no_key_until_the_person_comes_to_it() {
    // Nobody has the first name, the window of the second never showed.
    for is_known in [false, true] {
        let mut world = World::one_screen();
        let draw = world.program_as(app("org.example.draw"));
        let name = world.ask(&draw, |client| {
            client.open(Open::default()).unwrap();
            client.export().unwrap()
        });
        let notes = world.window_of(app("org.example.notes"), 8);
        let name = if is_known { name } else { "no such window".into() };
        let chooser = chooser(&mut world, name);
        let gone = world.ask(&chooser, |client| client.parents_gone().unwrap());
        assert_eq!(gone, usize::from(!is_known), "its program is told");
        assert!(!has_keys(&mut world, &chooser), "{is_known}");
        assert!(has_keys(&mut world, &notes), "{is_known}");
        world.switch();
        assert!(has_keys(&mut world, &chooser), "{is_known}");
    }
}
