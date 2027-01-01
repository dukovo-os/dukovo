// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The builder by the keys and by the mouse, and a wall that is tried.

use super::*;
use crate::walls::read;

/// The app with an empty wall in the builder.
fn building() -> TestApp {
    let mut app = app();
    app.run(AppCommand::NewWall);
    app.settle();
    assert_eq!(status(&mut app).page, "builder");
    app
}

/// The rows of the one wall that is kept.
fn rows(app: &mut TestApp) -> Vec<String> {
    app.settle();
    let file = std::fs::read(app.data_folder().join("walls/my-wall.rubble")).unwrap_or_default();
    let Ok(wall) = read(&file) else { return Vec::new() };
    wall.text().lines().skip(4).map(str::to_owned).collect()
}

#[test]
fn a_wall_is_built_by_the_keys_and_kept_at_once() {
    let mut app = building();
    app.expect(Role::Label, "Pick a material and draw.");
    assert!(rows(&mut app).is_empty(), "a wall with no brick is not kept");
    app.press("3");
    app.press("Space");
    assert_eq!(rows(&mut app), [".......t........"]);
    app.press("Right");
    app.press("Down");
    app.press("Space");
    app.expect(Role::Label, "1 brick holds on to nothing");
    app.press("Up");
    app.press("1");
    app.press("Space");
    assert_eq!(rows(&mut app), [".......tc.......", "........t......."]);
    app.expect(Role::Label, "3 bricks, and all of them hold.");
    app.press("Delete");
    app.press("Ctrl+Z");
    app.press("Ctrl+Z");
    assert_eq!(rows(&mut app), [".......t........", "........t......."]);
    app.press("Ctrl+Y");
    assert_eq!(rows(&mut app), [".......tc.......", "........t......."]);
}

#[test]
fn a_line_is_drawn_on_both_sides_and_undone_in_one_go() {
    let mut app = building();
    app.press("M");
    let middle = |app: &mut TestApp, name: &str| {
        let [left, top, wide, high] =
            app.find_nth(Role::GridCell, name, 0).place().expect("the cell shows");
        (f64::from(left) + f64::from(wide) / 2.0, f64::from(top) + f64::from(high) / 2.0)
    };
    let from = middle(&mut app, "No brick, column 2");
    let to = middle(&mut app, "No brick, column 5");
    app.press_at(from);
    app.drag_to(to);
    app.release_at(to);
    assert_eq!(rows(&mut app), [".cccc......cccc."]);
    app.press("Ctrl+Z");
    assert!(rows(&mut app).concat().chars().all(|letter| letter == '.'));
}

#[test]
fn a_faulty_wall_is_not_tried_and_a_good_one_at_once_and_escape_comes_back() {
    let mut app = building();
    app.press("Down");
    app.press("Space");
    app.press("F5");
    app.settle();
    assert_eq!(status(&mut app).page, "builder", "it would fall before the game starts");
    app.press("Up");
    app.press("Space");
    app.press("F5");
    app.settle();
    assert_eq!(status(&mut app).page, "field");
    app.press_code(KeyCode::Space);
    app.advance(Duration::from_millis(300));
    app.press("Escape");
    app.settle();
    assert_eq!(status(&mut app).page, "builder");
    assert_eq!(rows(&mut app), [".......c........", ".......c........"]);
    app.press("Escape");
    app.settle();
    let home = status(&mut app);
    assert_eq!((home.page.as_str(), home.game), ("home", None), "a trial is not kept");
}

#[test]
fn a_wall_gets_another_name_and_keeps_its_file() {
    let mut app = building();
    app.press("Space");
    app.press("F2");
    app.settle();
    app.press("Ctrl+A");
    app.type_text("Gate");
    app.press("Enter");
    app.settle();
    let file = std::fs::read_to_string(app.data_folder().join("walls/my-wall.rubble"));
    assert!(file.expect("it is kept").contains("name: Gate\n"));
}

#[test]
fn a_drag_that_begins_beside_the_wall_lays_nothing() {
    let mut app = building();
    app.press("Space");
    let [left, top, wide, high] =
        app.find_nth(Role::GridCell, "No brick, column 2", 13).place().expect("the cell shows");
    let last_row =
        (f64::from(left) + f64::from(wide) / 2.0, f64::from(top) + f64::from(high) / 2.0);
    let under = (last_row.0, last_row.1 + f64::from(high) * 3.0);
    app.press_at(under);
    app.drag_to(last_row);
    app.release_at(last_row);
    assert_eq!(rows(&mut app), [".......c........"]);
}

#[test]
fn a_window_that_closes_right_after_a_brick_has_kept_it() {
    let mut app = building();
    let folder = app.data_folder();
    for _ in 0..12 {
        app.press("Space");
        app.press("Down");
    }
    app.window(0).close();
    app.settle();
    let file = std::fs::read(folder.join("walls/my-wall.rubble")).expect("it is kept");
    assert_eq!(read(&file).expect("a wall").bricks().count(), 12);
}

#[test]
fn a_page_without_walls_has_one_button_that_starts_one() {
    let mut app = app();
    app.run(PreferencesCommand::Mode(Mode::Walls));
    app.click(Role::Button, "New wall");
    assert_eq!(status(&mut app).page, "builder");
    // An empty wall is not kept. The button below goes on with a game that
    // waits, so the page has it.
    app.press("Escape");
    app.run(BookCommand::Keep(samples::kept(samples::played(65))));
    app.settle();
    app.click(Role::Button, "New wall");
    assert_eq!(status(&mut app).page, "builder");
}
