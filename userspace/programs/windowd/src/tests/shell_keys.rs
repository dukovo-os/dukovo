// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keys that are the desktop's own (`dukovo_shell_keys_v1`): which go
//! to desktopd, and which are windowd's at every point at which desktopd
//! is not there or hangs.

use input::abi::{
    BTN_LEFT, KEY_1, KEY_9, KEY_A, KEY_B, KEY_C, KEY_D, KEY_E, KEY_ENTER, KEY_ESC, KEY_F4, KEY_F9,
    KEY_GRAVE, KEY_J, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_N, KEY_S, KEY_SPACE,
    KEY_T, KEY_TAB, KEY_U, KEY_W, KEY_X, KEY_Y,
};
use window_frame::consent::Spot;
use window_protocols::client::ShellTold as Told;
use window_protocols::shell::{Key, ScreenId};
use window_test::Heard;

use super::desks::{active, chord};
use super::desktopd::{Desktopd, started, titled};
use super::direct::fills;
use super::laid::settings;
use super::moving::{Shot, is_at_rest};
use super::shell_windows::told;
use super::shortcuts::proposes;
use super::{Program, World, framed};
use crate::shell_protocol::HANGS_NS;

const SUPER: &[u16] = &[KEY_LEFTMETA];
const SUPER_SHIFT: &[u16] = &[KEY_LEFTMETA, KEY_LEFTSHIFT];

/// The keys desktopd was sent since this was last asked, each with its
/// number.
fn sent(world: &mut World, desktopd: &Desktopd) -> Vec<(Key, i32)> {
    desktopd.pressed(world).iter().map(|pressed| (pressed.key, pressed.number)).collect()
}

/// Presses and lets go of Super alone.
fn tap_super(world: &mut World) {
    world.tap(KEY_LEFTMETA);
}

/// Whether windowd's own list of the windows shows.
fn lists(world: &World) -> bool {
    world.desktop.shows_a_panel()
}

/// Puts the list away.
fn put_away(world: &mut World) {
    assert!(lists(world));
    world.tap(KEY_ESC);
    assert!(!lists(world));
}

/// Has `ns` pass on the desktop's clock, and does what is due then.
fn pass(world: &mut World, ns: u64) {
    world.kernel.borrow_mut().pass(ns);
    world.turn();
}

#[test]
fn each_key_of_the_desktop_s_goes_to_desktopd_and_to_no_program() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    told(&mut world, &program);
    tap_super(&mut world);
    for key in [KEY_S, KEY_X, KEY_1, KEY_9, KEY_T, KEY_B, KEY_N, KEY_E] {
        chord(&mut world, SUPER, key);
    }
    chord(&mut world, SUPER_SHIFT, KEY_1 + 1);
    chord(&mut world, SUPER, KEY_W);
    chord(&mut world, SUPER_SHIFT, KEY_W);
    chord(&mut world, SUPER, KEY_TAB);
    let sent = sent(&mut world, &desktopd);
    let expected = [
        (Key::Menu, 0),
        (Key::Menu, 0),
        (Key::OrbMenu, 0),
        (Key::App, 1),
        (Key::App, 9),
        (Key::Taskbar, 0),
        (Key::Area, 0),
        (Key::Center, 0),
        (Key::Files, 0),
        (Key::NewWindow, 2),
        (Key::Spread, 0),
        (Key::SpreadApp, 0),
        (Key::Overview, 0),
    ];
    assert_eq!(sent, expected);
    assert!(!lists(&world));
    // The program hears the keys that change others, and none of these.
    let codes = told(&mut world, &program).into_iter().filter_map(|heard| match heard {
        Heard::Key { code, .. } => Some(code as u16),
        _ => None,
    });
    let codes: Vec<u16> = codes.collect();
    assert!(!codes.is_empty());
    assert!(codes.iter().all(|code| [KEY_LEFTMETA, KEY_LEFTSHIFT].contains(code)), "{codes:?}");
}

#[test]
fn without_desktopd_super_shows_the_list_and_the_other_keys_are_the_program_s() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    // One that has asked for no keys takes none.
    let desktopd = started(&mut world);
    let _shell = world.ask(&desktopd, |client| client.is_the_desktop().unwrap());
    told(&mut world, &program);
    for key in [KEY_S, KEY_X, KEY_1, KEY_T, KEY_B, KEY_N, KEY_W, KEY_TAB, KEY_SPACE] {
        chord(&mut world, SUPER, key);
        let pressed = Heard::Key { code: key.into(), pressed: true };
        assert!(told(&mut world, &program).contains(&pressed), "{key}");
        assert!(!lists(&world));
    }
    tap_super(&mut world);
    put_away(&mut world);
}

#[test]
fn four_fingers_tapped_are_the_key_of_the_center_and_nothing_without_desktopd() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    told(&mut world, &program);
    let tap = |world: &mut World| {
        let now = world.now();
        world.desktop.four_tapped(now);
    };
    tap(&mut world);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Center, 0)]);
    desktopd.program.ends(&mut world);
    tap(&mut world);
    assert_eq!(told(&mut world, &program), []);
    assert!(!lists(&world));
}

#[test]
fn alt_and_f4_closes_a_window_and_is_the_desktop_s_while_none_has_the_keyboard() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    told(&mut world, &program);
    chord(&mut world, &[KEY_LEFTALT], KEY_F4);
    assert!(told(&mut world, &program).contains(&Heard::Close));
    assert_eq!(sent(&mut world, &desktopd), []);
    chord(&mut world, SUPER, KEY_D);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Desk, 0)]);
    chord(&mut world, &[KEY_LEFTALT], KEY_F4);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Leave, 0)]);
    assert!(!told(&mut world, &program).contains(&Heard::Close));
}

#[test]
fn a_key_comes_with_the_screen_of_the_window_that_has_the_keyboard_or_of_the_pointer() {
    let mut world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let desktopd = Desktopd::on(&mut world);
    let outputs = world.ask(&desktopd.program, |client| client.outputs());
    let on = |world: &mut World| {
        chord(world, SUPER, KEY_S);
        let screen = desktopd.pressed(world).remove(0).screen;
        outputs.iter().position(|output| ScreenId::from(output) == screen)
    };
    assert_eq!(on(&mut world), Some(0));
    super::screens::to_second(&mut world);
    assert_eq!(on(&mut world), Some(1));
    let _program = titled(&mut world, "Letter");
    assert_eq!(on(&mut world), Some(1));
    chord(&mut world, &[KEY_LEFTMETA, KEY_LEFTSHIFT], KEY_LEFT);
    assert_eq!(on(&mut world), Some(0));
}

#[test]
fn a_key_that_desktopd_answers_in_time_is_its_alone() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    tap_super(&mut world);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Menu, 0)]);
    pass(&mut world, 3 * HANGS_NS);
    assert!(!lists(&world));
    assert_eq!(world.desktop.desktopd_owes_since(), None);
}

#[test]
fn a_key_that_desktopd_does_not_answer_within_a_second_shows_the_list_once() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    world.settle();
    let at = world.now();
    tap_super(&mut world);
    assert_eq!(world.desktop.desktopd_owes_since(), Some(at));
    let due = world.desktop.due(at).unwrap();
    assert!(due <= at + HANGS_NS);
    world.settle();
    assert!(!lists(&world), "a second has not passed");
    let left = at + HANGS_NS - world.now();
    pass(&mut world, left);
    put_away(&mut world);
    pass(&mut world, 2 * HANGS_NS);
    assert!(!lists(&world), "the key did what it does once");
    // It is as gone until it answers: Super is windowd's, and the others
    // are the program's.
    tap_super(&mut world);
    put_away(&mut world);
    chord(&mut world, SUPER, KEY_S);
    assert!(!lists(&world));
    // It answers, and the keys are its own again.
    assert_eq!(sent(&mut world, &desktopd), [(Key::Menu, 0)]);
    tap_super(&mut world);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Menu, 0)]);
    pass(&mut world, 2 * HANGS_NS);
    assert!(!lists(&world));
}

#[test]
fn an_answer_to_a_ping_from_before_the_key_does_not_speak_for_the_key() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    // The first key's ping is under way as Super is tapped.
    chord(&mut world, SUPER, KEY_X);
    let at = world.now();
    tap_super(&mut world);
    desktopd.catches_up(&mut world);
    let pings = desktopd.shell.told();
    let [.., Told::Ping(serial)] = &pings[..] else { panic!("{pings:?}") };
    desktopd.shell.pong(*serial).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!(world.desktop.desktopd_owes_since(), Some(at), "it is asked again for the key");
    let left = at + HANGS_NS - world.now();
    pass(&mut world, left);
    put_away(&mut world);
}

/// A desktopd that was sent Super and has not answered.
fn that_owes_a_key(world: &mut World) -> Desktopd {
    let desktopd = Desktopd::on(world);
    tap_super(world);
    desktopd.catches_up(world);
    assert!(!lists(world));
    desktopd
}

#[test]
fn a_key_that_waits_as_desktopd_ends_shows_the_list_at_once() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = that_owes_a_key(&mut world);
    drop(desktopd);
    world.settle();
    put_away(&mut world);
    pass(&mut world, 2 * HANGS_NS);
    assert!(!lists(&world));
}

#[test]
fn super_is_windowd_s_at_each_point_until_a_desktopd_that_started_again_takes_the_keys() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    drop(Desktopd::on(&mut world));
    world.settle();
    let own = |world: &mut World, when: &str| {
        tap_super(world);
        assert!(lists(world), "{when}");
        put_away(world);
    };
    own(&mut world, "it is gone");
    let program = started(&mut world);
    world.settle();
    own(&mut world, "it is connected");
    let shell = world.ask(&program, |client| client.is_the_desktop().unwrap());
    own(&mut world, "it has bound its object");
    let windows = shell.windows().unwrap();
    world.settle();
    own(&mut world, "it is told of the windows");
    let keys = shell.keys().unwrap();
    let desktopd = Desktopd { program, shell, windows, keys };
    desktopd.catches_up(&mut world);
    tap_super(&mut world);
    assert!(!lists(&world));
    assert_eq!(sent(&mut world, &desktopd), [(Key::Menu, 0)]);
    // It gives them back.
    let Desktopd { program, shell: _shell, keys, .. } = desktopd;
    drop(keys);
    world.ask(&program, |client| client.caught_up().unwrap());
    own(&mut world, "it has let the keys go");
}

#[test]
fn a_desktopd_that_starts_while_a_key_waits_does_not_take_it_with_it() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let _before = that_owes_a_key(&mut world);
    let desktopd = Desktopd::on(&mut world);
    put_away(&mut world);
    assert_eq!(sent(&mut world, &desktopd), []);
    tap_super(&mut world);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Menu, 0)]);
}

#[test]
fn super_puts_away_the_list_that_shows_and_a_key_that_is_no_super_alone_is_none() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    tap_super(&mut world);
    assert!(lists(&world));
    let desktopd = Desktopd::on(&mut world);
    assert!(lists(&world));
    tap_super(&mut world);
    assert!(!lists(&world));
    assert_eq!(sent(&mut world, &desktopd), []);
    chord(&mut world, SUPER, KEY_A);
    assert_eq!(sent(&mut world, &desktopd), []);
    assert!(active(&mut world, &program));
}

#[test]
fn a_key_that_the_person_chooses_for_an_app_is_not_desktopd_s() {
    let mut world = World::one_screen();
    let desktopd = Desktopd::on(&mut world);
    let (_notes, _shortcuts) = proposes(&mut world);
    chord(&mut world, SUPER, KEY_1);
    assert_eq!(sent(&mut world, &desktopd), [(Key::App, 1)], "the card asks for no key yet");
    world.answers(Spot::Button(1));
    chord(&mut world, SUPER, KEY_1);
    chord(&mut world, SUPER, KEY_S);
    assert_eq!(sent(&mut world, &desktopd), []);
}

#[test]
fn a_key_that_waits_as_the_screen_locks_shows_no_list() {
    let mut world = World::one_screen();
    let _program = titled(&mut world, "Letter");
    let desktopd = that_owes_a_key(&mut world);
    let now = world.now();
    world.desktop.lock(true, now);
    drop(desktopd);
    world.settle();
    world.desktop.lock(false, now);
    assert!(!lists(&world));
}

#[test]
fn a_locked_session_s_keys_are_not_desktopd_s() {
    let mut world = World::one_screen();
    let _program: Program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let now = world.now();
    world.desktop.lock(true, now);
    chord(&mut world, SUPER, KEY_S);
    assert_eq!(sent(&mut world, &desktopd), []);
}

#[test]
fn what_is_typed_after_a_button_s_key_is_the_window_s_that_comes_forward() {
    let mut world = World::one_screen();
    let [letter, notes] = ["Letter", "Notes"].map(|title| titled(&mut world, title));
    let desktopd = Desktopd::on(&mut world);
    let first = desktopd.window(&mut world, 0).id;
    chord(&mut world, SUPER, KEY_1);
    world.tap(KEY_A);
    let typed = |world: &mut World, program| {
        let heard = told(world, program);
        heard
            .iter()
            .filter(|heard| matches!(heard, Heard::Key { code, .. } if *code == u32::from(KEY_A)))
            .count()
    };
    assert_eq!(typed(&mut world, &notes), 0);
    let serial = desktopd.pressed(&mut world)[0].serial;
    desktopd.windows.activate(first, serial).unwrap();
    desktopd.catches_up(&mut world);
    assert_eq!([&letter, &notes].map(|program| typed(&mut world, program)), [2, 0]);
}

/// Which of `keys` the window of `program` hears pressed with Super held.
fn hears(world: &mut World, program: &Program, keys: &[u16]) -> Vec<u16> {
    told(world, program);
    let mut heard = Vec::new();
    for key in keys {
        chord(world, SUPER, *key);
        let pressed = Heard::Key { code: (*key).into(), pressed: true };
        if told(world, program).contains(&pressed) {
            heard.push(*key);
        }
    }
    heard
}

#[test]
fn a_key_the_person_changed_acts_and_the_one_before_is_the_program_s() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let changed = r#"{"keys": {"changed": {"search": "Super+U", "app": "Super+Alt+1"}}}"#;
    world.desktop.set(&settings(changed)).unwrap();
    assert_eq!(hears(&mut world, &program, &[KEY_S, KEY_1]), [KEY_S, KEY_1]);
    chord(&mut world, SUPER, KEY_U);
    chord(&mut world, SUPER, KEY_T);
    chord(&mut world, &[KEY_LEFTMETA, KEY_LEFTALT], KEY_1 + 1);
    let expected = [(Key::Menu, 0), (Key::Taskbar, 0), (Key::App, 2)];
    assert_eq!(sent(&mut world, &desktopd), expected);
}

#[test]
fn a_key_that_is_changed_back_is_the_desktop_s_again() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    world.desktop.set(&settings(r#"{"keys": {"changed": {"search": "Super+U"}}}"#)).unwrap();
    world.desktop.set(&settings("{}")).unwrap();
    assert_eq!(hears(&mut world, &program, &[KEY_U]), [KEY_U]);
    chord(&mut world, SUPER, KEY_S);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Menu, 0)]);
}

#[test]
fn super_alone_opens_nothing_once_it_is_turned_off() {
    let mut world = World::one_screen();
    let off = r#"{"keys": {"changed": {"super_menu": ""}}}"#;
    world.desktop.set(&settings(off)).unwrap();
    tap_super(&mut world);
    assert!(!lists(&world));
    let desktopd = Desktopd::on(&mut world);
    tap_super(&mut world);
    assert_eq!(sent(&mut world, &desktopd), []);
    chord(&mut world, SUPER, KEY_S);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Menu, 0)]);
}

#[test]
fn a_key_of_the_person_s_own_goes_to_desktopd_with_its_place_and_is_never_a_program_s() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let own = r#"{"keys": {"own": [{"keys": "Super+D", "launcher": "a"},
        {"keys": "Super+U", "launcher": "terminal"}]}}"#;
    let mut laid = crate::settings::Settings::default();
    let whose = settings_file::desktop::Whose::Person;
    assert_eq!(laid.lay("own", own, whose).len(), 1, "`clear` has Super+D");
    world.desktop.set(&laid).unwrap();
    assert_eq!(hears(&mut world, &program, &[KEY_U, KEY_S]), [KEY_S]);
    let desktopd = Desktopd::on(&mut world);
    assert!(hears(&mut world, &program, &[KEY_U]).is_empty());
    assert_eq!(sent(&mut world, &desktopd), [(Key::Own, 2)]);
}

/// Which of the programs' windows the person works in.
fn in_front(world: &mut World, programs: [&Program; 2]) -> [bool; 2] {
    programs.map(|program| active(world, program))
}

#[test]
fn a_list_of_windows_is_held_by_the_keys_that_opened_it_whichever_way_they_go() {
    let mut world = World::one_screen();
    let [first, second] = ["First", "Second"].map(|title| titled(&mut world, title));
    let changed = r#"{"keys": {"changed": {"switch": "Super+Tab", "overview": ""}}}"#;
    world.desktop.set(&settings(changed)).unwrap();
    // The way back is as built still, with Alt.
    let ways: [(&[u16], u16); 2] =
        [(&[KEY_LEFTALT, KEY_LEFTSHIFT], KEY_LEFTALT), (&[KEY_LEFTMETA], KEY_LEFTMETA)];
    for (at, (held, holds)) in ways.into_iter().enumerate() {
        for key in held {
            world.key(*key, true);
        }
        world.tap(KEY_TAB);
        assert!(lists(&world), "{held:?}");
        for key in held.iter().filter(|key| **key != holds) {
            world.key(*key, false);
            assert!(lists(&world), "{key}");
        }
        world.key(holds, false);
        world.settle();
        assert!(!lists(&world), "{held:?}");
        assert_eq!(in_front(&mut world, [&first, &second]), [at == 0, at == 1]);
    }
}

#[test]
fn a_list_that_a_key_alone_opens_stays_until_the_person_chooses() {
    let mut world = World::one_screen();
    let [first, second] = ["First", "Second"].map(|title| titled(&mut world, title));
    world.desktop.set(&settings(r#"{"keys": {"changed": {"switch": "F9"}}}"#)).unwrap();
    world.tap(KEY_F9);
    assert!(lists(&world));
    world.tap(KEY_LEFTALT);
    assert!(lists(&world));
    world.tap(KEY_ENTER);
    world.settle();
    assert!(!lists(&world));
    assert_eq!(in_front(&mut world, [&first, &second]), [true, false]);
    // The key again goes on to the next.
    world.tap(KEY_F9);
    world.tap(KEY_F9);
    world.tap(KEY_ENTER);
    world.settle();
    assert_eq!(in_front(&mut world, [&first, &second]), [true, false]);
}

/// The keys that `program` was sent since this was last asked, but for those
/// that change others.
fn typed(world: &mut World, program: &Program) -> Vec<u16> {
    let heard = told(world, program).into_iter().filter_map(|heard| match heard {
        Heard::Key { code, .. } => Some(code as u16),
        _ => None,
    });
    heard.filter(|code| ![KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_LEFTALT].contains(code)).collect()
}

#[test]
fn a_view_s_key_that_desktopd_does_not_answer_is_the_list_for_super_w_and_nothing_for_the_others() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let views = [(SUPER, KEY_W), (SUPER_SHIFT, KEY_W), (SUPER, KEY_TAB)];
    for (at, (held, key)) in views.into_iter().enumerate() {
        chord(&mut world, held, key);
        assert!(!lists(&world));
        pass(&mut world, HANGS_NS);
        assert_eq!(lists(&world), at == 0, "{key}");
        if at == 0 {
            put_away(&mut world);
        }
        // From then on it hangs, and they are so at once.
        chord(&mut world, held, key);
        assert_eq!(lists(&world), at == 0, "{key}");
        if at == 0 {
            put_away(&mut world);
        }
        assert_eq!(sent(&mut world, &desktopd).len(), 1);
    }
    assert_eq!(typed(&mut world, &program), Vec::<u16>::new());
}

#[test]
fn super_and_space_held_looks_through_the_windows_until_either_key_is_let_go() {
    for first in [KEY_SPACE, KEY_LEFTMETA] {
        let mut world = World::one_screen();
        let program = titled(&mut world, "Letter");
        let desktopd = Desktopd::on(&mut world);
        let before = Shot::of(&mut world, 0);
        told(&mut world, &program);
        let at = world.now();
        world.key(KEY_LEFTMETA, true);
        world.key(KEY_SPACE, true);
        assert_eq!(world.desktop.due(world.now()), Some(at + 300_000_000));
        pass(&mut world, 280_000_000);
        assert_eq!(before, Shot::of(&mut world, 0));
        pass(&mut world, 30_000_000);
        world.settle();
        assert_ne!(before, Shot::of(&mut world, 0));
        world.key(first, false);
        world.settle();
        assert_eq!(before, Shot::of(&mut world, 0));
        world.key(if first == KEY_SPACE { KEY_LEFTMETA } else { KEY_SPACE }, false);
        is_at_rest(&mut world);
        assert_eq!(before, Shot::of(&mut world, 0));
        assert_eq!((sent(&mut world, &desktopd), lists(&world)), (Vec::new(), false));
        assert_eq!(typed(&mut world, &program), Vec::<u16>::new());
    }
}

#[test]
fn no_view_opens_over_a_window_that_the_pointer_has_hold_of() {
    let mut world = World::one_screen();
    let _letter = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    sent(&mut world, &desktopd);
    let (_, (left, top)) = framed((320, 200));
    world.point(left + 60, top + 12);
    world.button(BTN_LEFT, true);
    world.point(left + 80, top + 32);
    chord(&mut world, SUPER, KEY_W);
    chord(&mut world, SUPER, KEY_TAB);
    chord(&mut world, SUPER, KEY_N);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Center, 0)]);
    world.button(BTN_LEFT, false);
    chord(&mut world, SUPER, KEY_W);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Spread, 0)]);
}

#[test]
fn the_views_and_the_look_through_the_windows_follow_the_keys_that_the_person_chose() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    let changed = r#"{"keys": {"changed": {"spread": "Super+U", "spread_app": "",
        "overview": "Super+Alt+U", "look_through": "Super+J", "center": "Super+Y"}}}"#;
    world.desktop.set(&settings(changed)).unwrap();
    let before = [KEY_W, KEY_TAB, KEY_SPACE, KEY_N];
    assert_eq!(hears(&mut world, &program, &before), before);
    chord(&mut world, SUPER_SHIFT, KEY_W);
    assert_eq!(typed(&mut world, &program), [KEY_W; 2]);
    chord(&mut world, &[KEY_LEFTMETA, KEY_LEFTALT], KEY_U);
    chord(&mut world, SUPER, KEY_Y);
    chord(&mut world, SUPER, KEY_U);
    let expected = [(Key::Overview, 0), (Key::Center, 0), (Key::Spread, 0)];
    assert_eq!(sent(&mut world, &desktopd), expected);
    let still = Shot::of(&mut world, 0);
    world.key(KEY_LEFTMETA, true);
    world.key(KEY_J, true);
    pass(&mut world, 310_000_000);
    world.settle();
    assert_ne!(still, Shot::of(&mut world, 0));
    world.key(KEY_J, false);
    world.settle();
    assert_eq!(still, Shot::of(&mut world, 0));
    world.key(KEY_LEFTMETA, false);
    // One that desktopd does not answer is the list as with the key before.
    chord(&mut world, SUPER, KEY_U);
    pass(&mut world, HANGS_NS);
    assert!(lists(&world));
    assert_eq!(typed(&mut world, &program), Vec::<u16>::new());
}

#[test]
fn super_and_space_tapped_does_nothing_and_reaches_no_program() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let desktopd = Desktopd::on(&mut world);
    told(&mut world, &program);
    chord(&mut world, SUPER, KEY_SPACE);
    let before = Shot::of(&mut world, 0);
    pass(&mut world, 400_000_000);
    assert_eq!(before, Shot::of(&mut world, 0));
    assert_eq!((sent(&mut world, &desktopd), lists(&world)), (Vec::new(), false));
    assert_eq!(typed(&mut world, &program), Vec::<u16>::new());
}

#[test]
fn a_look_through_the_windows_ends_as_the_session_locks_or_another_key_or_another_session_comes() {
    let ends: [fn(&mut World); 3] = [
        |world| {
            let now = world.now();
            world.desktop.lock(true, now);
            world.desktop.lock(false, now);
        },
        |world| {
            world.kernel.borrow_mut().lend(false);
            world.hear_layer();
            world.settle();
            world.kernel.borrow_mut().lend(true);
            world.hear_layer();
        },
        |world| world.tap(KEY_C),
    ];
    for (at, ends) in ends.into_iter().enumerate() {
        let mut world = World::one_screen();
        let _program = titled(&mut world, "Letter");
        let _desktopd = Desktopd::on(&mut world);
        let before = Shot::of(&mut world, 0);
        for held in [false, true] {
            world.key(KEY_LEFTMETA, true);
            world.key(KEY_SPACE, true);
            if held {
                pass(&mut world, 310_000_000);
                world.settle();
                assert_ne!(before, Shot::of(&mut world, 0), "{at}");
            }
            ends(&mut world);
            pass(&mut world, 400_000_000);
            world.settle();
            assert_eq!(before, Shot::of(&mut world, 0), "{at} {held}");
            world.key(KEY_SPACE, false);
            world.key(KEY_LEFTMETA, false);
        }
    }
}

#[test]
fn a_full_screen_window_that_has_the_pointer_to_itself_keeps_the_views_away() {
    let mut world = World::one_screen();
    let game = world.program();
    fills(&mut world, &game, 7);
    let desktopd = Desktopd::on(&mut world);
    let presses = |world: &mut World| {
        chord(world, SUPER, KEY_W);
        chord(world, SUPER_SHIFT, KEY_W);
        chord(world, SUPER, KEY_TAB);
        world.key(KEY_LEFTMETA, true);
        world.key(KEY_SPACE, true);
        pass(world, 400_000_000);
        world.settle();
        let shot = Shot::of(world, 0);
        world.key(KEY_SPACE, false);
        world.key(KEY_LEFTMETA, false);
        world.settle();
        shot
    };
    let looked = presses(&mut world);
    assert_eq!(sent(&mut world, &desktopd).len(), 3);
    let before = Shot::of(&mut world, 0);
    assert_ne!(before, looked);
    world.ask(&game, |client| client.lock(false)).unwrap();
    world.heard(&game, |heard| *heard == Heard::Locked(true));
    told(&mut world, &game);
    assert_eq!(before, presses(&mut world));
    assert_eq!((sent(&mut world, &desktopd), lists(&world)), (Vec::new(), false));
    assert_eq!(typed(&mut world, &game), Vec::<u16>::new());
    // Alt and Tab is how the person gets away from it.
    let _other = titled(&mut world, "Letter");
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert!(active(&mut world, &game));
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert!(!active(&mut world, &game));
    chord(&mut world, SUPER, KEY_W);
    assert_eq!(sent(&mut world, &desktopd), [(Key::Spread, 0)]);
}

#[test]
fn without_desktopd_alt_and_the_key_above_tab_is_the_program_s() {
    let mut world = World::one_screen();
    let program = titled(&mut world, "Letter");
    let _other = titled(&mut world, "Notes");
    chord(&mut world, &[KEY_LEFTALT], KEY_TAB);
    assert!(active(&mut world, &program));
    told(&mut world, &program);
    chord(&mut world, &[KEY_LEFTALT], KEY_GRAVE);
    assert_eq!(typed(&mut world, &program), [KEY_GRAVE; 2]);
    assert!(active(&mut world, &program));
}
