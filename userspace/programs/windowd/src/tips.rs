// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of a frame's buttons, and the tip that shows one
//! (windowd(1), LOOKS; ADR 0874).
//!
//! A pointer that rests on Minimize or Close is shown the button's
//! name in a [`Tip`] under it. Maximize has its name over the picker
//! of layouts, which shows under it after the same rest. The tip's
//! look is [`window_frame::tip`]'s.

use smithay::utils::{Logical, Point, Rectangle};
use window_frame::{Button, Rect, Shape, tip};

use crate::look::Dress;
use crate::picture::{On, Picture};

/// What a click on `button` does to a window of `shape`, as a tip
/// says it.
pub const fn name(button: Button, shape: Shape) -> &'static str {
    match (button, shape) {
        (Button::Minimize, _) => "Minimize",
        (Button::Maximize, Shape::Normal) => "Maximize",
        (Button::Maximize, Shape::Maximized | Shape::Full) => "Restore",
        (Button::Close, _) => "Close",
    }
}

/// Where a box `size` large goes that is to show `below` `button`, a
/// button's rectangle on the desktop, whole on `screen`
/// ([`tip::under`]).
pub fn under(
    size: (i32, i32),
    button: Rectangle<i32, Logical>,
    below: i32,
    screen: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let rect =
        |area: Rectangle<i32, Logical>| Rect::new(area.loc.x, area.loc.y, area.size.w, area.size.h);
    Point::from(tip::under(size, rect(button), below, rect(screen)))
}

/// A tip on the desktop.
#[derive(Debug)]
pub struct Tip {
    /// The button it names, as it lay when the tip came.
    button: Rectangle<i32, Logical>,
    area: Rectangle<i32, Logical>,
    /// Its picture, for the pixels of the screen it shows on.
    picture: Picture,
}

impl Tip {
    /// The tip of `name` under `button`, a button's rectangle on the
    /// desktop, kept whole on `screen`, the area and the zoom of the
    /// screen it shows on. Its picture is drawn for that screen's
    /// pixels, from the theme in them.
    pub fn new(
        dress: &Dress,
        name: &str,
        button: Rectangle<i32, Logical>,
        (screen, zoom): On,
    ) -> Tip {
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let size = tip::size(theme, letters, name);
        let area = Rectangle::new(under(size, button, theme.tip.below, screen), size.into());
        let theme = theme.zoomed(zoom);
        let (width, height) = tip::size(&theme, letters, name);
        let all = Rect::new(0, 0, width, height);
        let picture = Picture::of(zoom, all, |canvas| tip::draw(&theme, letters, name, canvas));
        Tip { button, area, picture }
    }

    /// Where the button it names lay when it came.
    pub fn button(&self) -> Rectangle<i32, Logical> {
        self.button
    }

    /// The tip's area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        self.area
    }

    /// The tip's picture.
    pub fn picture(&self) -> &Picture {
        &self.picture
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_button_says_what_a_click_on_it_does() {
        assert_eq!(name(Button::Minimize, Shape::Maximized), "Minimize");
        assert_eq!(name(Button::Maximize, Shape::Normal), "Maximize");
        assert_eq!(name(Button::Maximize, Shape::Maximized), "Restore");
        assert_eq!(name(Button::Maximize, Shape::Full), "Restore");
        assert_eq!(name(Button::Close, Shape::Normal), "Close");
    }

    #[test]
    fn a_tip_is_under_the_middle_of_its_button_and_whole_on_the_screen() {
        let screen = Rectangle::new((0, 0).into(), (1024, 768).into());
        let button = |x: i32, y: i32| Rectangle::new((x, y).into(), (46, 22).into());
        // In the middle of the button's width, six under it.
        assert_eq!(under((66, 31), button(500, 100), 6, screen), Point::from((490, 128)));
        // At the screen's right edge it stays whole, and at its left.
        assert_eq!(under((66, 31), button(978, 0), 6, screen), Point::from((958, 28)));
        assert_eq!(under((66, 31), button(0, 0), 6, screen), Point::from((0, 28)));
        // With no room under the button it is as low as the screen has.
        assert_eq!(under((66, 31), button(500, 740), 6, screen), Point::from((490, 737)));
        // A second screen's own corner holds it as the first's does.
        let second = Rectangle::new((1024, 0).into(), (800, 600).into());
        assert_eq!(under((66, 31), button(1024, 10), 6, second), Point::from((1024, 38)));

        let dress = Dress::default();
        let tip = Tip::new(&dress, "Close", button(500, 100), (screen, window_frame::Zoom::ONE));
        assert_eq!(tip.area(), Rectangle::new((490, 128).into(), (66, 31).into()));
        assert_eq!(tip.button(), button(500, 100));
    }
}
