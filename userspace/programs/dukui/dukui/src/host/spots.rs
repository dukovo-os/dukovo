// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the control with the keyboard and its text cursor are, for a
//! magnifier that follows them (section 17.6 of the design, ADR 1170).
//!
//! After each turn of the loop, once the window is laid out, the host
//! works out both places from the tree and tells the platform when either
//! moved. The platform sends them to windowd only while windowd asks,
//! which it does only while a magnifier follows the focus or the text
//! cursor, so an app does nothing for a person who does not magnify. The
//! text input's tests (`text_input/tests.rs`) check both places.

use dukui_platform::{Platform, Spots};
use dukui_render::geometry::{Rect, Size};

use super::WindowHost;
use crate::log;
use crate::widget::caret_points;

impl<P: Platform> WindowHost<P> {
    /// Tells the platform where the focus and the text cursor are, when
    /// either moved since it was last told. A window waiting for its layout
    /// is told once it is laid out, as both places come from it.
    pub(super) fn tell_spots(&mut self) {
        if !self.open || self.tree.needs_layout() {
            return;
        }
        let text_size = self.tree.env().text_size;
        let window = self.tree.area();
        let shown = |place: Rect| points(place.intersect(&window)?, text_size);
        let spots = Spots {
            focus: self.tree.focused_place().and_then(shown),
            caret: self
                .tree
                .focused_caret()
                .and_then(|caret| caret_spot(caret, &window, text_size)),
        };
        if spots == self.spots {
            return;
        }
        if let Err(error) = self.platform.set_spots(self.id, &spots) {
            log::info(format_args!("the magnifier could not be told where the focus is: {error}"));
        }
        self.spots = spots;
    }
}

/// `place`, in logical pixels inside the window, in the window's points,
/// which the person's text size is in: none if it is less than a point
/// wide or high, as nothing then shows of it.
fn points(place: Rect, text_size: f64) -> Option<dukui_platform::Rect> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place inside a window, which is no larger than a picture and not negative"
    )]
    let at = |logical: f64| (logical * text_size).round() as u32;
    let (x, y) = (at(place.left()), at(place.top()));
    let (right, bottom) = (at(place.right()), at(place.bottom()));
    (right > x && bottom > y).then(|| dukui_platform::Rect {
        x,
        y,
        width: right - x,
        height: bottom - y,
    })
}

/// The text cursor `caret`, in logical pixels, in the window's points as
/// the text input tells them, or none when it lies outside the window. A
/// cursor is a line with no width: it shows if a point's width of it
/// does.
fn caret_spot(caret: Rect, window: &Rect, text_size: f64) -> Option<dukui_platform::Rect> {
    let one_point = 1.0 / text_size;
    let line = Rect::new(caret.origin, Size::new(caret.width().max(one_point), caret.height()));
    line.intersect(window)?;
    Some(caret_points(caret, text_size))
}
