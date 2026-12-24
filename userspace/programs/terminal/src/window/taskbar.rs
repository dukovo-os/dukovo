// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window's button on the taskbar shows: how far the program in
//! one of its tabs says it is (`OSC 9;4`), and that a program rang the
//! bell while the person was elsewhere.

use crate::tab::Tab;
use wayland_client::Proxy;
use window_protocols::client::Taskbar;
use window_protocols::shell::Progress;

use super::Window;

impl Window {
    /// How far the tab in front is, or else the first tab that says it is
    /// somewhere, with how much of 1000 is done.
    pub(super) fn progress(&self) -> (Progress, u32) {
        let front = std::iter::once(&self.tabs[self.front]);
        let mut said = front.chain(&self.tabs).map(Tab::progress);
        said.find(|(kind, _)| *kind != Progress::None).unwrap_or_default()
    }

    /// Tells `taskbar` what changed of the window's button. A window that
    /// is no window server's yet keeps it for later.
    pub fn tell_taskbar(&mut self, taskbar: &Taskbar) {
        let progress = self.progress();
        let Some(shown) = &mut self.shown else { return };
        let toplevel = shown.toplevel.id();
        // A window server that is gone is found when the connection is
        // next read, and the window is then told to the next one.
        if progress != shown.progress
            && taskbar.set_progress(&toplevel, progress.0, progress.1).is_ok()
        {
            shown.progress = progress;
        }
        if std::mem::take(&mut self.rang) {
            let _ = taskbar.request_attention(&toplevel);
        }
    }
}
