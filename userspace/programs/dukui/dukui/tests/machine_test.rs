// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `#[dukui::test(machine)]` as an app writes it: it compiles against the
//! library, and `cargo test` lists it and does not run it.

#![forbid(unsafe_code)]
#![cfg(feature = "testing")]

use dukui::access::Role;

/// Run by `dukovo test` alone, under the name `dukovo test` knows it by.
#[dukui::test(machine)]
fn a_press_counts(app: &mut dukui::testing::MachineApp) {
    app.click(Role::Button, "Increment");
    app.expect(Role::Heading, "Count: 1");
}
