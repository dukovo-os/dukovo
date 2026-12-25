// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When an app first shows, for `dukovo run`, which says it: "window open,
//! 760 by 480, first frame after 41 ms".

use dukui_platform::{Platform, Size};

use super::{AppHost, WindowHost};

/// Who is told once the first of the app's windows has its first frame on
/// the way to the screen.
pub(super) struct First {
    /// When the app started, on the frames' clock.
    since: u64,
    tell: Box<dyn FnOnce(FirstFrame)>,
}

/// An app's first frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FirstFrame {
    /// How many milliseconds after the app's start it came.
    pub(crate) after_ms: u64,
    /// How large its window is.
    pub(crate) size: Size,
}

impl<P: Platform> AppHost<P> {
    /// Tells `tell` of the app's first frame, once. The app started `since`
    /// on the frames' clock.
    pub(crate) fn tell_first_frame(&mut self, since: u64, tell: impl FnOnce(FirstFrame) + 'static) {
        self.first = Some(First { since, tell: Box::new(tell) });
    }

    /// Tells of the first frame, if the render thread has said since the
    /// last turn that it is drawn.
    pub(super) fn turn_first_frame(&mut self, now: u64) {
        let is_drawn = |window: &&WindowHost| window.shown.drawn > 0;
        if self.first.is_some()
            && let Some(size) = self.windows.iter().find(is_drawn).map(|window| window.size)
            && let Some(First { since, tell }) = self.first.take()
        {
            tell(FirstFrame { after_ms: now.saturating_sub(since) / 1_000_000, size });
        }
    }
}
