// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small pictures of windows and desktops that a panel of the
//! desktop's shows ([`crate::shell::window_picture`]), which the window
//! server draws in it.
//!
//! After each turn of the loop, once the panel is laid out, the host tells
//! the platform the pictures and their places when either changed. They are
//! told beside the panel's frames and not with one, so a picture that moves
//! may be a frame ahead of what the panel draws around it.

use dukui_platform::Platform;
use dukui_platform::shell::Pictured;

use super::{Common, WindowHost};
use crate::log;
use crate::shell::pictures::Shown;

impl WindowHost {
    /// Tells the platform which pictures the window, a panel, has now and
    /// where. One that is not whole in the panel is left out.
    pub(super) fn tell_pictures<P: Platform>(&mut self, app: &mut Common<P>) {
        if !self.open || self.panel.is_none() || self.tree.needs_layout() {
            return;
        }
        let text_size = self.tree.env().text_size;
        let area = self.tree.area();
        let whole = |shown: &&Shown| shown.place.intersect(&area) == Some(shown.place);
        let pictures: Vec<Pictured> = self
            .tree
            .pictures()
            .iter()
            .filter(whole)
            .map(|shown| pictured(shown, text_size))
            .collect();
        if pictures == self.pictures {
            return;
        }
        match app.platform.set_pictures(self.id, &pictures) {
            Ok(()) => self.pictures = pictures,
            Err(error) => {
                log::info(format_args!("a panel shows no pictures of windows: {error}"));
            }
        }
    }
}

/// `shown`, which has its place in logical pixels, in the points of its
/// surface.
fn pictured(shown: &Shown, text_size: f64) -> Pictured {
    let at = |logical: f64| (logical * text_size).round() as i32;
    let (x, y) = (at(shown.place.left()), at(shown.place.top()));
    let (right, bottom) = (at(shown.place.right()), at(shown.place.bottom()));
    let long = |from: i32, to: i32| to.saturating_sub(from).max(0).unsigned_abs();
    Pictured {
        of: shown.of,
        place: (x, y, long(x, right), long(y, bottom)),
        strength: shown.strength,
    }
}
