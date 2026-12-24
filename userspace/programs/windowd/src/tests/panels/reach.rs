// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which windows Alt+Tab goes through as the person has it (desktop.json(5),
//! `switcher`): what a quick one goes through while desktopd takes the keys,
//! and windowd's own list where there is no desktopd.

use input::abi::{KEY_D, KEY_GRAVE, KEY_LEFTALT, KEY_LEFTSHIFT, KEY_TAB};
use settings_file::desktop::{Reach, Switcher};
use smithay::desktop::Window;

use super::driven::Driven;
use crate::settings::Settings;
use crate::tests::desks::{SUPER_CTRL, active, chord};
use crate::tests::desktopd::titled;
use crate::tests::moving::press;
use crate::tests::{Program, World};

/// Each `switcher` there is, and what of `f` (the person works in it), `d`
/// (on all desktops), `b` (on the other screen), `c` (on another desktop) and
/// `e` (minimized) it goes through, in this order.
fn choices() -> [(Switcher, &'static [&'static str]); 8] {
    let of = |desktops, screens, minimized| Switcher { desktops, screens, minimized };
    [
        (of(Reach::This, Reach::All, true), &["f", "d", "b", "e"]),
        (of(Reach::This, Reach::All, false), &["f", "d", "b"]),
        (of(Reach::This, Reach::This, true), &["f", "d", "e"]),
        (of(Reach::This, Reach::This, false), &["f", "d"]),
        (of(Reach::All, Reach::All, true), &["f", "d", "c", "b", "e"]),
        (of(Reach::All, Reach::All, false), &["f", "d", "c", "b"]),
        (of(Reach::All, Reach::This, true), &["f", "d", "c", "e"]),
        (of(Reach::All, Reach::This, false), &["f", "d", "c"]),
    ]
}

/// Has the windows be gone through as `switcher` says.
fn goes_through(world: &mut World, switcher: Switcher) {
    world.desktop.set(&Settings { switcher, ..Settings::default() }).unwrap();
    world.settle();
}

/// Such windows on two screens.
fn with_all() -> Driven {
    let world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let mut driven = Driven::on(world, &["b", "c", "d", "e", "f"]);
    driven.world.ask(&driven.programs[3], |client| client.minimize().unwrap());
    let outputs = driven.world.ask(&driven.desk.program, |client| client.outputs());
    let [on_screen, on_desktop, everywhere] = [0, 1, 2].map(|at| driven.number(at));
    driven.windows.move_to(on_screen, &outputs[1], 0).unwrap();
    driven.windows.add_desktop(&outputs[0]).unwrap();
    driven.windows.move_to(on_desktop, &outputs[0], 1).unwrap();
    driven.windows.show_everywhere(everywhere, true).unwrap();
    driven.answers();
    assert_eq!(driven.works_in(), Some(4));
    driven
}

/// The titles of `windows`.
fn titles(world: &mut World, windows: &[Window]) -> Vec<String> {
    let shell = world.desktop.shell();
    windows.iter().map(|its| shell.windows.framed(its).unwrap().title().to_owned()).collect()
}

#[test]
fn a_switch_goes_through_the_desktops_screens_and_minimized_windows_the_person_chose() {
    let mut driven = with_all();
    for (switcher, expected) in choices() {
        goes_through(&mut driven.world, switcher);
        let (windows, present) = driven.world.desktop.shell().switched(false);
        assert_eq!(titles(&mut driven.world, &windows), expected, "{switcher:?}");
        assert_eq!(present, Some(0));
        // Where no desktopd is, windowd's own list has the same ones.
        let (alone, present) = driven.world.desktop.shell().switched_alone();
        assert_eq!((alone, present), (windows, Some(0)), "{switcher:?}");
        // So does the key above Tab, of the app's.
        let (app, _) = driven.world.desktop.shell().switched(true);
        assert_eq!(titles(&mut driven.world, &app), expected, "{switcher:?}");
    }
}

#[test]
fn a_quick_switch_to_a_window_of_another_desktop_goes_there() {
    let mut driven = Driven::with(&["One"]);
    chord(&mut driven.world, &SUPER_CTRL, KEY_D);
    let second = titled(&mut driven.world, "Two");
    driven.programs.push(second);
    driven.answers();
    assert_eq!(driven.works_in(), Some(1));
    // As built it goes through those of this desktop.
    press(&mut driven.world, &[KEY_LEFTALT], KEY_TAB);
    assert_eq!(driven.works_in(), Some(1));
    let all = Switcher { desktops: Reach::All, ..Switcher::default() };
    goes_through(&mut driven.world, all);
    press(&mut driven.world, &[KEY_LEFTALT], KEY_TAB);
    assert_eq!(driven.works_in(), Some(0));
    assert_eq!(driven.world.desktop.titles_shown(), ["One"]);
    press(&mut driven.world, &[KEY_LEFTALT, KEY_LEFTSHIFT], KEY_GRAVE);
    assert_eq!(driven.works_in(), Some(1));
}

#[test]
fn windowds_own_list_goes_to_a_window_of_another_desktop_too_and_has_none_minimized() {
    let mut world = World::one_screen();
    let first = titled(&mut world, "One");
    chord(&mut world, &SUPER_CTRL, KEY_D);
    let programs: [Program; 2] = ["Two", "Three"].map(|title| titled(&mut world, title));
    let switcher = Switcher { desktops: Reach::All, minimized: false, ..Switcher::default() };
    goes_through(&mut world, switcher);
    world.ask(&programs[0], |client| client.minimize().unwrap());
    world.settle();
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert!(active(&mut world, &first));
    assert_eq!(world.desktop.titles_shown(), ["One"]);
}

#[test]
fn a_switch_that_is_held_ends_at_the_window_it_had_come_to_as_the_choice_changes() {
    let mut driven = Driven::with(&["One", "Two", "Three"]);
    driven.world.ask(&driven.programs[1], |client| client.minimize().unwrap());
    driven.answers();
    // It has come to the minimized one, which is the last, as that is left
    // out from the next switch on.
    driven.alt(true);
    driven.world.key(KEY_LEFTSHIFT, true);
    driven.world.tap(KEY_TAB);
    driven.world.key(KEY_LEFTSHIFT, false);
    let none = Switcher { minimized: false, ..Switcher::default() };
    goes_through(&mut driven.world, none);
    driven.alt(false);
    assert_eq!(driven.works_in(), Some(1));
    driven.world.ask(&driven.programs[1], |client| client.minimize().unwrap());
    driven.answers();
    press(&mut driven.world, &[KEY_LEFTALT, KEY_LEFTSHIFT], KEY_TAB);
    assert_eq!(driven.works_in(), Some(0));
}
