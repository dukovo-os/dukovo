// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person does to a program in a place by its title bar, its menu
//! and the keys of the desktop's: the app's window moves, grows and stays on
//! top for it, and the program goes with that.

use input::abi::{
    BTN_LEFT, KEY_D, KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_K, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA,
    KEY_SPACE, KEY_UP,
};
use smithay::utils::Point;
use window_frame::{Rect, Shape};
use window_test::{Client, Heard, Surface};

use super::super::World;
use super::{APP, APP_SEED, PLACE, Stage, app, place};
use crate::manager::Showing;
use crate::panel::Row;
use crate::titlebar::TitleBar;
use crate::windows::zones::Fills;

impl Stage {
    /// The app draws its window as large as it was asked to. The place in it
    /// is as large as before.
    fn app_follows(&mut self) {
        self.world.settle();
        self.world.follow(&self.app, APP, APP_SEED);
        self.rest();
    }

    /// What the app's window and the one in its place fill of the screen.
    fn fill(&mut self) -> (Fills, Fills) {
        let windows = &self.world.desktop.shell().windows;
        (windows.fills(&self.app_window), windows.fills(&self.shell_window))
    }

    /// The pointer on the title bar of the place.
    fn on_bar(&mut self) -> (i32, i32) {
        self.rest();
        let corner = Stage::corner(PLACE);
        let at = (corner.0 + 120, corner.1 + 12);
        self.world.point(at.0, at.1);
        at
    }
}

#[test]
fn a_drag_of_the_title_bar_of_a_place_moves_and_snaps_the_app_s_window() {
    let mut stage = Stage::new();
    let at = |stage: &mut Stage| {
        let windows = &stage.world.desktop.shell().windows;
        [&stage.app_window, &stage.shell_window].map(|of| windows.framed(of).unwrap().frame().loc)
    };
    let before = at(&mut stage);
    let (x, y) = stage.on_bar();
    stage.world.button(BTN_LEFT, true);
    stage.world.point(x + 40, y + 20);
    stage.world.settle();
    let by = Point::from((40, 20));
    assert_eq!(at(&mut stage), before.map(|corner| corner + by));
    // At the edge of the screen it is the app's that fills it.
    stage.world.point(x, 0);
    stage.world.settle();
    stage.world.button(BTN_LEFT, false);
    stage.app_follows();
    assert_eq!(stage.fill(), (Fills::All, Fills::Nothing));
    let windows = &stage.world.desktop.shell().windows;
    let framed = windows.framed(&stage.shell_window).unwrap();
    assert!(framed.in_pane() && framed.layout().shape == Shape::Pane);
}

#[test]
fn the_keys_that_fill_the_screen_go_step_by_step_from_a_place_too() {
    let mut stage = Stage::new();
    stage.click(200, 120);
    for (key, fills) in [(KEY_UP, Fills::All), (KEY_DOWN, Fills::Nothing)] {
        stage.world.chord(KEY_LEFTMETA, key);
        stage.app_follows();
        assert_eq!(stage.fill(), (fills, Fills::Nothing));
        let windows = &stage.world.desktop.shell().windows;
        assert!(windows.showing(&stage.shell_window), "{key}");
    }
}

#[test]
fn the_menu_of_a_place_says_how_the_app_s_window_is_and_keeps_that_on_top() {
    let mut stage = Stage::new();
    let (app_window, shell_window) = (stage.app_window.clone(), stage.shell_window.clone());
    let kept = || [&app_window, &shell_window].map(|window| TitleBar::of(window).above());
    stage.click(200, 120);
    for on in [true, false] {
        stage.world.chord(KEY_LEFTALT, KEY_SPACE);
        stage.world.tap(KEY_K);
        stage.world.tap(KEY_ENTER);
        stage.world.settle();
        assert_eq!(kept(), [on, false]);
    }
    let off = |stage: &mut Stage| {
        stage.world.chord(KEY_LEFTALT, KEY_SPACE);
        let Some(Showing::Menu(panel, ..)) = stage.world.desktop.window_menu() else {
            panic!("no menu shows");
        };
        let off = panel.rows().filter_map(|(row, _)| match row {
            Row::Choice { words, off: true, .. } => Some(words.clone()),
            _ => None,
        });
        off.collect::<Vec<_>>()
    };
    assert_eq!(off(&mut stage), ["Restore", "Size"]);
    stage.world.tap(KEY_ESC);
    stage.world.chord(KEY_LEFTMETA, KEY_UP);
    stage.app_follows();
    assert_eq!(off(&mut stage), ["Move", "Size", "Maximize"]);
}

#[test]
fn what_comes_into_a_place_lies_under_what_lies_over_the_app() {
    let mut stage = Stage::apart();
    let other = stage.world.program();
    stage.world.show(&other, (400, 300), 60);
    let over = stage.world.desktop.shell().active().cloned().unwrap();
    let shell_window = stage.shell_window.clone();
    stage.world.desktop.shell_mut().focus(Some(&shell_window));
    stage.world.settle();
    stage.lay(PLACE);
    stage.follow();
    let order = |stage: &mut Stage| {
        let windows = &stage.world.desktop.shell().windows;
        windows.stacked().map(|framed| framed.window.clone()).collect::<Vec<_>>()
    };
    let expected = [over, shell_window, stage.app_window.clone()];
    assert_eq!(order(&mut stage), expected);
    // So does what was out of sight there.
    stage.lay(Rect::new(0, 0, 0, 0));
    stage.world.settle();
    assert_eq!(order(&mut stage).len(), 2);
    stage.lay(PLACE);
    stage.world.settle();
    assert_eq!(order(&mut stage), expected);
}

#[test]
fn what_comes_into_a_place_is_on_the_desktop_of_the_app_s_window() {
    let mut world = World::one_screen();
    let app = world.program_as(app("org.example.draw"));
    world.show(&app, APP, APP_SEED);
    let app_window = world.desktop.shell().active().cloned().unwrap();
    world.key(KEY_LEFTMETA, true);
    world.chord(KEY_LEFTCTRL, KEY_D);
    world.key(KEY_LEFTMETA, false);
    world.settle();
    let shell = world.program();
    world.show(&shell, (200, 100), 30);
    let shell_window = world.desktop.shell().active().cloned().unwrap();
    let windows = &mut world.desktop.shell_mut().windows;
    assert!(windows.showing(&shell_window) && !windows.showing(&app_window));
    windows.lay_in_pane(&shell_window, &app_window, place(PLACE));
    assert!(!windows.showing(&shell_window));
    let desks = [&app_window, &shell_window].map(|of| windows.framed(of).unwrap().desk());
    assert_eq!(desks, [0, 0]);
}

#[test]
fn the_program_in_a_place_moves_the_app_s_window_and_puts_nothing_away() {
    let mut stage = Stage::new();
    stage.click(200, 120);
    stage.world.ask(&stage.shell, Client::minimize).unwrap();
    stage.world.settle();
    assert!(stage.shows_whole());
    let at = |stage: &mut Stage| {
        let windows = &stage.world.desktop.shell().windows;
        [&stage.app_window, &stage.shell_window].map(|of| windows.framed(of).unwrap().frame().loc)
    };
    let before = at(&mut stage);
    stage.rest();
    let corner = Stage::corner(PLACE);
    stage.world.point(corner.0 + 200, corner.1 + 120);
    stage.world.button(BTN_LEFT, true);
    stage.world.settle();
    stage.world.ask(&stage.shell, |client| {
        client.caught_up().unwrap();
        client.ask_move().unwrap();
    });
    stage.world.settle();
    stage.world.point(corner.0 + 230, corner.1 + 110);
    stage.world.settle();
    let by = Point::from((30, -10));
    assert_eq!(at(&mut stage), before.map(|corner| corner + by));
    stage.world.point(corner.0 + 200, 0);
    stage.world.settle();
    stage.world.button(BTN_LEFT, false);
    stage.app_follows();
    assert_eq!(stage.fill(), (Fills::All, Fills::Nothing));
}

/// Whether a button that went down came to the program of `heard`.
fn pressed(heard: &[Heard]) -> bool {
    heard.iter().any(|heard| matches!(heard, Heard::Button { pressed: true, .. }))
}

#[test]
fn a_press_counts_at_once_where_the_person_closed_it_or_another_window_lies_over_it() {
    let mut stage = Stage::new();
    let (shell_window, corner) = (stage.shell_window.clone(), Stage::corner(PLACE));
    stage.click_app();
    stage.rest();
    stage.world.desktop.shell_mut().close_frame(&shell_window);
    stage.world.settle();
    stage.world.told(&stage.app);
    stage.world.click(corner.0 + 200, corner.1 + 120);
    assert!(pressed(&stage.world.told(&stage.app)));

    let mut stage = Stage::new();
    let other = stage.world.program();
    stage.world.show(&other, (400, 300), 60);
    stage.rest();
    stage.lay(Rect::new(80, 190, 440, 260));
    stage.world.settle();
    stage.world.told(&other);
    stage.world.click(corner.0 + 200, corner.1 + 60);
    assert!(pressed(&stage.world.told(&other)));
}

#[test]
fn a_press_does_not_count_where_the_screen_does_not_show_yet_what_is_there() {
    let mut stage = Stage::new();
    let corner = Stage::corner(PLACE);
    stage.lay(Rect::new(80, 300, 440, 160));
    stage.click_app();
    stage.rest();
    stage.world.told(&stage.app);
    // It comes up under the finger.
    stage.lay(PLACE);
    stage.world.click(corner.0 + 200, corner.1 + 60);
    stage.world.settle();
    assert_eq!((stage.keys(false), stage.keys(true)), (None, Some(Surface::Window)));
    assert!(!pressed(&stage.world.told(&stage.app)));
}
