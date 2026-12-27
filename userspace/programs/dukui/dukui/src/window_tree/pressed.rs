// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The picture of a long press under way (`gesture.rs`): a ring round the
//! finger that fills until the press counts.
//!
//! It lies over all that the window has, in a small layer of its own where
//! the window draws in layers, so a step of it draws a few pixels. `host/input.rs`
//! says how full it is. When none shows, look whether the finger rested on an
//! element with `.gesture(long_press(..))`.

use dukui_render::geometry::{Circle, Point, Rect, Size, Vector};
use dukui_render::stroke::{Cap, StrokeStyle};
use dukui_tokens::Token;

use super::preview::arc;
use super::{WindowTree, paint};
use crate::render::{ElementLayer, Painter};

/// The serial of the ring's layer, which no node has.
const LAYER: u64 = (1 << 62) | 2;

/// The radius of the ring, along the middle of its line: a finger covers less.
const RING: f64 = 32.0;

/// How wide the ring's line is, and the ground it lies on.
const LINE: f64 = 4.0;
const GROUND: f64 = 8.0;

impl WindowTree {
    /// Shows that a finger at a point of the window has rested for a share,
    /// from 0 to 1, of the time of a long press; or none, once it counts or the
    /// finger is gone.
    pub(crate) fn set_long_press(&mut self, rests: Option<(Point, f64)>) {
        if self.long_press != rests {
            self.long_press = rests;
            self.repaint_over();
        }
    }

    /// The layer of the ring, if it shows.
    pub(super) fn long_press_layer(&self) -> Option<ElementLayer> {
        let (at, _) = self.long_press?;
        let reach = RING + GROUND / 2.0;
        let corner = at + Vector::new(-reach, -reach);
        let area = Rect::new(corner, Size::new(2.0 * reach, 2.0 * reach));
        let scale = self.env.device_scale();
        Some(paint::still_layer(scale, LAYER, usize::MAX, area, |over| self.paint_long_press(over)))
    }

    /// Draws the ring into `painter`, if it shows.
    pub(super) fn paint_long_press(&self, painter: &mut Painter<'_>) {
        let Some((at, share)) = self.long_press else { return };
        let color = |token| paint::color(self.env.tokens().color(token));
        let ring = Circle::new(at, RING);
        painter.stroke(&ring, color(Token::Background), &StrokeStyle::new(GROUND));
        let line = StrokeStyle::new(LINE);
        painter.stroke(&ring, color(Token::Muted).with_alpha(0.35), &line);
        if share > 0.0 {
            painter.stroke(&arc(at, RING, share), color(Token::Accent), &line.cap(Cap::Round));
        }
    }

    /// How full the ring is, for a test.
    #[cfg(test)]
    pub(crate) fn long_press_share(&self) -> Option<f64> {
        self.long_press.map(|(_, share)| share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::golden::sheets_after;
    use crate::controls::{card, text};
    use crate::element::{Element, IntoElement};
    use crate::layout::{Align, Inset, Length};
    use crate::window_tree::env::Env;
    use crate::{Text, col};

    /// A tile under a finger.
    fn tile() -> Element<()> {
        let tile =
            card(text(Text::verbatim("8"))).width(Length::Fixed(44.0)).height(Length::Fixed(44.0));
        col![tile].align(Align::Start).padding(Inset::of(38.0, 38.0))
    }

    const MIDDLE: Point = Point::new(60.0, 60.0);

    #[test]
    fn a_long_press_under_way() {
        sheets_after("long-press", Size::new(120.0, 120.0), &tile(), &|window| {
            window.set_long_press(Some((MIDDLE, 0.65)));
        });
    }

    #[test]
    fn a_step_of_the_ring_draws_a_small_layer_and_nothing_of_the_window() {
        let mut window = WindowTree::new(Env::for_tests());
        window.set_layered(true);
        window.set_lifting(true);
        window.show(&tile().node);
        window.layout(Size::new(800.0, 600.0));
        drop(window.paint());
        window.take_damage();
        window.set_long_press(Some((MIDDLE, 0.5)));
        assert!(window.needs_paint());
        drop(window.paint());
        assert!(!window.take_damage().window());
        let layers = window.take_element_layers();
        assert_eq!(layers.iter().map(|layer| layer.size).collect::<Vec<_>>(), [(72, 72)]);
        window.set_long_press(None);
        drop(window.paint());
        assert!(window.take_element_layers().is_empty());
    }
}
