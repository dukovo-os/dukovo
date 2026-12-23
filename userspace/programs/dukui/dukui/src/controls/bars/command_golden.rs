// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the command bar in the 12 variants and at the three
//! size classes (see `testing::Variants`): Files' bar with room, with its
//! last entries in More, and with a layout the person arranged.

use super::command_tests::{Shape, app_named, app_of};
use crate::access::Role;
use crate::testing::Variants;

#[test]
fn a_command_bar_with_room_in_its_variants() {
    let mut app = app_of(Shape::Lines);
    app.snapshot_in("command-bar", Variants::ALL | Variants::SIZE_CLASSES);
}

#[test]
fn a_command_bar_with_entries_in_more_in_its_variants() {
    let mut app = app_of(Shape::KeepHelp);
    app.resize(360, 120);
    app.snapshot_in("command-bar-more", Variants::DEFAULT | Variants::SIZE_CLASSES);
}

#[test]
fn an_open_more_menu_in_its_variants() {
    let mut app = app_of(Shape::Plain);
    app.resize(300, 220);
    app.click(Role::PopupButton, "More");
    app.settle();
    app.snapshot_in("command-bar-menu", Variants::DEFAULT);
}

#[test]
fn the_customize_toolbar_dialog_in_its_variants() {
    let mut app = app_named(Shape::Customizable, "files-golden");
    app.right_click(Role::Toolbar, "");
    app.click(Role::MenuItem, "Customize Toolbar");
    app.settle();
    app.snapshot_in("command-bar-customize", Variants::ALL);
}

#[test]
fn a_command_bar_with_menus_in_its_variants() {
    let mut app = app_of(Shape::Menus);
    app.snapshot_in("command-bar-menus", Variants::ALL | Variants::SIZE_CLASSES);
}
