// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who has the keyboard where a program lies in a place of an app's window:
//! nothing the app does leads what the person types into the place, nor what
//! they type there to the app.

use input::abi::{KEY_A, KEY_F6, KEY_GRAVE, KEY_LEFTCTRL};
use window_frame::Rect;
use window_protocols::tabs::Mode;
use window_protocols::tabs::object::MAKES_TABS;
use window_test::{Client, Heard, Surface};

use super::super::World;
use super::super::tabs::tab_of;
use super::{APP, APP_SEED, PLACE, SHELL_SEED, Stage, app, place, typed};

/// A place in the content of a tab of 640 by 300 points.
const PLACE_IN_TAB: Rect = Rect { x: 40, y: 60, w: 440, h: 200 };

#[test]
fn a_menu_of_the_app_s_takes_no_keys_from_the_program_in_its_place() {
    let mut stage = Stage::new();
    // The app keeps the serial of a press it was told of.
    stage.click_app();
    stage.world.told(&stage.app);
    stage.click(200, 120);
    assert_eq!(stage.keys(false), Some(Surface::Window));
    stage.world.ask(&stage.app, |client| client.popup((100, 100), (0, 0), 21, true)).unwrap_err();
    stage.world.tap(KEY_A);
    let heard = stage.world.told(&stage.app);
    assert!(!heard.iter().any(typed), "the app heard what was typed in the place: {heard:?}");
    assert_eq!(stage.keys(false), Some(Surface::Window));
    // Nor where nobody has them, as the app made the place small.
    stage.lay(Rect::new(0, 0, 0, 0));
    stage.world.ask(&stage.app, |client| client.show(APP, APP_SEED)).unwrap();
    stage.world.settle();
    stage.world.told(&stage.app);
    stage.world.ask(&stage.app, |client| client.popup((100, 100), (0, 0), 21, true)).unwrap_err();
    stage.world.tap(KEY_A);
    let heard = stage.world.told(&stage.app);
    assert!(!heard.iter().any(typed), "the app heard what was typed in the place: {heard:?}");
}

#[test]
fn an_app_does_not_put_its_window_away_under_what_is_typed_in_its_place() {
    let mut stage = Stage::new();
    stage.click(200, 120);
    stage.world.ask(&stage.app, Client::minimize).unwrap();
    stage.world.settle();
    assert!(stage.shows_whole());
    assert_eq!(stage.keys(false), Some(Surface::Window));
    // From the app itself it does.
    stage.click_app();
    stage.world.ask(&stage.app, Client::minimize).unwrap();
    stage.world.settle();
    assert!(!stage.world.desktop.shell().windows.showing(&stage.app_window));
}

#[test]
fn a_place_too_small_to_tell_what_shows_there_shows_nothing_and_has_no_keys() {
    let mut stage = Stage::new();
    stage.click(200, 120);
    for small in [
        Rect::new(80, 200, 440, 40),
        Rect::new(80, 200, 60, 260),
        Rect::new(560, 200, 440, 260),
        Rect::new(-9000, -9000, 440, 260),
        Rect::new(i32::MAX, i32::MAX, i32::MAX, i32::MAX),
        Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX),
    ] {
        stage.lay(PLACE);
        stage.world.settle();
        assert!(stage.world.desktop.shell().windows.showing(&stage.shell_window));
        stage.click(200, 120);
        stage.lay(small);
        // What an app names comes with what it draws next.
        stage.world.ask(&stage.app, |client| client.show(APP, APP_SEED)).unwrap();
        stage.world.settle();
        assert!(!stage.world.desktop.shell().windows.showing(&stage.shell_window), "{small:?}");
        // What the person goes on typing is not the app's to hear.
        assert_eq!((stage.keys(false), stage.keys(true)), (None, None), "{small:?}");
        stage.click_app();
        assert_eq!(stage.keys(true), Some(Surface::Window), "{small:?}");
    }
}

#[test]
fn a_program_that_ends_in_its_place_leaves_the_app_without_the_keys() {
    let mut stage = Stage::new();
    stage.click(200, 120);
    assert_eq!(stage.keys(false), Some(Surface::Window));
    stage.world.ask(&stage.shell, Client::close_window).unwrap();
    stage.world.settle();
    assert_eq!((stage.keys(false), stage.keys(true)), (None, None));
    stage.click_app();
    assert_eq!(stage.keys(true), Some(Surface::Window));
}

#[test]
fn who_comes_back_to_the_app_goes_on_where_they_worked_in_it() {
    let mut stage = Stage::new();
    let other = stage.world.program();
    for in_place in [true, false] {
        if in_place {
            stage.click(200, 120);
        } else {
            stage.click_app();
        }
        stage.world.show(&other, (200, 100), 9);
        stage.world.settle();
        assert_eq!((stage.keys(false), stage.keys(true)), (None, None));
        let app = stage.app_window.clone();
        stage.world.desktop.shell_mut().go_to(&app);
        stage.world.settle();
        let keys = (stage.keys(false).is_some(), stage.keys(true).is_some());
        assert_eq!(keys, (in_place, !in_place));
        stage.world.ask(&other, Client::close_window).unwrap();
        stage.world.settle();
    }
}

#[test]
fn a_key_goes_into_the_place_and_back_and_the_app_hears_neither_press() {
    let mut stage = Stage::new();
    stage.click_app();
    stage.world.told(&stage.app);
    for (key, shows) in [(KEY_F6, true), (KEY_GRAVE, false)] {
        stage.world.chord(KEY_LEFTCTRL, key);
        stage.world.settle();
        assert_eq!((stage.keys(false), stage.keys(true)), (Some(Surface::Window), None), "{key}");
        stage.world.chord(KEY_LEFTCTRL, key);
        stage.world.settle();
        assert_eq!((stage.keys(false), stage.keys(true)), (None, Some(Surface::Window)), "{key}");
        let windows = &stage.world.desktop.shell().windows;
        assert_eq!(windows.showing(&stage.shell_window), shows, "{key}");
    }
    let is_one = |heard: &Heard| match heard {
        Heard::Key { code, .. } => [KEY_F6, KEY_GRAVE].map(u32::from).contains(code),
        _ => false,
    };
    let heard = stage.world.told(&stage.app);
    assert!(!heard.iter().any(is_one), "{heard:?}");
    // It shows nothing there now, so the key is the app's.
    stage.world.chord(KEY_LEFTCTRL, KEY_GRAVE);
    let heard = stage.world.told(&stage.app);
    assert!(heard.iter().any(is_one), "{heard:?}");
}

#[test]
fn what_an_app_opens_over_another_connection_takes_no_keys_from_its_place() {
    let mut stage = Stage::new();
    stage.click(200, 120);
    let other = stage.world.program_as(app("org.example.draw"));
    stage.world.show(&other, (300, 200), 60);
    stage.world.settle();
    assert!(stage.shows_whole());
    assert_eq!(stage.keys(false), Some(Surface::Window));
    stage.world.tap(KEY_A);
    let heard = stage.world.told(&other);
    assert!(!heard.iter().any(typed), "{heard:?}");
}

#[test]
fn a_window_that_an_app_closes_or_puts_away_leaves_the_keys_to_the_app_and_not_to_its_place() {
    for goes in [Client::close_window, Client::minimize] {
        let mut stage = Stage::new();
        let over = stage.world.program_as(app("org.example.draw"));
        stage.world.show(&over, (300, 200), 60);
        let window = stage.world.desktop.shell().windows.all().last().cloned().unwrap();
        // They worked in the place after the app's window.
        stage.click_app();
        stage.click(200, 120);
        stage.world.desktop.shell_mut().focus(Some(&window));
        stage.world.settle();
        assert_eq!(stage.world.ask(&over, Client::keyboard_on).unwrap(), Some(Surface::Window));
        stage.world.ask(&over, goes).unwrap();
        stage.world.settle();
        assert_eq!((stage.keys(false), stage.keys(true)), (None, Some(Surface::Window)));
    }
}

#[test]
fn who_closes_another_program_over_the_app_goes_on_where_they_worked_in_it() {
    for in_place in [true, false] {
        let mut stage = Stage::new();
        if in_place {
            stage.click(200, 120);
        } else {
            stage.click_app();
        }
        let other = stage.world.program();
        stage.world.show(&other, (200, 100), 9);
        stage.world.settle();
        assert_eq!((stage.keys(false), stage.keys(true)), (None, None));
        stage.world.ask(&other, Client::close_window).unwrap();
        stage.world.settle();
        let keys = (stage.keys(false).is_some(), stage.keys(true).is_some());
        assert_eq!(keys, (in_place, !in_place));
    }
}

#[test]
fn a_window_that_an_app_keeps_on_top_lies_under_the_place_the_person_works_in() {
    let mut stage = Stage::new();
    stage.click_app();
    let over = stage.world.program_as(app("org.example.draw"));
    stage.world.ask(&over, |client| client.speak_title_bars_of(6));
    stage.world.show(&over, (500, 400), 60);
    stage.world.ask(&over, |client| client.hint(|object| object.set_above(true)).unwrap());
    stage.world.show(&over, (500, 400), 60);
    stage.world.settle();
    assert!(!stage.shows_whole());
    let shell_window = stage.shell_window.clone();
    stage.world.desktop.shell_mut().focus(Some(&shell_window));
    stage.world.settle();
    assert!(stage.shows_whole());
    // Nor does one that asks for it once more.
    for above in [false, true] {
        stage
            .world
            .ask(&over, move |client| client.hint(move |object| object.set_above(above)).unwrap());
        stage.world.show(&over, (500, 400), 60);
        stage.world.settle();
        assert!(stage.shows_whole(), "{above}");
    }
    stage.click_app();
    assert!(!stage.shows_whole());
}

#[test]
fn an_app_has_no_other_tab_show_over_the_place_the_person_works_in() {
    let mut world = World::one_screen();
    let program = world.tabbed(2);
    let shell = world.program();
    world.show(&shell, (200, 100), SHELL_SEED);
    let window = world.desktop.shell().active().cloned().unwrap();
    let front = world.window("Tab 2");
    world.desktop.shell_mut().windows.lay_in_pane(&window, &front, place(PLACE_IN_TAB));
    world.desktop.shell_mut().focus(Some(&window));
    world.settle();
    let keys = |world: &mut World| world.ask(&shell, Client::keyboard_on).unwrap();
    world.tells(&program, |client| client.tabs_object(1).unwrap().show_next().unwrap());
    assert_eq!(world.frames()[0], ["Tab 1", "[Tab 2]"]);
    assert_eq!(keys(&mut world), Some(Surface::Window));
    world.open_tab(&program, tab_of(3, Mode::Preferred, MAKES_TABS, ""));
    assert!(world.desktop.shell().windows.showing(&window), "{:?}", world.frames());
    assert_eq!(keys(&mut world), Some(Surface::Window));
    // The person turns to another: what lies in the one goes with it.
    let first = world.window("Tab 1");
    for (turns_to, shows) in [(first, false), (window.clone(), true)] {
        world.desktop.shell_mut().focus(Some(&turns_to));
        world.settle();
        assert_eq!(world.desktop.shell().windows.showing(&window), shows);
    }
    world.tells(&program, |client| {
        client.tabs_object(0).unwrap().move_out().unwrap();
        client.caught_up().unwrap();
        client.tabs_object(0).unwrap().merge_all().unwrap();
    });
    assert!(world.desktop.shell().windows.showing(&window), "{:?}", world.frames());
    assert_eq!(keys(&mut world), Some(Surface::Window));
    // A tab that leaves the frame covers nothing, and it did.
    assert_eq!(world.frames().len(), 3, "{:?}", world.frames());
}

#[test]
fn who_comes_back_to_the_app_goes_on_in_it_where_nothing_shows_in_the_place() {
    let mut stage = Stage::new();
    stage.click(200, 120);
    stage.lay(Rect::new(0, 0, 0, 0));
    stage.world.settle();
    let other = stage.world.program();
    stage.world.show(&other, (200, 100), 9);
    let app = stage.app_window.clone();
    stage.world.desktop.shell_mut().go_to(&app);
    stage.world.settle();
    assert_eq!((stage.keys(false), stage.keys(true)), (None, Some(Surface::Window)));
}

#[test]
fn a_dialog_of_what_lies_in_a_place_goes_with_it_and_the_app_gets_none_of_its_keys() {
    for modal in [false, true] {
        let mut stage = Stage::new();
        stage.click(200, 120);
        let opens = move |client: &mut Client| client.dialog((120, 60), 40, None, modal).unwrap();
        stage.world.ask(&stage.shell, opens);
        stage.world.settle();
        assert_eq!(stage.keys(false), Some(Surface::Dialog(0)));
        let dialog = stage.world.desktop.shell().active().cloned().unwrap();
        for (to, shows) in [(Rect::new(0, 0, 0, 0), false), (PLACE, true)] {
            stage.lay(to);
            stage.world.settle();
            assert_eq!(stage.world.desktop.shell().windows.showing(&dialog), shows, "{modal}");
            assert_eq!((stage.keys(false), stage.keys(true)), (None, None));
        }
        // Nor is it the app's once the window that it was of is gone.
        stage.world.ask(&stage.shell, Client::close_window).unwrap();
        stage.world.settle();
        assert_eq!(stage.world.desktop.shell().windows.parent(&dialog), None);
    }
}

#[test]
fn the_keys_that_go_into_a_place_go_into_none_of_another_app_s() {
    let mut stage = Stage::new();
    let other = stage.world.program_as(app("org.example.other"));
    stage.world.show(&other, (200, 100), 9);
    for key in [KEY_F6, KEY_GRAVE] {
        stage.world.chord(KEY_LEFTCTRL, key);
        stage.world.settle();
        assert_eq!(stage.world.ask(&other, Client::keyboard_on).unwrap(), Some(Surface::Window));
    }
}
