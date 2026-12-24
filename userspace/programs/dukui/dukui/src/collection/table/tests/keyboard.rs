// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the keyboard is after the pointer pressed a header.

use super::{Files, Options, Order, Sorts, sent, showing, shown_order, span};
use crate::access::Role;
use crate::layout::Vector;
use crate::testing::TestApp;

/// Whether the element of `role` called `name` has the keyboard.
fn keyboard_on(app: &mut TestApp, role: Role, name: &str) -> bool {
    let wanted = app.find(role, name).id();
    app.focused().is_some_and(|focused| focused.id() == wanted)
}

/// Drags the end edge of the header of the names by 20 pixels, and then the
/// header itself past the next.
fn resize_and_move(app: &mut TestApp) {
    let (left, width) = span(app, Role::ColumnHeader, "Name");
    let top = f64::from(app.find(Role::ColumnHeader, "Name").place().expect("it shows")[1]) + 8.0;
    let edge = f64::from(left + width) - 2.0;
    app.drag_by((edge, top), Vector::new(-20.0, 0.0));
    assert_eq!(span(app, Role::ColumnHeader, "Name").1, width - 20);
    app.drag_by((f64::from(left) + 20.0, top), Vector::new(f64::from(width), 0.0));
    assert_ne!(span(app, Role::ColumnHeader, "Name").0, left, "the header moved");
}

#[test]
fn a_press_on_a_header_leaves_the_keyboard_on_the_row_it_is_on() {
    let mut app = showing(Options { app_layout: true, beside: true, ..Options::default() });
    app.click(Role::RowHeader, "b.txt");
    assert!(keyboard_on(&mut app, Role::Row, "b.txt"));
    app.click(Role::ColumnHeader, "Size");
    assert!(keyboard_on(&mut app, Role::Row, "b.txt"));
    resize_and_move(&mut app);
    assert!(keyboard_on(&mut app, Role::Row, "b.txt"));
    // The next key goes on from that row, in the new order.
    app.press("Down");
    assert!(app.find(Role::Row, "a.txt").is_selected());
}

#[test]
fn a_press_on_a_header_brings_the_keyboard_to_the_rows_from_elsewhere() {
    let clicked = |app: &mut TestApp| app.click(Role::ColumnHeader, "Size");
    for press in [clicked, resize_and_move] {
        let mut app = showing(Options { app_layout: true, beside: true, ..Options::default() });
        app.press("Tab");
        app.press("Shift+Tab");
        assert!(keyboard_on(&mut app, Role::Button, "Go to the files"));
        press(&mut app);
        app.press("Home");
        let first = shown_order(&mut app)[0];
        assert!(keyboard_on(&mut app, Role::Row, first));
    }
}

#[test]
fn tab_still_reaches_the_headers_where_a_press_leaves_it() {
    let mut app = showing(Options { app_layout: true, beside: true, ..Options::default() });
    app.click(Role::RowHeader, "b.txt");
    app.press("Shift+Tab");
    assert!(keyboard_on(&mut app, Role::ColumnHeader, "Size"));
    app.press("Enter");
    assert_eq!(sent().last(), Some(&Files::Sort(Sorts::by(Order::Size))));
    app.click(Role::ColumnHeader, "Name");
    assert!(keyboard_on(&mut app, Role::ColumnHeader, "Size"));
    let width = span(&mut app, Role::ColumnHeader, "Size").1;
    app.press("Shift+Right");
    assert_eq!(span(&mut app, Role::ColumnHeader, "Size").1, width + 8);
}
