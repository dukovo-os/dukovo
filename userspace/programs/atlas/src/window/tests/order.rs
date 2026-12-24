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
