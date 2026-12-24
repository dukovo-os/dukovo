// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of a job: DukUI's while the job runs or waits its turn, and an
//! amber one while it holds still. The words above it say which and why.

use dukui::layout::{Rect, RoundedRect};
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::style::Token;
use dukui::widget::Direction;

/// The most a bar shows of work that is not over: it is full only when the
/// work is done, and then it is gone.
pub(super) const MOST: f64 = 0.99;
/// How high DukUI's bar is, in points, which the amber one is too.
const HEIGHT: f64 = 15.0;

/// The bar of a job that is `done` of the way, from 0 to 1.
pub(super) fn bar<C: Commands>(done: f64, held: bool) -> Element<C> {
    let done = done.min(MOST);
    if !held {
        return progress(done).into_element().width(Length::Fill);
    }
    let amber = canvas(move |painter, cx| {
        let size = cx.size();
        let whole = Rect::new(Point::new(0.0, 0.0), size);
        painter.fill(&RoundedRect::new(whole, 2.0), cx.color(Token::Sunken));
        // Inside the track's border, from the end a line starts at.
        let width = ((size.width - 2.0) * done).round();
        if width > 0.0 {
            let left = match cx.direction() {
                Direction::RightToLeft => size.width - 1.0 - width,
                Direction::LeftToRight => 1.0,
            };
            let filled = Rect::new(Point::new(left, 1.0), Size::new(width, size.height - 2.0));
            painter.fill(&filled, cx.color(Token::Warn));
        }
        let edge = RoundedRect::new(whole.inset(0.5), 1.5);
        painter.stroke(&edge, cx.color(Token::Control), &StrokeStyle::new(1.0));
    });
    let percent = (done * 100.0).floor() as u64;
    amber
        .describe(t!("atlas-work-held-bar", percent = percent))
        .into_element()
        .width(Length::Fill)
        .height(Length::Fixed(HEIGHT))
}
