// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An element's edge and size from the theme (section 15 of the design):
//! the outline `.clip` cuts it to, the ground, border and shadow it is
//! drawn with, and the size of the standard controls inside it.
//!
//! Each is a token, so it follows the scheme and high contrast: an
//! [`Outline`] is relative to the element's bounds, so it fits whatever
//! size the layout gives, and its corners are the theme's.

use dukui_render::geometry::{Circle, Path, Point, Rect, RoundedRect, Shape};
use dukui_tokens::Resolved;

/// Names a corner token (`corner.*` in the theme file).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    /// A field's corner.
    Field,
    /// A button's corner.
    Button,
    /// A balloon's corner.
    Balloon,
    /// A menu's corner.
    Menu,
    /// A window's corner.
    Window,
}

impl Corner {
    /// The radius the theme gives the corner, in logical pixels.
    pub(crate) fn radius(self, tokens: &Resolved) -> f64 {
        let name = match self {
            Corner::Field => "corner.field",
            Corner::Button => "corner.button",
            Corner::Balloon => "corner.balloon",
            Corner::Menu => "corner.menu",
            Corner::Window => "corner.window",
        };
        token_size(tokens, name)
    }
}

/// Names the outline that `.clip(..)` cuts an element and everything in it to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Outline {
    /// The element's bounds as they are.
    #[default]
    Rect,
    /// The largest circle the bounds hold, about their center: an avatar.
    Circle,
    /// The bounds with fully rounded ends.
    Capsule,
    /// The bounds with the corners of a corner token.
    Rounded(Corner),
}

impl Outline {
    /// The outline of `rect` as a path.
    pub(crate) fn path(self, rect: Rect, tokens: &Resolved) -> Path {
        let short = rect.width().min(rect.height()) / 2.0;
        match self {
            Outline::Rect => rect.to_path(),
            Outline::Circle => Circle::new(rect.center(), short).to_path(),
            Outline::Capsule => RoundedRect::new(rect, short).to_path(),
            Outline::Rounded(corner) => RoundedRect::new(rect, corner.radius(tokens)).to_path(),
        }
    }

    /// Whether `point` is inside the outline of `rect`.
    pub(crate) fn contains(self, rect: Rect, tokens: &Resolved, point: Point) -> bool {
        if !rect.contains(point) {
            return false;
        }
        let short = rect.width().min(rect.height()) / 2.0;
        let radius = match self {
            Outline::Rect => return true,
            Outline::Circle => {
                let center = rect.center();
                return (point.x - center.x).hypot(point.y - center.y) <= short;
            }
            Outline::Capsule => short,
            Outline::Rounded(corner) => corner.radius(tokens).min(short),
        };
        // Inside the rectangle, a point is outside only in a corner's
        // square beyond the corner's circle.
        let inner = rect.inset(radius);
        let nearest = Point::new(
            point.x.clamp(inner.left(), inner.right()),
            point.y.clamp(inner.top(), inner.bottom()),
        );
        (point.x - nearest.x).hypot(point.y - nearest.y) <= radius
    }
}

/// Names the border that `.border(..)` draws around an element, from the tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Border {
    /// The border of grounds (`border`).
    Normal,
    /// The border of controls (`control`), which stands out more.
    Strong,
    /// The 2 px focus ring (`focus`).
    Focus,
    /// The ring of the one that is chosen among things that show themselves,
    /// such as levels or wallpapers (`highlight`). The focus ring stands
    /// outside it.
    Chosen,
}

impl Border {
    /// The token its color is, and its width in logical pixels.
    pub(crate) fn line(self) -> (&'static str, f64) {
        match self {
            Border::Normal => ("border", 1.0),
            Border::Strong => ("control", 1.0),
            Border::Focus => ("focus", 2.0),
            Border::Chosen => ("highlight", 2.5),
        }
    }
}

/// Names the ground that `.ground(..)` draws an element on, from the tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ground {
    /// The ground of a pane beside the content (`pane`), as the one of a
    /// window's navigation: tools, or what the content is chosen from.
    Pane,
    /// The ground of the chosen one among rows that an app draws itself, as a
    /// list draws the one that is selected. What shows itself, such as a
    /// picture, has [`Border::Chosen`] around it instead.
    Chosen,
}

impl Ground {
    /// The outline it is drawn in where the element has no clip.
    pub(crate) fn outline(self) -> Outline {
        match self {
            Ground::Pane => Outline::Rect,
            Ground::Chosen => Outline::Rounded(Corner::Field),
        }
    }
}

/// Names the height that `.shadow(..)` draws an element at, as the theme's shadow.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Elevation {
    /// On its ground, with no shadow: also what is `.lifted(..)` and draws a
    /// shadow of its own, as one under a whole run of cards.
    Flat,
    /// Raised a little above its ground: a card.
    Raised,
    /// Floating over the content: a popover.
    Floating,
    /// Over everything: a dialog.
    Overlay,
}

impl Elevation {
    /// The token of its shadow. The spec has one shadow, `--shadow`, for
    /// dialogs and menus, so each height draws it (docs/deferred.md).
    pub(crate) fn token(self) -> Option<&'static str> {
        match self {
            Elevation::Flat => None,
            Elevation::Raised | Elevation::Floating | Elevation::Overlay => {
                Some("elevation.dialog")
            }
        }
    }
}

/// Says how large the standard controls below `.control_size(..)` are drawn, from the theme's
/// sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ControlSize {
    /// Smaller, for an inspector or a dense toolbar.
    Small,
    /// The usual size.
    #[default]
    Regular,
    /// Larger.
    Large,
    /// As large as the buttons over a picture or a game are, which are read
    /// from farther away.
    Scene,
}

/// The size token `name` in logical pixels. Every token of the spec has a
/// value in a resolved table, so a missing one is a name this crate got
/// wrong, which the tests of each caller catch.
pub(crate) fn token_size(tokens: &Resolved, name: &str) -> f64 {
    let size = tokens.size_named(name);
    debug_assert!(size.is_some(), "{name} is no size token");
    f64::from(size.unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use dukui_render::geometry::{Point, Rect, Size};
    use dukui_tokens::Resolved;

    use super::{Corner, Outline, token_size};

    #[test]
    fn a_circle_holds_its_center_and_not_its_corners() {
        let rect = Rect::new(Point::new(10.0, 10.0), Size::new(40.0, 40.0));
        let tokens = Resolved::built_in();
        assert!(Outline::Circle.contains(rect, tokens, Point::new(30.0, 30.0)));
        assert!(!Outline::Circle.contains(rect, tokens, Point::new(11.0, 11.0)));
        assert!(Outline::Rect.contains(rect, tokens, Point::new(11.0, 11.0)));
    }

    #[test]
    fn a_rounded_outline_cuts_only_its_corners() {
        let rect = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 40.0));
        let tokens = Resolved::built_in();
        let radius = Corner::Window.radius(tokens);
        assert!(radius > 2.0, "the window's corner is round");
        let rounded = Outline::Rounded(Corner::Window);
        assert!(!rounded.contains(rect, tokens, Point::new(0.5, 0.5)));
        assert!(rounded.contains(rect, tokens, Point::new(radius, 0.5)));
        assert!(rounded.contains(rect, tokens, Point::new(50.0, 20.0)));
    }

    #[test]
    fn every_corner_and_space_token_is_in_the_theme() {
        let tokens = Resolved::built_in();
        for corner in [Corner::Field, Corner::Button, Corner::Balloon, Corner::Menu] {
            assert!(corner.radius(tokens) > 0.0, "{corner:?}");
        }
        assert_eq!(token_size(tokens, "space.section"), 16.0);
    }
}
