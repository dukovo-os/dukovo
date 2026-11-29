// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of a frame's buttons, and the tip that shows one
//! (windowd(1), LOOKS; ADR 0874).
//!
//! A pointer that rests on Minimize or Close is shown the button's
//! name in a [`Tip`] under it. Maximize has its name over the picker
//! of layouts, which shows under it after the same rest. The tip's
//! look is [`window_frame::tip`]'s.

use std::convert::Infallible;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::MemoryRenderBuffer;
use smithay::utils::{Logical, Point, Rectangle, Transform};
use window_frame::{Button, Canvas, Rect, Shape, tip};

use crate::look::Dress;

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

/// Where a box `size` large goes that is to show under `button`, a
/// button's rectangle on the desktop, `below` it: in the middle of the
/// button's width, or as near to that as leaves it whole on `screen`.
/// A box with no room under the button shows as low as the screen
/// lets it.
pub fn under(
    size: (i32, i32),
    button: Rectangle<i32, Logical>,
    below: i32,
    screen: Rectangle<i32, Logical>,
) -> Point<i32, Logical> {
    let within = |at: i32, size: i32, from: i32, room: i32| at.min(from + room - size).max(from);
    let (x, y) =
        (button.loc.x + (button.size.w - size.0) / 2, button.loc.y + button.size.h + below);
    Point::from((
        within(x, size.0, screen.loc.x, screen.size.w),
        within(y, size.1, screen.loc.y, screen.size.h),
    ))
}

/// A tip on the desktop.
#[derive(Debug)]
pub struct Tip {
    /// The button it names, as it lay when the tip came.
    button: Rectangle<i32, Logical>,
    area: Rectangle<i32, Logical>,
    pixels: MemoryRenderBuffer,
}

impl Tip {
    /// The tip of `name` under `button`, a button's rectangle on the
    /// desktop, kept whole on `screen`.
    pub fn new(
        dress: &Dress,
        name: &str,
        button: Rectangle<i32, Logical>,
        screen: Rectangle<i32, Logical>,
    ) -> Tip {
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let size = tip::size(theme, letters, name);
        let area = Rectangle::new(under(size, button, theme.tip.below, screen), size.into());
        let mut pixels =
            MemoryRenderBuffer::new(Fourcc::Argb8888, size, 1, Transform::Normal, None);
        let drawn = pixels.render().draw(|pixels| {
            let all = Rect::new(0, 0, size.0, size.1);
            tip::draw(theme, letters, name, &mut Canvas::over(all, pixels));
            Ok::<_, Infallible>(vec![Rectangle::from_size(size.into())])
        });
        let Ok(()) = drawn;
        Tip { button, area, pixels }
    }

    /// Where the button it names lay when it came.
    pub fn button(&self) -> Rectangle<i32, Logical> {
        self.button
    }

    /// The tip's area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        self.area
    }

    /// The tip's pixels.
    pub fn pixels(&self) -> &MemoryRenderBuffer {
        &self.pixels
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
        let tip = Tip::new(&dress, "Close", button(500, 100), screen);
        assert_eq!(tip.area(), Rectangle::new((490, 128).into(), (66, 31).into()));
        assert_eq!(tip.button(), button(500, 100));
    }
}
