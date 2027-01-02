// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The strip at the right of the sides with every place of the text on it. An
//! open place fills the strip, one to look over is a ring in it, and one that is
//! settled a short line, so that they differ without their colors. A press goes
//! to the nearest.

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;

use super::SidesWidget;
use crate::merging::Standing;
use crate::render::Painter;
use crate::style::Token;
use crate::widget::PaintCx;

/// How wide the strip is.
pub(super) const RULER: f64 = 14.0;

/// How high a mark is at the least.
const LEAST: f64 = 5.0;

impl SidesWidget {
    /// Where the strip is, in the widget.
    pub(super) fn ruler(&self) -> Rect {
        let left = self.size.width - RULER;
        let high = (self.size.height - self.view.top()).max(0.0);
        Rect::new(Point::new(left, self.view.top()), Size::new(RULER, high))
    }

    /// The mark of a region's rows, in the widget.
    fn mark(&self, region: usize) -> Rect {
        let strip = self.ruler();
        let rows = self.rows.of_region(region);
        // A short text has its marks beside its lines.
        let all = (self.rows.len() as f64 * self.line_height()).max(strip.height());
        let along = |row: usize| row as f64 * self.line_height() / all * strip.height();
        let (top, bottom) = (along(rows.start), along(rows.end));
        let high = (bottom - top).max(LEAST);
        let top = (strip.top() + top).min(strip.bottom() - high);
        Rect::new(Point::new(strip.left() + 2.0, top.round()), Size::new(RULER - 4.0, high.round()))
    }

    pub(super) fn paint_ruler(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, corner: Point) {
        let strip = self.ruler();
        let at = Point::new(corner.x + strip.left(), corner.y + strip.top());
        painter.fill(&Rect::new(at, strip.size), cx.color(Token::Sunken));
        // What is settled lies under what is not, where the text is long.
        for standing in [Standing::Settled, Standing::LookOver, Standing::Open] {
            for place in self.draft().places().filter(|place| place.standing() == standing) {
                let mark = self.mark(place.region);
                let at = Point::new(corner.x + mark.left(), corner.y + mark.top());
                let mark = Rect::new(at, mark.size);
                match standing {
                    Standing::Open => {
                        painter.fill(&RoundedRect::new(mark, 1.5), cx.color(Token::Bad));
                    }
                    Standing::LookOver => {
                        let ring = RoundedRect::new(mark.inset(0.75), 1.5);
                        painter.stroke(&ring, cx.color(Token::Warn), &StrokeStyle::new(1.5));
                    }
                    Standing::Settled => {
                        let quiet = Rect::new(
                            Point::new(mark.left() + 3.0, mark.top()),
                            Size::new(mark.width() - 6.0, mark.height()),
                        );
                        painter.fill(&quiet, cx.color(Token::Muted));
                    }
                }
            }
        }
    }

    /// The place whose mark is nearest to `at`, a point of the strip.
    pub(super) fn place_near(&self, at: Point) -> Option<usize> {
        let far = |region: usize| {
            let mark = self.mark(region);
            (mark.top() - at.y).max(at.y - mark.bottom()).max(0.0)
        };
        let places = self.draft().places().map(|place| place.region);
        places.min_by(|one, other| far(*one).total_cmp(&far(*other)))
    }
}
