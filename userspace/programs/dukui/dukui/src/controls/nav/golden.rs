// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the navigation pane in the 12 variants (see
//! `testing::Variants`): Settings' pages in two sections with one marked,
//! Files' folders as a tree, open and with a row closed, and pages with
//! pictures of the app's own.

use super::tests::{Kind, Spot, app_of};
use crate::access::Role;
use crate::testing::Variants;

#[test]
fn a_pane_of_pages_in_its_variants() {
    let mut app = app_of(Kind::Pages, Spot::Display);
    app.resize(320, 200);
    app.snapshot_in("nav-pane", Variants::ALL);
}

#[test]
fn a_pane_of_folders_in_its_variants() {
    let mut app = app_of(Kind::Folders, Spot::Projects);
    app.resize(320, 200);
    app.snapshot_in("nav-pane-tree", Variants::ALL);
}

#[test]
fn a_pane_with_a_closed_row_and_the_keys_on_a_row_in_its_variants() {
    let mut app = app_of(Kind::Folders, Spot::Music);
    app.resize(320, 200);
    app.press("Tab");
    app.press("Home");
    app.press("Left");
    app.expect(Role::TreeItem, "Documents");
    app.snapshot_in("nav-pane-closed", Variants::DEFAULT | Variants::SIZE_CLASSES);
}

#[test]
fn a_pane_of_groups_in_its_variants() {
    let mut app = app_of(Kind::Groups, Spot::Projects);
    app.resize(320, 260);
    app.snapshot_in("nav-pane-groups", Variants::ALL);
}

#[test]
fn a_pane_of_large_rows_in_its_variants() {
    let mut app = app_of(Kind::Large, Spot::Display);
    app.resize(420, 240);
    app.snapshot_in("nav-pane-large", Variants::ALL);
}

#[test]
fn a_pane_with_pictures_for_icons_in_its_variants() {
    let mut app = app_of(Kind::Drawn, Spot::Display);
    app.resize(320, 120);
    app.snapshot_in("nav-pane-drawn", Variants::ALL);
}
