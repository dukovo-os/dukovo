// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `check_accessibility`: the window held to the screen reader's rules
//! (`inspector/check.rs`).

use super::TestApp;
use crate::inspector::check::{Window, check};

impl TestApp {
    /// Checks the window against the screen reader's rules: every control
    /// named, every image and icon described or decorative, at least 24
    /// by 24 logical pixels for a finger on every control, however small
    /// it is drawn and near others, every name holding the label its
    /// control shows, names that tell controls apart, every control that
    /// can be used reached by keyboard, and every drag with a Cut, Copy
    /// or Move To command that the keyboard reaches from its element.
    ///
    /// # Panics
    ///
    /// When any element breaks a rule, naming each element and the rule.
    pub fn check_accessibility(&mut self) {
        let failures = self.broken_rules();
        assert!(
            failures.is_empty(),
            "the window breaks {} of the screen reader's rules:\n  {}",
            failures.len(),
            failures.join("\n  ")
        );
    }

    /// Every rule the window breaks, each naming the element and the rule.
    pub(super) fn broken_rules(&mut self) -> Vec<String> {
        self.start();
        let text_size = self.text_size();
        let reachable = self.reachable_numbers();
        let rooms = self.engine().host.shown().tree().rooms_for_a_finger();
        let given = self.engine().host.shown().tree().given_names();
        let rows = self.engine().host.shown().tree().row_numbers();
        let twinless = self.engine_mut().host.drags_without_twin();
        let tree = self.reader();
        let window = Window {
            tree,
            text_size,
            reachable: &reachable,
            rooms: &rooms,
            given: &given,
            rows: &rows,
            twinless,
        };
        check(window)
    }
}
