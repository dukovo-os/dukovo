// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `check_accessibility`: the window held to the screen reader's rules
//! (`inspector/check.rs`).

use dukui_render::geometry::Size;

use super::TestApp;
use crate::inspector::check::{Finding, Window, check};

impl TestApp {
    /// Checks the window against the screen reader's rules: every control
    /// named, every image and icon described or decorative, at least 24
    /// by 24 logical pixels for a finger on every control, however small
    /// it is drawn and near others, every name holding the label its
    /// control shows, names that tell controls apart, every control that
    /// can be used reached by keyboard, and every drag with a Cut, Copy
    /// or Move To command that the keyboard reaches from its element. What a
    /// [`pan`](crate::pan) takes is something the keyboard works on, and what
    /// a [`long_press`](crate::long_press) sends a control, a menu or a
    /// shortcut sends as well.
    ///
    /// # Panics
    ///
    /// When any element breaks a rule, naming each element and the rule.
    pub fn check_accessibility(&mut self) {
        let text_size = self.text_size();
        let failures: Vec<_> =
            self.broken_rules(text_size).into_iter().map(|broken| broken.what).collect();
        assert!(
            failures.is_empty(),
            "the window breaks {} of the screen reader's rules:\n  {}",
            failures.len(),
            failures.join("\n  ")
        );
    }

    /// Every rule the window breaks, each naming the element and the rule.
    /// The finger that needs room is one for text of `text_size`: the
    /// window's own, or 1 for a finger that does not grow with the text.
    pub(super) fn broken_rules(&mut self, text_size: f64) -> Vec<Finding> {
        self.start();
        let larger = self.text_size() / text_size;
        let reachable = self.reachable_numbers();
        let mut rooms = self.engine().host.shown().tree().rooms_for_a_finger();
        for (_, room) in &mut rooms {
            *room = Size::new(room.width * larger, room.height * larger);
        }
        let shown = self.engine().host.shown().tree();
        let (parts, given) = (shown.numbers_of_focusable_parts(), shown.given_names());
        let in_lines = shown.numbers_of_parts_in_lines();
        let rows = shown.row_numbers();
        let undescribed = shown.numbers_of_undescribed_drawings();
        let alike = self.engine_mut().host.controls_alike();
        let twinless = self.engine_mut().host.drags_without_twin();
        let gestures = self.engine_mut().host.gestures_alone();
        let tree = self.reader();
        let window = Window {
            tree,
            text_size,
            reachable: &reachable,
            parts: &parts,
            in_lines: &in_lines,
            rooms: &rooms,
            given: &given,
            alike: &alike,
            rows: &rows,
            undescribed: &undescribed,
            twinless,
            gestures,
        };
        check(window)
    }
}
