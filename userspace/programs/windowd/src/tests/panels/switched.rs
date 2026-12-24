// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A switch between the windows by Alt+Tab and by Alt with the key above
//! Tab, while desktopd takes the keys: what a quick one does, when desktopd's
//! panel is asked for, where every key goes on the way, and what becomes of a
//! switch that ends, or that desktopd ends or hangs in the middle of.

use input::abi::{
    BTN_LEFT, KEY_A, KEY_B, KEY_ESC, KEY_GRAVE, KEY_J, KEY_LEFT, KEY_LEFTALT, KEY_LEFTMETA,
    KEY_LEFTSHIFT, KEY_RIGHT, KEY_TAB,
};
use smithay::desktop::Window;
use window_protocols::client::ShellWindow;
use window_protocols::shell::{Key, Phase, state};
use window_test::Heard;

use super::driven::{Driven, heard_by};
use crate::settings::{Locale, Settings};
use crate::tests::World;
use crate::tests::desks::SUPER_CTRL;
use crate::tests::laid::settings;
use crate::tests::moving::press;

const SWITCH: Key = Key::Switch;

/// A desktopd, and windows of which the person works in `Three` and used
/// `Two` before it.
fn with_three() -> Driven {
    let mut driven = Driven::with(&["One", "Two", "Three"]);
    assert_eq!(driven.works_in(), Some(2));
    for at in 0..3 {
        driven.typed(at);
    }
    driven
}

/// Alt goes down and Tab is tapped.
fn begins(driven: &mut Driven) {
    driven.alt(true);
    driven.world.tap(KEY_TAB);
}

/// Such a switch, which is held until desktopd is asked for its panel, and
/// the serial of that.
fn held() -> (Driven, u32) {
    let mut driven = with_three();
    begins(&mut driven);
    driven.pass(160);
    let sent = driven.pressed();
    let [held] = &sent[..] else { panic!("{sent:?}") };
    assert_eq!((held.key, held.phase, held.number), (SWITCH, Phase::Held, 1));
    let serial = held.serial;
    driven.answers();
    (driven, serial)
}

/// One whose panel has the keyboard.
fn shown() -> Driven {
    let (mut driven, serial) = held();
    driven.shows_panel(serial);
    assert!(driven.panel_has_keys());
    driven.typed_on_panel();
    driven
}

fn taps(codes: &[u16]) -> Vec<(u16, bool)> {
    codes.iter().flat_map(|code| [(*code, true), (*code, false)]).collect()
}

#[test]
fn a_quick_switch_goes_to_the_window_used_before_and_desktopd_hears_nothing_of_it() {
    let mut driven = with_three();
    let active = |driven: &mut Driven| driven.world.desktop.shell().active().cloned();
    let before = active(&mut driven);
    begins(&mut driven);
    driven.pass(100);
    assert_eq!(active(&mut driven), before, "nothing is seen of it yet");
    driven.alt(false);
    assert_eq!(driven.works_in(), Some(1));
    assert_eq!(driven.typed(2), [(KEY_LEFTALT, true)], "Alt let go opens a menu bar");
    // Backward it goes to the one used longest ago, and Shift is no key of it.
    press(&mut driven.world, &[KEY_LEFTALT, KEY_LEFTSHIFT], KEY_TAB);
    assert_eq!(driven.works_in(), Some(0));
    assert_eq!(driven.sent(), []);
    driven.hangs();
    assert!(!driven.lists());
    let tabs = |keys: Vec<(u16, bool)>| keys.iter().any(|(code, _)| *code == KEY_TAB);
    assert!((0..3).all(|at| !tabs(driven.typed(at))));
}

#[test]
fn a_switch_goes_through_the_windows_in_the_order_that_desktopd_is_told_of_them() {
    let world = World::new(&[Some((1024, 768)), Some((800, 600))], false);
    let mut driven = Driven::on(world, &["a", "b", "c", "d", "e", "f"]);
    // One is minimized, one on another screen, and one on another desktop.
    driven.world.ask(&driven.programs[4], |client| client.minimize().unwrap());
    let outputs = driven.world.ask(&driven.desk.program, |client| client.outputs());
    let [away, hidden] = [1, 2].map(|at| driven.number(at));
    driven.windows.move_to(away, &outputs[1], 0).unwrap();
    driven.windows.add_desktop(&outputs[0]).unwrap();
    driven.windows.move_to(hidden, &outputs[0], 1).unwrap();
    driven.answers();
    let mut told: Vec<ShellWindow> = driven.windows.list().windows.clone();
    told.retain(|window| window.desktop == 0);
    told.sort_by_key(|window| {
        let (used, number) = (core::cmp::Reverse(window.used), core::cmp::Reverse(window.id));
        (window.is(state::MINIMIZED), used, number)
    });
    let told: Vec<String> = told.into_iter().map(|window| window.title).collect();
    assert_eq!(told, ["f", "d", "b", "a", "e"]);
    let shell = driven.world.desktop.shell();
    let title = |window: &Window| shell.windows.framed(window).unwrap().title().to_owned();
    let (listed, present) = shell.switched(false);
    assert_eq!((listed.iter().map(title).collect::<Vec<_>>(), present), (told, Some(0)));
    // A desktop with nothing on it has no present window.
    press(&mut driven.world, &SUPER_CTRL, KEY_RIGHT);
    driven.windows.move_to(hidden, &outputs[1], 0).unwrap();
    driven.answers();
    let present = driven.world.desktop.shell().switched(false).1;
    let works_in = driven.works_in();
    assert_eq!(present.is_some(), works_in.is_some());
}

#[test]
fn a_minimized_window_that_a_quick_switch_comes_to_shows_again() {
    let mut driven = Driven::with(&["One", "Two"]);
    driven.world.ask(&driven.programs[0], |client| client.minimize().unwrap());
    begins(&mut driven);
    driven.alt(false);
    assert_eq!(driven.works_in(), Some(0));
    assert_eq!(driven.world.desktop.titles_shown().len(), 2);
}

#[test]
fn the_key_above_tab_goes_through_the_windows_of_one_app_alone() {
    let mut driven = with_three();
    for (at, app) in [(0, "org.a"), (1, "org.b"), (2, "org.a")] {
        driven.world.ask(&driven.programs[at], move |client| client.call_itself(app).unwrap());
    }
    driven.answers();
    press(&mut driven.world, &[KEY_LEFTALT], KEY_GRAVE);
    assert_eq!(driven.works_in(), Some(0));
    press(&mut driven.world, &[KEY_LEFTALT, KEY_LEFTSHIFT], KEY_GRAVE);
    assert_eq!(driven.works_in(), Some(2));
    // Held, it is the desktop's for those alone.
    driven.alt(true);
    driven.world.tap(KEY_GRAVE);
    driven.world.tap(KEY_GRAVE);
    assert_eq!(driven.sent(), [(Key::SwitchApp, Phase::Held, 2)]);
    driven.alt(false);
    assert_eq!(driven.sent(), [(Key::SwitchApp, Phase::Canceled, 0)]);
    assert_eq!(driven.works_in(), Some(2), "two steps lead round to it");
}

#[test]
fn a_held_switch_asks_for_the_panel_after_150_ms_or_at_the_next_tab() {
    let mut driven = with_three();
    begins(&mut driven);
    driven.pass(140);
    assert_eq!(driven.pressed().len(), 0);
    driven.pass(20);
    assert_eq!(driven.sent(), [(SWITCH, Phase::Held, 1)]);
    let mut driven = with_three();
    driven.alt(true);
    driven.world.key(KEY_LEFTSHIFT, true);
    driven.world.tap(KEY_TAB);
    driven.world.tap(KEY_TAB);
    assert_eq!(driven.sent(), [(SWITCH, Phase::Held, -2)]);
}

#[test]
fn every_key_that_is_pressed_before_the_panel_shows_reaches_it_in_order_and_no_window() {
    let (mut driven, serial) = held();
    driven.world.tap(KEY_TAB);
    driven.world.tap(KEY_A);
    driven.world.key(KEY_B, true);
    // It may take its time, while it runs.
    driven.pass(600);
    assert_eq!(driven.typed_on_panel(), []);
    driven.shows_panel(serial);
    let mut all = taps(&[KEY_TAB, KEY_A]);
    all.push((KEY_B, true));
    assert_eq!(driven.typed_on_panel(), all);
    driven.world.key(KEY_B, false);
    driven.world.tap(KEY_TAB);
    let after = [vec![(KEY_B, false)], taps(&[KEY_TAB])].concat();
    assert_eq!(driven.typed_on_panel(), after);
    // The window heard of Alt, which was down before, and of no other key.
    let heard: Vec<u16> = driven.typed(2).iter().map(|(code, _)| *code).collect();
    assert!(heard.iter().all(|code| *code == KEY_LEFTALT), "{heard:?}");
    assert_eq!(driven.sent(), [], "the panel counts its keys itself");
}

#[test]
fn alt_let_go_with_the_panel_there_is_told_and_what_is_typed_next_is_the_window_s() {
    let mut driven = shown();
    driven.world.tap(KEY_TAB);
    driven.alt(false);
    driven.world.tap(KEY_A);
    let let_go = driven.pressed().remove(0);
    assert_eq!((let_go.key, let_go.phase), (SWITCH, Phase::LetGo));
    assert_eq!(driven.works_in(), Some(2), "it is desktopd's to show it");
    let first = driven.number(0);
    driven.windows.activate(first, let_go.serial).unwrap();
    driven.answers();
    assert_eq!(driven.works_in(), Some(0));
    assert_eq!(driven.typed(0), taps(&[KEY_A]));
    assert!(!driven.typed_on_panel().iter().any(|(code, _)| *code == KEY_A));
    driven.hangs();
    assert_eq!((driven.works_in(), driven.lists()), (Some(0), false));
}

#[test]
fn alt_let_go_before_the_panel_is_there_goes_to_what_the_tabs_came_to() {
    let (mut driven, serial) = held();
    driven.world.tap(KEY_TAB);
    driven.world.tap(KEY_B);
    driven.world.key(KEY_A, true);
    driven.alt(false);
    assert_eq!(driven.works_in(), Some(0));
    assert_eq!(driven.sent(), [(SWITCH, Phase::Canceled, 0)]);
    // The window that had the keyboard lost it before Alt came up, which it
    // would open its menu bar for, and what was typed to choose is no text,
    // neither there nor in the chosen one.
    driven.world.key(KEY_A, false);
    assert_eq!(driven.typed(2), [(KEY_LEFTALT, true)]);
    assert_eq!(driven.typed(0), []);
    // The panel that comes after all has no keyboard, and shows no window.
    driven.shows_panel(serial);
    assert!(!driven.panel_has_keys());
    let second = driven.number(1);
    driven.windows.activate(second, serial).unwrap();
    driven.answers();
    driven.world.tap(KEY_A);
    assert_eq!((driven.typed(0), driven.works_in()), (taps(&[KEY_A]), Some(0)));
}

#[test]
fn a_switch_that_escape_ends_leaves_the_keyboard_where_it_was_and_no_alt_let_go() {
    let mut driven = with_three();
    begins(&mut driven);
    driven.world.tap(KEY_ESC);
    let hears = |driven: &mut Driven| {
        let mut heard = heard_by(&mut driven.world, &driven.programs[2]);
        heard.retain(|heard| matches!(heard, Heard::Key { .. } | Heard::Keyboard(_)));
        heard
    };
    assert_eq!(hears(&mut driven), [Heard::Key { code: KEY_LEFTALT.into(), pressed: true }]);
    driven.alt(false);
    assert_eq!(driven.works_in(), Some(2));
    assert_eq!(hears(&mut driven), [Heard::Keyboard(false), Heard::Keyboard(true)]);
    driven.world.tap(KEY_A);
    assert_eq!(driven.typed(2), taps(&[KEY_A]));
}

#[test]
fn left_goes_on_where_the_person_reads_from_the_right_as_in_desktopd_s_panel() {
    for (language, comes_to) in [("en-US", 2), ("ar", 0)] {
        let mut driven = with_three();
        let locale = Locale { languages: vec![language.into()], ..Locale::default() };
        driven.world.desktop.set(&Settings { locale, ..Settings::default() }).unwrap();
        begins(&mut driven);
        driven.world.tap(KEY_LEFT);
        driven.alt(false);
        assert_eq!(driven.works_in(), Some(comes_to), "{language}");
    }
}

#[test]
fn a_desktopd_that_does_not_answer_leaves_the_switch_to_windowd_s_list_at_the_same_choice() {
    let mut driven = with_three();
    begins(&mut driven);
    driven.world.tap(KEY_TAB);
    driven.pass(980);
    assert!(!driven.lists(), "it has a second");
    driven.pass(40);
    assert!(driven.lists());
    let pressed = driven.pressed();
    let phases: Vec<Phase> = pressed.iter().map(|pressed| pressed.phase).collect();
    assert_eq!(phases, [Phase::Held, Phase::Canceled]);
    // The list goes on from there, and the panel that comes late takes
    // nothing from it.
    driven.shows_panel(pressed[0].serial);
    assert!(driven.lists() && !driven.panel_has_keys());
    driven.world.tap(KEY_TAB);
    driven.world.tap(KEY_TAB);
    driven.alt(false);
    assert_eq!((driven.works_in(), driven.lists()), (Some(1), false));
}

#[test]
fn a_desktopd_that_hangs_with_its_panel_there_does_so_too() {
    let mut driven = shown();
    driven.world.tap(KEY_TAB);
    driven.hangs();
    assert!(driven.lists() && !driven.panel_has_keys());
    driven.alt(false);
    assert_eq!((driven.works_in(), driven.lists()), (Some(0), false));
}

#[test]
fn a_desktopd_that_ends_in_the_middle_leaves_the_switch_to_the_list_at_once() {
    for panel in [false, true] {
        let mut driven = if panel { shown() } else { held().0 };
        driven.world.tap(KEY_TAB);
        let Driven { mut world, programs, desk, windows, keys } = driven;
        drop((windows, keys));
        desk.ends(&mut world);
        assert!(world.desktop.shows_a_panel(), "{panel}");
        world.key(KEY_LEFTALT, false);
        world.settle();
        assert!(!world.desktop.shows_a_panel());
        assert!(crate::tests::desks::active(&mut world, &programs[0]), "{panel}");
    }
}

#[test]
fn a_choice_that_desktopd_does_not_act_on_in_a_second_is_windowd_s_and_is_not_undone() {
    let mut driven = shown();
    driven.alt(false);
    let serial = driven.pressed().remove(0).serial;
    driven.pass(800);
    assert_eq!(driven.works_in(), Some(2));
    driven.pass(210);
    assert_eq!(driven.works_in(), Some(1));
    // desktopd goes on with what it read late.
    let first = driven.number(0);
    driven.windows.activate(first, serial).unwrap();
    driven.answers();
    assert_eq!((driven.works_in(), driven.lists()), (Some(1), false));
}

#[test]
fn a_switch_right_after_one_that_desktopd_did_not_do_yet_goes_on_from_its_window() {
    let mut driven = shown();
    driven.alt(false);
    let serial = driven.pressed().remove(0).serial;
    begins(&mut driven);
    assert_eq!(driven.works_in(), Some(1));
    driven.alt(false);
    assert_eq!(driven.works_in(), Some(2), "back to the one before it");
    let second = driven.number(1);
    driven.windows.activate(second, serial).unwrap();
    driven.answers();
    assert_eq!(driven.works_in(), Some(2));
}

#[test]
fn a_switch_is_held_by_the_keys_that_the_person_chose_for_it() {
    let mut driven = with_three();
    let changed = r#"{"keys": {"changed": {"switch": "Super+J", "switch_app": "Super+Shift+J"}}}"#;
    driven.world.desktop.set(&settings(changed)).unwrap();
    // Nobody hears of a quick one, and the Super let go after it is none
    // pressed alone.
    press(&mut driven.world, &[KEY_LEFTMETA], KEY_J);
    assert_eq!(driven.works_in(), Some(1));
    assert_eq!(driven.sent(), []);
    driven.world.key(KEY_LEFTMETA, true);
    driven.world.tap(KEY_J);
    driven.pass(160);
    let held = driven.pressed();
    let [held] = &held[..] else { panic!("{held:?}") };
    assert_eq!((held.key, held.phase, held.number), (SWITCH, Phase::Held, 1));
    let serial = held.serial;
    driven.answers();
    driven.shows_panel(serial);
    // The panel hears no key with Super down, so it is told of each step.
    driven.world.tap(KEY_J);
    assert_eq!(driven.sent(), [(SWITCH, Phase::Held, 2)]);
    driven.world.tap(KEY_LEFTALT);
    assert_eq!(driven.sent(), [], "Alt holds it no more");
    driven.world.key(KEY_LEFTMETA, false);
    let let_go = driven.pressed().remove(0);
    assert_eq!((let_go.key, let_go.phase), (SWITCH, Phase::LetGo));
    let first = driven.number(0);
    driven.windows.activate(first, let_go.serial).unwrap();
    driven.answers();
    assert_eq!(driven.works_in(), Some(0));
    // The keys before are the window's.
    driven.typed(0);
    press(&mut driven.world, &[KEY_LEFTALT], KEY_TAB);
    assert!(driven.typed(0).contains(&(KEY_TAB, true)));
    assert_eq!(driven.works_in(), Some(0));
}

/// What `ends` a switch that is held, with the panel there or not, before Alt
/// is let go: desktopd hears of it, and nothing comes of the choice.
fn is_canceled_by(ends: impl Fn(&mut Driven)) {
    for panel in [false, true] {
        let mut driven = if panel { shown() } else { held().0 };
        let before = driven.works_in();
        ends(&mut driven);
        assert_eq!(driven.sent(), [(SWITCH, Phase::Canceled, 0)], "{panel}");
        assert!(!driven.panel_has_keys(), "{panel}");
        driven.alt(false);
        driven.hangs();
        assert_eq!((driven.works_in(), driven.lists()), (before, false), "{panel}");
        assert_eq!(driven.sent(), [], "{panel}");
        // The next is as any.
        begins(&mut driven);
        driven.alt(false);
        assert_eq!(driven.works_in(), Some(1), "{panel}");
    }
}

#[test]
fn a_session_that_locks_cancels_a_switch() {
    is_canceled_by(|driven| {
        let now = driven.world.now();
        driven.world.desktop.lock(true, now);
        driven.world.settle();
        driven.world.desktop.lock(false, now);
        driven.world.settle();
    });
}

#[test]
fn another_session_in_front_cancels_a_switch() {
    is_canceled_by(|driven| {
        driven.world.kernel.borrow_mut().lend(false);
        driven.world.hear_layer();
        driven.world.settle();
        driven.world.kernel.borrow_mut().lend(true);
        driven.world.hear_layer();
        driven.world.settle();
    });
}

#[test]
fn a_press_that_goes_elsewhere_cancels_a_switch_and_does_what_it_does() {
    for panel in [false, true] {
        let mut driven = if panel { shown() } else { held().0 };
        // On the first window, beside the two that opened over it.
        let frame = driven.world.desktop.shell().windows.opened()[0].frame();
        driven.world.click(frame.loc.x + 4, frame.loc.y + 100);
        assert_eq!(driven.works_in(), Some(0), "{panel}");
        assert_eq!(driven.sent(), [(SWITCH, Phase::Canceled, 0)], "{panel}");
        driven.alt(false);
        assert_eq!(driven.works_in(), Some(0), "{panel}");
        assert_eq!(driven.sent(), [], "{panel}");
    }
}

#[test]
fn a_press_on_the_panel_itself_does_not_cancel_the_switch() {
    let mut driven = shown();
    driven.world.click(100, 100);
    assert!(driven.panel_has_keys());
    assert_eq!(driven.sent(), []);
    let heard = heard_by(&mut driven.world, &driven.desk.program);
    let code = u32::from(BTN_LEFT);
    assert!(heard.contains(&Heard::Button { code, pressed: true }), "{heard:?}");
    driven.alt(false);
    assert_eq!(driven.sent(), [(SWITCH, Phase::LetGo, 0)]);
}

#[test]
fn escape_ends_a_switch_and_is_the_panel_s_key_once_that_is_there() {
    let (mut driven, _) = held();
    driven.world.tap(KEY_ESC);
    assert_eq!(driven.sent(), [(SWITCH, Phase::Canceled, 0)]);
    let mut driven = shown();
    driven.world.tap(KEY_ESC);
    assert_eq!(driven.typed_on_panel(), taps(&[KEY_ESC]));
    driven.alt(false);
    assert_eq!((driven.sent(), driven.works_in()), (Vec::new(), Some(2)));
}

#[test]
fn a_window_that_desktopd_shows_ends_the_switch_while_alt_is_down() {
    let mut driven = shown();
    driven.world.click(100, 100);
    let press = driven.desk.does(&mut driven.world, |client| {
        client.caught_up()?;
        Ok(client.input_serial())
    });
    let first = driven.number(0);
    driven.windows.activate(first, press.unwrap()).unwrap();
    driven.answers();
    assert_eq!(driven.works_in(), Some(0));
    driven.alt(false);
    assert_eq!((driven.sent(), driven.works_in()), (Vec::new(), Some(0)));
}

#[test]
fn a_chosen_window_that_ends_before_alt_is_let_go_leaves_the_choice_to_the_next() {
    let (mut driven, _) = held();
    driven.programs.remove(1).ends(&mut driven.world);
    driven.alt(false);
    assert_eq!(driven.works_in(), Some(0));
}

#[test]
fn a_switch_with_one_window_or_none_shows_nothing_and_asks_for_nothing() {
    for titles in [&["One"][..], &[]] {
        let mut driven = Driven::with(titles);
        begins(&mut driven);
        driven.world.tap(KEY_TAB);
        driven.pass(300);
        assert!(!driven.lists());
        driven.alt(false);
        assert_eq!(driven.sent(), []);
        assert_eq!(driven.works_in(), (!titles.is_empty()).then_some(0));
    }
}
