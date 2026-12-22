// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Giving memory back (section 39.5 of the design): what DukUI can make
//! again first, then what the app's models and components say they can.
//!
//! An app whose windows have all been out of sight for 30 seconds does it
//! by itself, when the render thread gives the windows' pixels back too.
//! What is given back is made again when it next shows, and the person
//! sees no difference.

use dukui_platform::Platform;

use super::{AppHost, WindowHost};
use crate::TrimLevel;
use crate::render::{KEPT_HIDDEN, Note};

/// How long none of the app's windows has been seen.
#[derive(Debug, Default)]
pub(super) struct Unseen {
    /// Since when, on the frames' clock.
    since: Option<u64>,
    /// Whether memory was given back since.
    trimmed: bool,
}

impl<P: Platform> AppHost<P> {
    /// Gives memory back as `level` asks: DukUI's own caches, then each
    /// model's and component's, whose views are built again.
    pub(crate) fn trim(&mut self, level: TrimLevel) {
        let seen = self.app_windows().any(|window| !window.state.suspended);
        self.app.shared.pictures.trim(!seen);
        self.app.shared.shaper.trim();
        self.app.render.note(Note::Trim(level));
        self.app.runtime.trim(level);
    }

    /// Gives memory back once the app has gone unseen for long enough, at
    /// `now`.
    pub(super) fn turn_memory(&mut self, now: u64) {
        let hidden = |window: &WindowHost| window.state.suspended;
        if self.app_windows().next().is_none() || !self.app_windows().all(hidden) {
            self.unseen = Unseen::default();
            return;
        }
        let since = *self.unseen.since.get_or_insert(now);
        if !self.unseen.trimmed && now >= since.saturating_add(KEPT_HIDDEN) {
            self.unseen.trimmed = true;
            self.trim(TrimLevel::Hidden);
        }
    }

    /// The app's open windows without the inspector's, beside which the app
    /// is as it would be without one.
    fn app_windows(&self) -> impl Iterator<Item = &WindowHost> {
        self.windows.iter().filter(|window| window.open && self.app.inspector != Some(window.root))
    }

    /// When that is, on the frames' clock.
    pub(super) fn trim_due(&self) -> Option<u64> {
        let since = self.unseen.since.filter(|_| !self.unseen.trimmed)?;
        Some(since.saturating_add(KEPT_HIDDEN))
    }
}
