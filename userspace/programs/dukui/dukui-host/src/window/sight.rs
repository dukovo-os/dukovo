// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether anybody sees the window: an app that nobody sees draws nothing.

/// What is known of it.
#[derive(Debug)]
pub(super) struct Sight {
    /// The window shows, as the app has drawn something.
    pub open: bool,
    /// Another window covers all of it. macOS says so of one that does not
    /// show yet, too.
    pub covered: bool,
    pub minimized: bool,
    /// What the app was told: at first that it is seen.
    told: bool,
}

impl Sight {
    pub fn new() -> Sight {
        Sight { open: false, covered: false, minimized: false, told: true }
    }

    /// Whether the app is seen, where it was told otherwise. One whose
    /// window does not show yet counts as seen: it shows once the app drew.
    pub fn news(&mut self) -> Option<bool> {
        let seen = !self.open || !(self.covered || self.minimized);
        (std::mem::replace(&mut self.told, seen) != seen).then_some(seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_whose_window_does_not_show_yet_is_seen_so_that_it_draws() {
        let mut sight = Sight::new();
        sight.covered = true;
        assert_eq!(sight.news(), None);
        sight.open = true;
        assert_eq!(sight.news(), Some(false), "it opened behind another");
    }

    #[test]
    fn a_window_that_is_covered_or_minimized_is_not_seen() {
        let mut sight = Sight { open: true, ..Sight::new() };
        assert_eq!(sight.news(), None);
        sight.minimized = true;
        assert_eq!(sight.news(), Some(false));
        sight.covered = true;
        assert_eq!(sight.news(), None, "it was told already");
        sight.minimized = false;
        assert_eq!(sight.news(), None, "it is back, and covered");
        sight.covered = false;
        assert_eq!(sight.news(), Some(true));
    }
}
