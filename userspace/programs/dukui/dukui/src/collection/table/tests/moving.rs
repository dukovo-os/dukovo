// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Columns the person moves, fits, hides and shows, and columns that leave
//! a table that is too narrow.

use super::{ColumnLayout, Files, Options, Reader, sent, showing, span};
use crate::access::{Action, Role};
use crate::layout::Vector;
use crate::testing::{Direction, Modifiers, TestApp};
use crate::widget::Length;

/// A table whose layout the app keeps, with the menu of columns.
const OPTIONS: Options = Options {
    app_layout: true,
    single_sort: false,
    quiet_header: false,
    sections: false,
    many: false,
    aids: false,
    leaves: false,
    starts: false,
    beside: false,
};

/// The headers that show, from the left.
fn headers(app: &mut TestApp) -> Vec<String> {
    app.settle();
    let tree = app.tree();
    let mut shown: Vec<_> = tree
        .order()
        .into_iter()
        .filter_map(|id| tree.node(id))
        .filter(|node| node.role == Reader::ColumnHeader)
        .map(|node| (node.at.map(|at| at[0]), node.name.clone()))
        .collect();
    shown.sort_unstable();
    shown.into_iter().map(|(_, name)| name).collect()
}

/// The last layout the table asked for.
fn asked() -> Option<ColumnLayout> {
    sent().into_iter().rev().find_map(|command| match command {
        Files::Layout(layout) => Some(layout),
        _ => None,
    })
}

/// The middle of the header of `name`, in points.
fn middle(app: &mut TestApp, name: &str) -> (f64, f64) {
    let (left, width) = span(app, Role::ColumnHeader, name);
    (f64::from(left) + f64::from(width) / 2.0, 10.0)
}

#[test]
fn a_header_dragged_past_the_next_one_s_middle_moves_its_column() {
    let mut app = showing(OPTIONS);
    let from = middle(&mut app, "Size");
    app.drag_by(from, Vector::new(-200.0, 0.0));
    assert_eq!(headers(&mut app), ["Size", "Name"]);
    let layout = asked().expect("the app was asked for a layout");
    assert_eq!((layout.position(&"size"), layout.position(&"name")), (Some(0), Some(1)));
    let (cell, name) = (span(&mut app, Role::Cell, "30"), span(&mut app, Role::RowHeader, "a.txt"));
    assert!(cell.0 < name.0, "the rows follow the headers");
}

#[test]
fn a_header_dragged_a_little_and_let_go_stays_and_does_not_sort() {
    let mut app = showing(OPTIONS);
    let from = middle(&mut app, "Size");
    app.drag_by(from, Vector::new(-20.0, 0.0));
    assert_eq!(headers(&mut app), ["Name", "Size"]);
    assert_eq!(sent(), []);
    app.click(Role::ColumnHeader, "Size");
    assert!(matches!(sent().as_slice(), [Files::Sort(_)]), "a click still sorts");
}

#[test]
fn a_header_let_go_by_the_system_goes_back() {
    let mut app = showing(OPTIONS);
    let from = middle(&mut app, "Size");
    app.press_at(from);
    app.drag_to((from.0 - 200.0, from.1));
    app.press("Escape");
    app.release_at((from.0 - 200.0, from.1));
    assert_eq!(headers(&mut app), ["Name", "Size"]);
    assert_eq!(asked(), None);
}

#[test]
fn right_to_left_a_header_moves_the_way_the_pointer_does() {
    let mut app = showing(OPTIONS);
    app.set_direction(Direction::RightToLeft);
    assert_eq!(headers(&mut app), ["Size", "Name"], "Name comes first, at the right");
    let from = middle(&mut app, "Size");
    app.drag_by(from, Vector::new(200.0, 0.0));
    assert_eq!(headers(&mut app), ["Name", "Size"]);
}

#[test]
fn a_table_that_keeps_its_layout_does_not_let_a_header_be_dragged_away() {
    let mut app = showing(Options { app_layout: false, ..OPTIONS });
    let from = middle(&mut app, "Size");
    app.drag_by(from, Vector::new(-200.0, 0.0));
    assert_eq!(headers(&mut app), ["Name", "Size"]);
}

#[test]
fn the_keyboard_moves_and_resizes_the_column_of_the_header_it_is_on() {
    let mut app = showing(OPTIONS);
    app.find(Role::ColumnHeader, "Size").perform(Action::Focus);
    let (_, width) = span(&mut app, Role::ColumnHeader, "Size");
    app.press("Shift+Left");
    assert_eq!(span(&mut app, Role::ColumnHeader, "Size").1, width - 8);
    app.press("Alt+Left");
    assert_eq!(headers(&mut app), ["Size", "Name"]);
    app.press("Shift+Right");
    assert_eq!(span(&mut app, Role::ColumnHeader, "Size").1, width, "the focus moved with it");
    app.press("Alt+Left");
    assert_eq!(headers(&mut app), ["Size", "Name"], "it is first already");
    app.press("Alt+Right");
    assert_eq!(headers(&mut app), ["Name", "Size"]);
}

#[test]
fn a_double_press_on_an_edge_fits_the_column_to_what_it_holds() {
    for app_layout in [false, true] {
        let mut app = showing(Options { app_layout, ..OPTIONS });
        let (left, before) = span(&mut app, Role::ColumnHeader, "Name");
        let edge = (f64::from(left + before) - 2.0, 10.0);
        app.press_at(edge);
        app.release_at(edge);
        app.press_at(edge);
        app.release_at(edge);
        let (_, fitted) = span(&mut app, Role::ColumnHeader, "Name");
        assert!((40..120).contains(&fitted), "as wide as its title and mark: {fitted}");
        assert_eq!(span(&mut app, Role::RowHeader, "a.txt").1, fitted);
        assert!(!sent().iter().any(|command| matches!(command, Files::Sort(_))));
    }
}

#[test]
fn the_menu_of_a_header_shows_and_hides_columns() {
    let mut app = showing(OPTIONS);
    app.right_click(Role::ColumnHeader, "Size");
    app.click(Role::CheckMenuItem, "Owner");
    assert_eq!(headers(&mut app), ["Name", "Size", "Owner"]);
    app.right_click(Role::ColumnHeader, "Name");
    app.click(Role::CheckMenuItem, "Size");
    assert_eq!(headers(&mut app), ["Name", "Owner"]);
    app.right_click(Role::ColumnHeader, "Name");
    assert!(!app.find(Role::CheckMenuItem, "Name").is_enabled(), "it always shows");
    app.press("Escape");
}

#[test]
fn the_menu_of_a_header_fits_the_columns_and_puts_them_back() {
    let mut app = showing(OPTIONS);
    let widths =
        |app: &mut TestApp| ["Name", "Size"].map(|name| span(app, Role::ColumnHeader, name).1);
    let declared = widths(&mut app);
    app.right_click(Role::ColumnHeader, "Size");
    app.click(Role::MenuItem, "Fit this one");
    let one = widths(&mut app);
    assert!(one[1] < declared[1] && one[0] > declared[0], "{declared:?} {one:?}");
    app.right_click(Role::ColumnHeader, "Size");
    app.click(Role::MenuItem, "Fit all");
    let all = widths(&mut app);
    assert!(all[1] == one[1] && all[0] < declared[0], "{one:?} {all:?}");
    app.right_click(Role::ColumnHeader, "Size");
    app.click(Role::MenuItem, "Put the columns back");
    assert_eq!(widths(&mut app), declared);
    assert_eq!(asked(), Some(ColumnLayout::new()));
}

#[test]
fn the_menu_key_opens_the_menu_of_the_header_the_keyboard_is_on() {
    let mut app = showing(OPTIONS);
    app.find(Role::ColumnHeader, "Name").perform(Action::Focus);
    app.press("Shift+F10");
    app.expect(Role::CheckMenuItem, "Owner");
}

#[test]
fn columns_leave_a_narrow_table_and_come_back() {
    let mut app = showing(Options { leaves: true, ..OPTIONS });
    assert_eq!(headers(&mut app), ["Name", "Size", "Owner"]);
    app.resize(300, 300);
    assert_eq!(headers(&mut app), ["Name", "Size"], "Owner leaves first");
    app.expect_none(Role::Cell, "root");
    app.expect(Role::Cell, "30");
    app.resize(200, 300);
    assert_eq!(headers(&mut app), ["Name"]);
    assert_eq!(span(&mut app, Role::RowHeader, "a.txt").1, 200, "Name has the room");
    app.resize(400, 300);
    assert_eq!(headers(&mut app), ["Name", "Size", "Owner"]);
    assert_eq!(asked(), None, "the layout stays as it was");
}

#[test]
fn larger_text_has_columns_leave_as_a_narrower_window_does() {
    let mut app = showing(Options { leaves: true, ..OPTIONS });
    app.set_text_size(200);
    assert_eq!(headers(&mut app), ["Name"]);
}

#[test]
fn a_column_is_not_made_so_wide_that_the_others_have_no_room() {
    let mut app = showing(Options { leaves: true, ..OPTIONS });
    let (left, width) = span(&mut app, Role::ColumnHeader, "Size");
    app.drag_by((f64::from(left + width) - 2.0, 10.0), Vector::new(300.0, 0.0));
    assert_eq!(headers(&mut app), ["Name", "Size", "Owner"], "none is pushed out");
    let owner = span(&mut app, Role::ColumnHeader, "Owner");
    assert_eq!(owner.0 + owner.1, 400, "the last still ends at the table's end");
    let layout = asked().expect("a width was asked for");
    assert_eq!(layout.width_of(&"size"), Some(Length::Fixed(140.0)));
}

#[test]
fn a_press_with_shift_on_a_header_that_moves_still_adds_a_sort_key() {
    let mut app = showing(OPTIONS);
    app.click_with(Role::ColumnHeader, "Size", Modifiers::SHIFT);
    let Some(Files::Sort(sorts)) = sent().pop() else { panic!("the table sorts") };
    assert_eq!(sorts.iter().count(), 2);
}
