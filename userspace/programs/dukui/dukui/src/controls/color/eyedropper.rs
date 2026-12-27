// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the person can pick a color from the screen here. It is asked in
//! this one place, by the chooser's button "Pick from screen".
//!
//! The window server has no magnifier that gives an app one pixel, so there
//! is none on Dukovo and the button does not show (docs/deferred.md). A
//! `TestApp` has a test screen, its window's own picture, which
//! `TestApp::pick_color_at` picks from.

#[cfg(any(test, feature = "testing"))]
use std::cell::Cell;

#[cfg(any(test, feature = "testing"))]
thread_local! {
    /// Whether the windows of this thread have a test screen.
    static TEST_SCREEN: Cell<bool> = const { Cell::new(false) };
}

/// Gives this thread's windows a test screen to pick from.
#[cfg(feature = "testing")]
pub(crate) fn have_test_screen() {
    TEST_SCREEN.set(true);
}

/// Whether the person can pick a color from the screen.
pub(super) fn is_there() -> bool {
    #[cfg(any(test, feature = "testing"))]
    let is_there = TEST_SCREEN.get();
    #[cfg(not(any(test, feature = "testing")))]
    let is_there = false;
    is_there
}
