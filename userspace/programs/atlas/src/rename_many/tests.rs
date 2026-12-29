// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet played in a window on a folder of its own.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::{TestApp, Variants};
use dukui::widget::Direction;
use file_kit::places::Where;

use crate::kept::Kept;
use crate::pane::Left;
use crate::pictured::Pictured;
use crate::scratch::Scratch;
use crate::window::Atlas;

/// A window on a folder that holds `files`, with everything in it chosen
/// and the sheet for the names open.
fn sheet(scratch: &Scratch, files: &[&str]) -> TestApp {
    for name in files {
        scratch.write(&format!("folder/{name}"), name);
    }
    let common = scratch.common();
    let folder = Where::Folder(scratch.path("folder"));
    let app = App::new("org.dukovo.atlas")
        .model_with(move || common)
        .model_with(|| Pictured::new(Shared::of_app()))
        .stored::<Kept>()
        .window(move || Atlas::at(folder.clone(), Left::default()).window());
    let mut app = TestApp::new(app);
    app.settle();
    app.press("Ctrl+A");
    app.press("F2");
    app
}

fn typed(app: &mut TestApp, field: &str, text: &str) {
    app.click(Role::TextField, field);
    app.type_text(text);
}

fn can_rename(app: &mut TestApp, count: usize) -> bool {
    let words = if count == 0 { "Rename".to_owned() } else { format!("Rename {count}") };
    app.find(Role::Button, &words).is_enabled()
}

#[test]
fn numbered_names_show_beside_the_old_ones_as_they_are_typed() {
    let scratch = Scratch::new();
    let mut app = sheet(&scratch, &["a.txt", "b.txt"]);
    app.expect(Role::Heading, "Rename 2 items");
    assert!(!can_rename(&mut app, 0), "nothing was typed yet");
    typed(&mut app, "Name", "Lake {n}");
    app.expect(Role::ListItem, "a.txt becomes Lake 1.txt");
    app.expect(Role::ListItem, "b.txt becomes Lake 2.txt");
    assert!(can_rename(&mut app, 2));
}

#[test]
fn numbers_go_by_the_order_of_the_rows() {
    let scratch = Scratch::new();
    let mut app = sheet(&scratch, &["a.txt", "b.txt", "c.txt"]);
    // They stay chosen as the rows are put in another order.
    app.press("Escape");
    app.click(Role::ColumnHeader, "Name");
    app.settle();
    app.press("F2");
    typed(&mut app, "Name", "Lake {n}");
    app.expect(Role::ListItem, "c.txt becomes Lake 1.txt");
    app.expect(Role::ListItem, "a.txt becomes Lake 3.txt");
}

#[test]
fn the_sheet_looks_as_drawn_and_fits_a_small_screen() {
    let scratch = Scratch::new();
    let mut app = sheet(&scratch, &["IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg"]);
    typed(&mut app, "Name", "At the lake {n}");
    app.settle();
    app.find(Role::Dialog, "Rename 3 items").snapshot("rename-many");
    app.resize(640, 480);
    let large = Variants::one(Scheme::Light, 200, Direction::LeftToRight);
    app.snapshot_in("rename-many-small", large);
}

#[test]
fn a_chip_puts_its_sign_into_the_name() {
    let scratch = Scratch::new();
    let mut app = sheet(&scratch, &["a.txt", "b.txt"]);
    typed(&mut app, "Name", "x ");
    app.click(Role::Button, "{old} old name");
    app.expect(Role::ListItem, "a.txt becomes x a.txt");
}

#[test]
fn names_that_clash_are_said_and_hold_the_button() {
    let scratch = Scratch::new();
    let mut app = sheet(&scratch, &["a.txt", "b.txt"]);
    typed(&mut app, "Name", "same");
    app.expect(Role::ListItem, "a.txt cannot become same.txt. Two files would get this name");
    assert!(!can_rename(&mut app, 2));
    app.press("Enter");
    app.expect(Role::Heading, "Rename 2 items");
}

#[test]
fn a_hidden_file_that_has_the_name_is_in_the_way() {
    let scratch = Scratch::new();
    // Hidden files are not listed, so only the folder itself tells.
    scratch.write("folder/.a.txt", "hidden");
    let mut app = sheet(&scratch, &["a.txt", "b.txt"]);
    app.click(Role::RadioButton, "Add words");
    typed(&mut app, "Words", ".");
    app.expect(
        Role::ListItem,
        "a.txt cannot become .a.txt. There is already a file with that name",
    );
    assert!(!can_rename(&mut app, 2));
}

#[test]
fn words_are_replaced_and_escape_leaves_the_sheet() {
    let scratch = Scratch::new();
    let mut app = sheet(&scratch, &["old one.txt", "old two.txt"]);
    app.click(Role::RadioButton, "Replace words");
    typed(&mut app, "Find", "old");
    typed(&mut app, "Put there", "new");
    app.expect(Role::ListItem, "old two.txt becomes new two.txt");
    assert!(can_rename(&mut app, 2));
    app.press("Escape");
    app.expect_none(Role::Heading, "Rename 2 items");
}

#[test]
fn the_button_asks_for_the_work_and_closes_the_sheet() {
    let scratch = Scratch::new();
    let mut app = sheet(&scratch, &["1", "2", "keep"]);
    typed(&mut app, "Name", "{n}");
    // Two of the three keep the number they have.
    app.click(Role::Button, "Rename 1");
    app.settle();
    app.expect_none(Role::Heading, "Rename 3 items");
    // No docd answers a test, which the window says.
    app.expect(Role::Alert, "The file service does not answer");
}

#[test]
fn thousands_of_names_are_worked_out_beside_the_window() {
    let scratch = Scratch::new();
    let names: Vec<String> = (0..=super::AT_ONCE).map(|number| format!("f{number:05}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut app = sheet(&scratch, &names);
    typed(&mut app, "Name", "n {n}");
    app.settle();
    app.expect(Role::ListItem, "f00000 becomes n 1");
    assert!(app.find(Role::Button, "Rename 2,001").is_enabled());
}
