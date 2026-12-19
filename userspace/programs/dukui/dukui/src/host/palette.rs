// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The command palette and the shortcuts window (sections 9.9 and 20.5).

use dukui_platform::Platform;

use super::WindowHost;

impl<P: Platform> WindowHost<P> {
    /// Opens the command palette over the window.
    pub(super) fn open_palette(&mut self) {}

    /// Opens the window that lists the shortcuts.
    pub(super) fn show_shortcuts(&mut self) {}
}
