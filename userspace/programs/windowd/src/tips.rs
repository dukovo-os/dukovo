// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of a frame's buttons, and the tip that shows one
//! (windowd(1), LOOKS; ADR 0874).
//!
//! A pointer that rests on Minimize or Close is shown the button's
//! name in a [`Tip`] under it. Maximize has its name over the picker
//! of layouts, which shows under it after the same rest. The tip's
//! look is [`window_frame::tip`]'s.

use std::borrow::Cow;

use smithay::utils::{Logical, Point, Rectangle, Size};
use window_frame::{Button, Rect, Shape, tip};

use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;

/// What the tip of the pin of a window that is kept on top says.
pub const KEPT: &str = "Kept on top";

/// What a click on `button` does to a window of `shape`, as a tip
/// says it.
pub const fn name(button: Button, shape: Shape) -> &'static str {
    match (button, shape) {
        (Button::Minimize, _) => "Minimize",
        (Button::Maximize, Shape::Normal | Shape::Attached) => "Maximize",
        (Button::Maximize, Shape::Pane) => "Own window",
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

/// What the help line of a desktop with no window says in a screen
/// session, where Ctrl+Alt+Delete is the secure key.
pub const HELP_SESSION: &str = "Press Ctrl+Alt+T to open a terminal. \
                                Press Ctrl+Alt+Delete to lock, sign out or shut down.";

/// What the help line says on a console's desktop.
pub const HELP_CONSOLE: &str = "Press Ctrl+Alt+T to open a terminal.";

/// The help line of a desktop, a screen session's or not, with the keys
/// that open a terminal, if there are any. It has nothing to say on a console
/// whose person took them away.
pub fn help(session: bool, terminal: Option<&str>) -> Cow<'static, str> {
    let words = if session { HELP_SESSION } else { HELP_CONSOLE };
    match terminal {
        Some("Ctrl+Alt+T") => words.into(),
        Some(keys) => words.replace("Ctrl+Alt+T", keys).into(),
        None => words.split_once(". ").map_or("", |(_, rest)| rest).into(),
    }
}

/// The help line of a desktop with no window: one line in the middle of
/// the first screen, drawn as a tip is, in the frame library's text.
#[derive(Debug)]
pub struct Help {
    /// What it says.
    words: Cow<'static, str>,
    /// The screen it was drawn for.
    on: On,
    /// Where on the desktop it lies.
    at: Point<i32, Logical>,
    picture: Picture,
}

impl Help {
    /// The line `words` in the middle of `screen`, drawn for the pixels
    /// of that screen, whose area of the desktop and zoom `on` are.
    pub fn new(dress: &Dress, words: Cow<'static, str>, on: On) -> Help {
        let (screen, zoom) = on;
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let size = Size::from(tip::size(theme, letters, &words));
        let at = screen.loc + (screen.size - size).downscale(2).to_point();
        let theme = theme.zoomed(zoom);
        let all = tip::bounds(&theme, letters, &words);
        let picture = Picture::of(zoom, all, |canvas| tip::draw(&theme, letters, &words, canvas));
        Help { words, on, at, picture }
    }

    /// What it says.
    #[cfg(test)]
    pub fn words(&self) -> &str {
        &self.words
    }

    /// Whether it says `words` and was drawn for the screen `on`.
    pub fn is_for(&self, words: &str, on: On) -> bool {
        self.words == words && self.on == on
    }

    /// Its picture, and where it lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at, picture: &self.picture }
    }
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
        let all = tip::bounds(&theme, letters, name);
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
