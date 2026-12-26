// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sizes a window's options ask for (section 7.8 of the design). An
//! app gives them in logical pixels, which the person's text size makes
//! larger or smaller; windowd is told points. So a window whose content
//! fits at its least size fits at every text size, and its limits are told
//! again when the text size changes.

use dukui_platform::{Limits, Size};

use crate::window::WindowSpec;

/// The size, in logical pixels, of a window that asks for none.
const DEFAULT: (f64, f64) = (640.0, 480.0);

/// The sizes a window's options ask for, in logical pixels.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Sizes {
    /// The size, in points, the app gives a window that asks for none.
    app: Option<Size>,
    first: Option<(f64, f64)>,
    pub(super) min: Option<(f64, f64)>,
    max: Option<(f64, f64)>,
    aspect: Option<f64>,
    /// The room windowd has for the window, in points, once it said so.
    pub(super) room: Option<Size>,
}

impl Sizes {
    /// The sizes `spec` asks for, or those of the app's windows, `app` in
    /// points, unless it is empty.
    pub(super) fn of(spec: &WindowSpec, app: Size) -> Sizes {
        Sizes {
            app: Some(app).filter(|app| *app != Size::default()),
            first: spec.size,
            min: spec.min_size,
            max: spec.max_size,
            aspect: spec.aspect_ratio,
            room: None,
        }
    }

    /// The window's limits at `text_size`.
    pub(super) fn limits(&self, text_size: f64) -> Limits {
        self.limits_with(text_size, 0)
    }

    /// The same with `rows` rows of a title bar's above what the window
    /// asks for. The least size is no larger than the room: what a window
    /// needs in large text would else lie under the taskbar.
    pub(super) fn limits_with(&self, text_size: f64, rows: u32) -> Limits {
        let side = |side: Option<(f64, f64)>| {
            let size = points(side?, text_size);
            Some(Size { height: size.height.saturating_add(rows), ..size })
        };
        let within_room = |least| self.room.map_or(least, |room| smaller(least, room));
        Limits { min: side(self.min).map(within_room), max: side(self.max), aspect: self.aspect }
    }

    /// The size the window opens at with `text_size`, within its limits:
    /// the one it asks for, else the app's, else the default. One given in
    /// logical pixels is no larger than the room for it, or `screen`
    /// while the room is not known.
    pub(super) fn first(&self, text_size: f64, screen: Option<Size>) -> Size {
        let within_room = |side| {
            let asked = points(side, text_size);
            self.room.or(screen).map_or(asked, |room| smaller(asked, room))
        };
        let size = match (self.first, self.app) {
            (None, Some(app)) => app,
            (asked, _) => within_room(asked.unwrap_or(DEFAULT)),
        };
        self.limits(text_size).fit(size)
    }
}

/// `size` with no side longer than `most` has.
fn smaller(size: Size, most: Size) -> Size {
    Size { width: size.width.min(most.width), height: size.height.min(most.height) }
}

/// `side`, in logical pixels, as whole points at `text_size`, at least one
/// each way.
fn points((width, height): (f64, f64), text_size: f64) -> Size {
    // A window's points fit a u32 many times over; the cast saturates.
    let side = |side: f64| (side * text_size).round().max(1.0) as u32;
    Size { width: side(width), height: side(height) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(width: u32, height: u32) -> Size {
        Size { width, height }
    }

    #[test]
    fn the_sizes_asked_for_follow_the_text_size() {
        let sizes = Sizes {
            first: Some((400.0, 300.0)),
            min: Some((200.0, 100.0)),
            max: Some((800.0, 600.0)),
            ..Sizes::default()
        };
        assert_eq!(sizes.first(1.0, None), size(400, 300));
        assert_eq!(sizes.first(1.5, None), size(600, 450));
        let limits = sizes.limits(1.5);
        assert_eq!((limits.min, limits.max), (Some(size(300, 150)), Some(size(1200, 900))));
        assert_eq!(Sizes::default().first(2.0, None), size(1280, 960));
    }

    #[test]
    fn a_window_opens_within_its_limits_and_the_screen() {
        let shaped = Sizes { aspect: Some(2.0), ..Sizes::default() };
        assert_eq!(shaped.first(1.0, None), size(640, 320));
        let large = Sizes { first: Some((3000.0, 500.0)), ..Sizes::default() };
        assert_eq!(large.first(1.0, Some(size(1920, 1080))), size(1920, 500));
        // Content that needs more than the screen has keeps its least size.
        let needs = Sizes { min: Some((2000.0, 100.0)), ..large };
        assert_eq!(needs.first(1.0, Some(size(1920, 1080))), size(2000, 500));
    }

    #[test]
    fn a_window_opens_no_larger_than_the_room_the_bars_leave_it() {
        let asks = Sizes { first: Some((1000.0, 600.0)), ..Sizes::default() };
        let asks = Sizes { room: Some(size(1270, 680)), ..asks };
        let screen = Some(size(1280, 760));
        assert_eq!(asks.first(1.0, screen), size(1000, 600));
        assert_eq!(asks.first(1.5, screen), size(1270, 680));
        // Nor does it need more than that in large text.
        let needs = Sizes { min: Some((900.0, 400.0)), ..asks };
        assert_eq!(needs.limits(1.5).min, Some(size(1270, 600)));
    }

    #[test]
    fn the_app_s_size_is_in_points_and_for_a_window_that_asks_for_none() {
        let none = Sizes::of(&WindowSpec::default(), size(500, 400));
        assert_eq!(none.first(2.0, None), size(500, 400));
        let spec = WindowSpec { size: Some((100.0, 100.0)), ..WindowSpec::default() };
        assert_eq!(Sizes::of(&spec, size(500, 400)).first(2.0, None), size(200, 200));
        assert_eq!(Sizes::of(&spec, Size::default()).first(1.0, None), size(100, 100));
    }
}
