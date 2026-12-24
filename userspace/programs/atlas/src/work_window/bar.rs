// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of a job: DukUI's, which the screen reader knows as one, with
//! amber over it while the job holds still. The words above it say which.

use dukui::layout::Rect;
use dukui::prelude::*;
use dukui::style::Token;

/// The most a bar shows of work that is not over: it is full only when the
/// work is done, and then it is gone.
pub(super) const MOST: f64 = 0.99;

/// The bar of a job that is `done` of the way, from 0 to 1.
pub(super) fn bar<C: Commands>(done: f64, held: bool) -> Element<C> {
    let done = done.min(MOST);
    let bar = progress(done).into_element().width(Length::Fill);
    if !held {
        return bar;
    }
    let amber = canvas(move |painter, cx| {
        // Inside the track's border, as DukUI fills it.
        let size = cx.size();
        let width = ((size.width - 2.0) * done).round();
        if width > 0.0 {
            let left = match cx.direction() {
                dukui::widget::Direction::RightToLeft => size.width - 1.0 - width,
                dukui::widget::Direction::LeftToRight => 1.0,
            };
            let filled = Rect::new(Point::new(left, 1.0), Size::new(width, size.height - 2.0));
            painter.fill(&filled, cx.color(Token::Warn));
        }
    });
    let amber = amber.into_element().width(Length::Fill).height(Length::Fill);
    stack![bar, amber].into_element().width(Length::Fill)
}
