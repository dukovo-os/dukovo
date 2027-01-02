// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of a picture of the screen: when it is there, what it shows, and
//! what a press on it asks the window server for.

use dukui::shell::{SHOT_BAR, ScreenId, Shot, ShotChoice, ShotChoices};

use super::quick::stage;
use super::*;

/// The window server says that the person marks on the screen `screen`.
fn marks(stage: &mut Stage, screen: u32, choices: ShotChoices) {
    stage.app.tell_shell(ShellEvent::ShotBar(Some((ScreenId(screen), choices))));
    stage.app.settle();
}

fn open_with(stage: &mut Stage, choices: ShotChoices) {
    marks(stage, 1, choices);
    stage.app.window(2);
}

fn open(stage: &mut Stage) {
    open_with(stage, ShotChoices::default());
}

/// The one choice that the window server was asked for.
fn chosen(stage: &mut Stage) -> ShotChoice {
    let asked = stage.asked();
    let [ShellRequest::ChooseShot(choice)] = asked[..] else { panic!("{asked:?}") };
    choice
}

#[test]
fn the_bar_offers_what_the_picture_is_of_when_it_is_taken_and_the_pointer() {
    pictures("shot-bar", stage, open);
}

#[test]
fn for_a_window_the_bar_offers_its_shadow() {
    let mut stage = stage();
    open(&mut stage);
    stage.app.expect_none(Role::ToggleButton, "Shadow");
    open_with(&mut stage, ShotChoices { of: Shot::Window, delay: 3, ..ShotChoices::default() });
    stage.app.expect(Role::ToggleButton, "Shadow");
    stage.app.snapshot("shot-bar-window");
}

#[test]
fn a_press_on_the_bar_asks_the_window_server_which_says_what_holds() {
    let mut stage = stage();
    open(&mut stage);
    assert_eq!(stage.app.panel_name(), SHOT_BAR, "windowd knows it by that");
    stage.asked();
    let presses = [
        ("Window", ShotChoice::Of(Shot::Window)),
        ("Screen", ShotChoice::Of(Shot::Screen)),
        // The chosen one stays chosen.
        ("Area", ShotChoice::Of(Shot::Part)),
        ("Pointer", ShotChoice::Pointer(true)),
    ];
    for (name, choice) in presses {
        stage.app.click(Role::ToggleButton, name);
        assert_eq!(chosen(&mut stage), choice, "{name}");
    }
    stage.app.click(Role::Button, "Take it");
    let asked = stage.asked();
    assert!(matches!(asked[..], [ShellRequest::TakeShot]), "{asked:?}");
}

#[test]
fn the_gear_leaves_the_marking_and_then_opens_its_page_of_settings() {
    let mut stage = stage();
    open(&mut stage);
    stage.asked();
    stage.app.click(Role::Button, "Settings for pictures of the screen");
    let asked = stage.asked();
    let [ShellRequest::LeaveShot, ShellRequest::Launch { launcher, task, .. }] = &asked[..] else {
        panic!("{asked:?}")
    };
    assert_eq!((&launcher[..], task.as_deref()), ("settings", Some("screen-capture")));
}

#[test]
fn the_line_over_the_bar_says_what_letting_go_does() {
    let mut stage = stage();
    open(&mut stage);
    let of = |stage: &mut Stage, words| stage.app.expect(Role::Label, words);
    of(
        &mut stage,
        "Letting go takes it. Hold Alt to set the edges first · Arrows move by one dot · Esc leaves",
    );
    open_with(&mut stage, ShotChoices { stays: true, ..ShotChoices::default() });
    of(
        &mut stage,
        "Drag a frame and pull its edges, then press Enter · Arrows move by one dot · Esc leaves",
    );
    // Nothing is taken at once where the person chose to wait.
    for (shot, says) in [
        (
            Shot::Part,
            "Letting go takes it after 3 seconds. Hold Alt to set the edges first · Arrows move \
             by one dot · Esc leaves",
        ),
        (Shot::Window, "A press takes the window under the pointer after 3 seconds · Esc leaves"),
        (Shot::Screen, "A press takes the screen with the pointer after 3 seconds · Esc leaves"),
    ] {
        open_with(&mut stage, ShotChoices { of: shot, delay: 3, ..ShotChoices::default() });
        of(&mut stage, says);
    }
}

#[test]
fn the_delay_is_chosen_from_a_menu() {
    let mut stage = stage();
    open(&mut stage);
    stage.asked();
    stage.app.click(Role::PopupButton, "At once");
    stage.app.click(Role::RadioMenuItem, "After 3 seconds");
    assert_eq!(chosen(&mut stage), ShotChoice::Delay(3));
    open_with(&mut stage, ShotChoices { delay: 3, ..ShotChoices::default() });
    stage.app.expect(Role::PopupButton, "After 3 seconds");
}

#[test]
fn the_bar_goes_when_the_person_marks_no_more_or_on_another_screen() {
    let mut stage = stage();
    let before = stage.open();
    open(&mut stage);
    assert_eq!(stage.open(), before + 1);
    marks(&mut stage, 7, ShotChoices::default());
    assert_eq!(stage.open(), before, "that screen's taskbar opens it there");
    open(&mut stage);
    stage.app.tell_shell(ShellEvent::ShotBar(None));
    stage.app.settle();
    assert_eq!(stage.open(), before);
}
