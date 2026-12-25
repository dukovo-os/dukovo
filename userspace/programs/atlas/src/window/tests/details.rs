// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The details at the foot of the window, which are two lines high until
//! they are pulled up.

use dukui::layout::Vector;

use super::*;

/// Where the details begin, and how high they are.
fn place(app: &mut TestApp) -> (i32, i32) {
    let [_, top, _, height] = app.find(Role::Group, "Details").place().expect("they show");
    (top, height)
}

/// Pulls the edge of the details `by` points up, or down where it is
/// negative.
fn pull(app: &mut TestApp, by: i32) {
    let (top, _) = place(app);
    app.drag_by((640.0, f64::from(top)), Vector::new(0.0, f64::from(-by)));
    // Longer than between the presses of a double-click.
    app.advance(Duration::from_secs(1));
}

#[test]
fn details_that_are_pulled_up_show_more_facts_and_fewer_again_on_the_way_down() {
    let home = home();
    let mut app = atlas(&home, "documents/letters");
    app.click(Role::Row, "anna.txt");
    let (top, height) = place(&mut app);
    assert_eq!(height, 64);
    app.expect(Role::Label, "Changed:");
    app.expect_none(Role::Label, "Owner:");

    pull(&mut app, 48);
    assert_eq!(place(&mut app), (top - 48, 64 + 48));
    app.expect(Role::Label, "Changed:");
    app.expect(Role::Label, "Owner:");
    app.expect(Role::Label, "On the drive:");

    pull(&mut app, -300);
    assert_eq!(place(&mut app).1, 64, "they are never lower than two lines");
    app.expect_none(Role::Label, "Owner:");
}

#[test]
fn a_folder_with_nothing_chosen_says_how_many_folders_and_files_it_has() {
    let home = home();
    let mut app = atlas(&home, "documents/letters");
    app.expect_none(Role::Label, "Folders:");
    pull(&mut app, 32);
    app.expect(Role::Label, "Folders:");
    app.expect(Role::Label, "Files:");
}

#[test]
fn details_that_are_hidden_leave_the_folder_the_room_and_come_back_as_high() {
    let home = home();
    let mut app = atlas(&home, "documents/letters");
    pull(&mut app, 32);
    let was = place(&mut app);
    app.press("Ctrl+Shift+D");
    app.settle();
    app.expect_none(Role::Group, "Details");
    app.press("Ctrl+Shift+D");
    app.settle();
    assert_eq!(place(&mut app), was);
}
