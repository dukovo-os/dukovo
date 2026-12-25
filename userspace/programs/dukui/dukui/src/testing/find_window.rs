// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows of other programs in a test: which processes have one, and
//! whose the app showed the person.

use super::TestApp;

impl TestApp {
    /// Has `processes`, of other programs, and no more of them have a
    /// window, as `cx.find_window_of` tells and `cx.show_window_of` shows
    /// it. At first none has.
    pub fn give_windows_to(&mut self, processes: impl IntoIterator<Item = u64>) {
        self.start();
        self.engine_mut().host.platform_mut().give_windows_to(processes);
    }

    /// The processes whose window the app showed the person
    /// (`cx.show_window_of`), in order.
    pub fn windows_shown(&mut self) -> Vec<u64> {
        self.settle_work();
        self.engine().host.platform().windows_shown().to_vec()
    }
}
