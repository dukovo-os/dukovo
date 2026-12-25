// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A folder that is put in another order.

use std::time::SystemTime;

use dukui::layout::Vector;

use super::*;

/// A home with a folder "many", in which files made later have later names.
fn many() -> Scratch {
    let home = Scratch::new();
    for number in 0..200_u64 {
        let name = format!("many/{number:03}.txt");
        home.write(&name, "");
        let file = fs::File::options().write(true).open(home.path(&name)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_hours(1 + number)).unwrap();
    }
    home
}

/// Whether the file `name` is the first that shows, below the names of the
/// columns.
fn is_first_in_sight(app: &mut TestApp, name: &str) -> bool {
    if !app.find(Role::Table, "many").items().iter().any(|row| row == name) {
        return false;
    }
    let header = app.find(Role::ColumnHeader, "Name").place();
    let row = app.find(Role::Row, name).place();
    header.zip(row).is_some_and(|([_, header, _, height], [_, row, _, _])| {
        (0..2 * height).contains(&(row - header - height))
    })
}

#[test]
fn a_folder_that_is_put_in_another_order_shows_what_is_first_in_it() {
    let home = many();
    let mut app = atlas(&home, "many");
    app.expect(Role::Row, "000.txt");
    app.click(Role::ColumnHeader, "Changed");
    wait_for(&mut app, "the newest is not first", |app| is_first_in_sight(app, "199.txt"));
    // From another place in the list too.
    app.scroll(Role::Row, "190.txt", Vector::new(0.0, 2_000.0));
    assert!(!is_first_in_sight(&mut app, "199.txt"));
    app.click(Role::ColumnHeader, "Name");
    wait_for(&mut app, "the first name is not first", |app| is_first_in_sight(app, "000.txt"));
}

#[test]
fn the_keyboard_stays_in_the_list_as_the_pointer_puts_it_in_another_order() {
    let home = home();
    let mut app = atlas(&home, "documents");
    app.click(Role::Row, "letters");
    app.click(Role::ColumnHeader, "Changed");
    app.press("enter");
    wait_for(&mut app, "the folder did not open", |app| title(app) == "letters");
}

#[test]
fn a_name_that_is_being_typed_is_done_when_the_pointer_puts_the_list_in_another_order() {
    let home = home();
    let mut app = atlas(&home, "documents");
    app.click(Role::Row, "letters");
    app.press("f2");
    app.expect(Role::TextField, "Rename");
    app.click(Role::ColumnHeader, "Changed");
    app.expect_none(Role::TextField, "Rename");
    app.press("enter");
    wait_for(&mut app, "the folder did not open", |app| title(app) == "letters");
}

#[test]
fn the_menu_and_the_properties_are_of_the_chosen_file_after_a_click_on_a_column_s_header() {
    let home = home();
    let mut app = atlas(&home, "documents/letters");
    app.click(Role::Row, "anna.txt");
    app.click(Role::ColumnHeader, "Name");
    app.press("shift+f10 r enter");
    app.settle();
    assert_eq!(app.focused().expect("the name has the keyboard").value(), "anna.txt");
    app.press("escape");
    app.click(Role::ColumnHeader, "Name");
    app.press("alt+enter");
    assert!(app.window(1).title().contains("anna.txt"));
    app.settle();
    app.press("tab");
    assert_eq!(app.focused().expect("the name has the keyboard").value(), "anna.txt");
    app.press("shift+tab escape");
    app.expect(Role::Row, "anna.txt");
}
