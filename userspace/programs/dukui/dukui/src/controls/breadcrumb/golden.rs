// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the breadcrumb in the 12 variants and at the three
//! size classes (see `testing::Variants`): Files' path with room, and
//! folded into its menu.

use super::tests::{DEEP, app_of};
use crate::access::Role;
use crate::testing::Variants;

#[test]
fn a_breadcrumb_with_room_in_its_variants() {
    let mut app = app_of(&DEEP);
    app.resize(420, 60);
    app.snapshot_in("breadcrumb", Variants::ALL | Variants::SIZE_CLASSES);
}

#[test]
fn a_breadcrumb_that_folds_in_its_variants() {
    let mut app = app_of(&DEEP);
    app.resize(230, 60);
    app.snapshot_in("breadcrumb-folded", Variants::ALL);
}

#[test]
fn an_open_fold_in_its_variants() {
    let mut app = app_of(&DEEP);
    app.resize(230, 160);
    app.click(Role::PopupButton, "Earlier places");
    app.settle();
    app.snapshot_in("breadcrumb-menu", Variants::DEFAULT);
}
