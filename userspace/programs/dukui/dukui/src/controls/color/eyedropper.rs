// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the person can pick a color from the screen here. It is asked in
//! this one place, by the chooser's button "Pick from Screen".
//!
//! The window server has the magnifier (`pick_color` of dukovo-capture(7)),
//! and tells the app the one color the person pointed at. Where the window
//! server has none the button does not show. The screen of a `TestApp` is
//! its window's own picture, which `TestApp::pick_color_at` picks from.

use std::cell::Cell;

thread_local! {
    /// What the window server of this thread's windows said when the app
    /// connected to it.
    static IS_THERE: Cell<bool> = const { Cell::new(false) };
}

/// The window server lets the person pick a color, if `is_there`.
pub(crate) fn report(is_there: bool) {
    IS_THERE.set(is_there);
}

/// Whether the person can pick a color from the screen.
pub(super) fn is_there() -> bool {
    IS_THERE.get()
}
