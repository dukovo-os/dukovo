// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program that has the desktop's keys too while its window has the
//! keyboard ([`crate::given_keys`]): which keys it has, for how long, and
//! which never.

use input::abi::{
    KEY_BRIGHTNESSUP, KEY_CAPSLOCK, KEY_D, KEY_DELETE, KEY_E, KEY_ESC, KEY_F2, KEY_L, KEY_LEFTALT,
    KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_N, KEY_R, KEY_S, KEY_T, KEY_TAB, KEY_VOLUMEUP,
};
use window_frame::consent::Spot;
use window_protocols::shell::Key;
use window_test::Heard;

use super::desks::{active, chord};
use super::desktopd::{Desktopd, titled};
use super::shell_windows::told;
use super::shortcuts::proposes;
use super::who::app;
use super::{Program, World};
use crate::keys::Chord;
use crate::screen_link::Step;

const GLOBAL: &str = "zwp_keyboard_shortcuts_inhibit_manager_v1";

/// Has `program` ask for every key, or give them back.
fn asks(world: &mut World, program: &Program, whole: bool) {
    world.ask(program, move |client| {
        client.have_every_key(whole).unwrap();
        client.caught_up().unwrap();
    });
    world.settle();
}

/// A program whose window has the keyboard and that asked for every key.
fn that_asked(world: &mut World) -> Program {
    let program = titled(world, "Keys");
    asks(world, &program, true);
    told(world, &program);
    program
}

/// The keys the program heard since it was last asked, and whether each went
/// down.
fn keys(world: &mut World, program: &Program) -> Vec<(u16, bool)> {
    let heard = told(world, program).into_iter();
    heard
        .filter_map(|heard| match heard {
            Heard::Key { code, pressed } => Some((code as u16, pressed)),
            _ => None,
        })
        .collect()
}

/// Whether the program heard the key `key` go down or up since it was last
/// asked.
fn hears(world: &mut World, program: &Program, key: u16) -> bool {
    keys(world, program).iter().any(|(code, _)| *code == key)
}

/// What a program hears of `key` pressed with `held` held if it has it all.
fn whole(held: &[u16], key: u16) -> Vec<(u16, bool)> {
    let down = held.iter().chain([&key]).map(|code| (*code, true));
    let up = [key].into_iter().chain(held.iter().rev().copied()).map(|code| (code, false));
    down.chain(up).collect()
}

#[test]
fn a_program_that_asks_has_each_key_of_the_desktop_s_down_and_up_until_it_gives_them_back() {
    let mut world = World::one_screen();
    world.desktop.serve_a_screen_session();
    let other = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let program = that_asked(&mut world);
    let chords: [(&[u16], u16); 8] = [
        (&[KEY_LEFTMETA], KEY_S),
        (&[KEY_LEFTMETA], KEY_D),
        (&[KEY_LEFTMETA], KEY_L),
        (&[KEY_LEFTALT], KEY_TAB),
        (&[KEY_LEFTMETA, KEY_LEFTCTRL], KEY_D),
        (&[KEY_LEFTCTRL, KEY_LEFTALT], KEY_T),
        (&[], KEY_VOLUMEUP),
        (&[], KEY_LEFTMETA),
    ];
    for (held, key) in chords {
        chord(&mut world, held, key);
        assert_eq!(keys(&mut world, &program), whole(held, key), "{held:?} {key}");
    }
    assert!(desktopd.pressed(&mut world).is_empty() && !world.desktop.shows_a_panel());
    assert!(world.desktop.asked().is_empty() && active(&mut world, &program));
    asks(&mut world, &program, false);
    chord(&mut world, &[KEY_LEFTMETA], KEY_S);
    assert!(!hears(&mut world, &program, KEY_S));
    assert_eq!(desktopd.pressed(&mut world)[0].key, Key::Menu);
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert!(active(&mut world, &other));
}

#[test]
fn a_key_that_is_down_as_the_program_gives_the_keys_back_goes_up_at_it() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let program = that_asked(&mut world);
    world.key(KEY_LEFTMETA, true);
    world.key(KEY_S, true);
    asks(&mut world, &program, false);
    world.key(KEY_S, false);
    world.key(KEY_LEFTMETA, false);
    world.settle();
    assert_eq!(keys(&mut world, &program), whole(&[KEY_LEFTMETA], KEY_S));
    // One whose press the desktop had is not the program's to hear go up.
    world.key(KEY_LEFTMETA, true);
    world.key(KEY_S, true);
    asks(&mut world, &program, true);
    world.key(KEY_S, false);
    world.key(KEY_LEFTMETA, false);
    world.settle();
    assert!(!hears(&mut world, &program, KEY_S));
    assert_eq!(desktopd.pressed(&mut world).len(), 1);
}

#[test]
fn what_a_person_gets_out_of_trouble_with_is_no_program_s_whatever_it_asks() {
    let mut world = World::one_screen();
    world.desktop.serve_a_screen_session();
    let program = that_asked(&mut world);
    let ctrl_alt = [KEY_LEFTCTRL, KEY_LEFTALT];
    for (held, key) in [
        (&ctrl_alt[..], KEY_DELETE),
        (&ctrl_alt[..], KEY_F2),
        (&[KEY_LEFTMETA], KEY_ESC),
        (&[KEY_LEFTCTRL, KEY_LEFTALT, KEY_LEFTSHIFT], KEY_R),
    ] {
        chord(&mut world, held, key);
        assert!(!hears(&mut world, &program, key), "{key}");
    }
    assert!(world.desktop.asked().contains(&Chord::Console(2)));
}

#[test]
fn super_and_escape_give_the_desktop_its_keys_back_until_the_program_asks_anew() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let program = that_asked(&mut world);
    chord(&mut world, &[KEY_LEFTMETA], KEY_S);
    assert!(hears(&mut world, &program, KEY_S) && desktopd.pressed(&mut world).is_empty());
    chord(&mut world, &[KEY_LEFTMETA], KEY_ESC);
    keys(&mut world, &program);
    chord(&mut world, &[KEY_LEFTMETA], KEY_S);
    assert!(!hears(&mut world, &program, KEY_S));
    assert_eq!(desktopd.pressed(&mut world)[0].key, Key::Menu);
    asks(&mut world, &program, false);
    asks(&mut world, &program, true);
    chord(&mut world, &[KEY_LEFTMETA], KEY_S);
    assert!(hears(&mut world, &program, KEY_S) && desktopd.pressed(&mut world).is_empty());
}

#[test]
fn the_keys_are_the_program_s_only_while_its_window_has_the_keyboard() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let program = that_asked(&mut world);
    let other = titled(&mut world, "Letter");
    keys(&mut world, &program);
    chord(&mut world, &[KEY_LEFTMETA], KEY_S);
    assert_eq!(desktopd.pressed(&mut world).len(), 1);
    assert!(!hears(&mut world, &program, KEY_S));
    drop(other);
    world.settle();
    chord(&mut world, &[KEY_LEFTMETA], KEY_S);
    assert!(desktopd.pressed(&mut world).is_empty());
    assert!(hears(&mut world, &program, KEY_S));
}

#[test]
fn on_a_locked_screen_no_program_has_the_desktop_s_keys() {
    let mut world = World::one_screen();
    world.desktop.serve_a_screen_session();
    let program = that_asked(&mut world);
    let now = world.now();
    world.desktop.lock(true, now);
    chord(&mut world, &[], KEY_BRIGHTNESSUP);
    assert_eq!(world.desktop.asked(), [Chord::Brightness(Step::Up)]);
    assert!(!hears(&mut world, &program, KEY_BRIGHTNESSUP));
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert!(!hears(&mut world, &program, KEY_TAB));
}

#[test]
fn a_card_that_waits_for_a_key_has_it_before_a_program_that_asked() {
    let mut world = World::one_screen();
    let program = that_asked(&mut world);
    let (notes, shortcuts) = proposes(&mut world);
    world.answers(Spot::Button(1));
    chord(&mut world, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_E);
    assert!(!hears(&mut world, &program, KEY_E));
    world.answers(Spot::Button(0));
    world.settle();
    world.ask(&notes, |client| client.caught_up().unwrap());
    assert_eq!(shortcuts.told().len(), 1);
    // The app's key is the program's too, while the program asks for it.
    chord(&mut world, &[KEY_LEFTCTRL, KEY_LEFTALT], KEY_E);
    assert_eq!(keys(&mut world, &program), whole(&[KEY_LEFTCTRL, KEY_LEFTALT], KEY_E));
}

#[test]
fn the_screen_reader_s_keys_stay_the_reader_s() {
    let mut world = World::one_screen();
    let program = that_asked(&mut world);
    let reader = world.reads();
    chord(&mut world, &[KEY_CAPSLOCK], KEY_T);
    assert_eq!(keys(&mut world, &program), []);
    chord(&mut world, &[KEY_LEFTMETA], KEY_N);
    assert_eq!(keys(&mut world, &program), whole(&[KEY_LEFTMETA], KEY_N));
    drop(reader);
}

#[test]
fn a_program_in_a_sandbox_is_not_offered_the_keys() {
    let mut world = World::one_screen();
    let own = world.program();
    let app = world.program_as(app("org.example.notes"));
    let offered = |world: &mut World, program: &Program| {
        world.ask(program, |client| client.offered().iter().any(|name| name == GLOBAL))
    };
    assert!(offered(&mut world, &own));
    assert!(!offered(&mut world, &app));
}
