// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of a page stack in the 12 variants and at the three
//! size classes (see `testing::Variants`): Settings on its second page,
//! with Back naming the page below, as sheet 7 of the mockups shows.

use super::tests::Settings;
use crate::access::Role;
use crate::testing::{TestApp, Variants};

#[test]
fn a_page_stack_in_the_middle_of_its_path_in_its_variants_and_size_classes() {
    let mut app = TestApp::showing(Settings::new());
    app.settle();
    app.click(Role::Button, "Network settings");
    app.settle();
    app.snapshot_in("pages", Variants::ALL | Variants::SIZE_CLASSES);
}
