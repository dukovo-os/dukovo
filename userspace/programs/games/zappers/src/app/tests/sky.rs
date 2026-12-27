// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way through the sky by keys, by the pointer and by a screen reader.

use super::*;

/// The app with a sky of eleven figures and no game under way.
fn sky() -> TestApp {
    with_book(&samples::results())
}

#[test]
fn left_and_right_walk_along_the_way_and_enter_plays() {
    let mut app = sky();
    app.click(Role::ListItem, "Stage 12 · Chevron. Not cleared yet.");
    app.press("Left");
    app.press("Left");
    app.settle();
    app.expect(Role::Button, "Play stage 10");
    app.press("End");
    app.settle();
    app.expect(Role::Button, "Play stage 12");
    app.press("Right");
    app.settle();
    app.expect(Role::Button, "Play stage 12");
    app.press("Home");
    app.press("Right");
    app.settle();
    let said = app.announcements().pop().expect("the figure is said").text;
    assert_eq!(said, "Stage 2 · Two Wings. In your sky, in gold. Best alone: 2,980.");
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app).game.as_deref(), Some("Stage 2 · Two Wings · Normal"));
}

#[test]
fn a_reader_finds_every_figure_and_how_it_stands() {
    let mut app = sky();
    let figures = [
        "Stage 1 · First Light. In your sky, in gold. Best alone: 2,310.",
        "Stage 3 · The Hook. In your sky.",
        "Stage 12 · Chevron. Not cleared yet.",
        "Stage 13 · Anchor. Not reached yet.",
    ];
    for name in figures {
        assert!(app.has(Role::ListItem, name), "{name}");
    }
}

#[test]
fn a_figure_is_chosen_by_a_press_played_by_two_and_has_a_menu() {
    let mut app = sky();
    let hook = "Stage 3 · The Hook. In your sky.";
    app.click(Role::ListItem, hook);
    app.settle();
    app.expect(Role::Button, "Play stage 3");
    app.right_click(Role::ListItem, hook);
    app.settle();
    app.expect(Role::MenuItem, "Play stage 3");
    app.press("Escape");
    app.settle();
    app.right_click(
        Role::ListItem,
        "Stage 2 · Two Wings. In your sky, in gold. Best alone: 2,980.",
    );
    app.settle();
    app.expect(Role::MenuItem, "Play stage 2");
    app.press("Escape");
    app.settle();
    app.press("Shift+F10");
    app.settle();
    app.expect(Role::MenuItem, "Play stage 3");
    app.press("Escape");
    app.settle();
    let first = "Stage 1 · First Light. In your sky, in gold. Best alone: 2,310.";
    app.find(Role::ListItem, first).perform(dukui::access::Action::ShowMenu);
    app.settle();
    app.expect(Role::MenuItem, "Play stage 1");
    app.press("Escape");
    app.settle();
    app.double_click(Role::ListItem, hook);
    app.settle();
    assert_eq!(status(&mut app).stage.as_deref(), Some("Stage 3 · The Hook"));
}

/// A figure that was not reached can't be chosen: nothing of what is to come
/// is told but its number.
#[test]
fn a_figure_that_was_not_reached_is_not_played() {
    let mut app = sky();
    app.double_click(Role::ListItem, "Stage 13 · Anchor. Not reached yet.");
    app.settle();
    assert_eq!(status(&mut app).page, "home");
}
