// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the app's taskbar button shows beside its icon, as the window
//! server is told it: the progress of each window (`.taskbar_progress`),
//! the count (`cx.set_badge`) and that the app asks for the person
//! (`cx.request_attention`). A window server with no taskbar to tell
//! answers [`PlatformError::Lacks`], and nothing is said.

use dukui_platform::{Platform, PlatformError, WindowId};

use super::AppHost;
use crate::{context, log};

/// What the window server was last told of the app as a whole.
#[derive(Debug, Default)]
pub(super) struct Told {
    badge: u32,
    attention: bool,
}

/// Says in the log that the window server could not be told, unless it has
/// no way to hear.
pub(super) fn said(told: Result<(), PlatformError>) {
    match told {
        Ok(()) | Err(PlatformError::Lacks(_)) => {}
        Err(error) => log::info(format_args!("the taskbar could not be told: {error}")),
    }
}

impl<P: Platform> AppHost<P> {
    /// Tells the window server the count and the wish for attention, if
    /// they changed. It passes both over while the app has no window, so
    /// they are said once it has one.
    pub(super) fn tell_taskbar(&mut self) {
        let windows: Vec<WindowId> =
            self.windows.iter().filter(|window| window.open).map(|window| window.id).collect();
        if windows.is_empty() {
            self.told_taskbar = Told::default();
            return;
        }
        let (badge, attention) = context::taskbar();
        let badge = badge.unwrap_or(0);
        if badge != self.told_taskbar.badge {
            said(self.app.platform.set_badge(badge));
            self.told_taskbar.badge = badge;
        }
        if attention && !self.told_taskbar.attention {
            // The first window that can ask: a popup or a panel cannot.
            let _ = windows.iter().any(|&id| self.app.platform.request_attention(id).is_ok());
        }
        self.told_taskbar.attention = attention;
    }
}
