// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the windows of a program that does not answer look
//! ([`crate::answers`]): each says so after its title, and its content is
//! dimmed by a quarter, so that a picture that no longer changes is not
//! taken for one that is up to date. The frame works as ever: the window is
//! windowd's to move, to minimize and to close.

use std::borrow::Cow;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use window_frame::{Canvas, Colour, Layout};

use super::{Framed, Windows};

/// What the title says after the window's own.
const NOT_ANSWERING: &str = " (not answering)";

/// What stands for the title of a window that has none.
const UNTITLED: &str = "Window";

/// How much the dimming covers of the content: a quarter.
const DIM_COVER: u8 = 64;

impl Framed {
    /// The title as the person reads it: of a window whose program does not
    /// answer, it says that too.
    pub fn title_shown(&self) -> Cow<'_, str> {
        match (self.stuck, self.title.as_str()) {
            (false, title) => title.into(),
            (true, "") => format!("{UNTITLED}{NOT_ANSWERING}").into(),
            (true, title) => format!("{title}{NOT_ANSWERING}").into(),
        }
    }

    /// Whether its program does not answer.
    pub fn stuck(&self) -> bool {
        self.stuck
    }
}

impl Windows {
    /// Has each window look as one whose program answers or does not, which
    /// `stuck` says of the window's surface. Returns whether any changed.
    pub fn mark_stuck(&mut self, stuck: impl Fn(&WlSurface) -> bool) -> bool {
        let mut changed = false;
        for framed in &mut self.framed {
            let now = framed.window.toplevel().is_some_and(|top| stuck(top.wl_surface()));
            changed |= core::mem::replace(&mut framed.stuck, now) != now;
        }
        changed
    }
}

/// Dims what the program draws of the window whose frame has `layout`.
pub(super) fn dim(canvas: &mut Canvas<'_>, layout: &Layout) {
    canvas.clear();
    for part in [Some(layout.content), layout.region].into_iter().flatten() {
        canvas.fill(part, Colour::BLACK.covering(DIM_COVER));
    }
}
