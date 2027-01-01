// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The line of the way back: the whole game from the deal to its last move,
//! along which the thumb brings any moment back.

use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::prelude::*;

use crate::app::window::AppCommand;

/// How thick the line is, and how far the tick of the last chance goes over
/// it on both sides.
const THICK: f64 = 8.0;
const OVER: f64 = 5.0;
/// The least distance between two ticks.
const TICKS: f64 = 9.0;
/// The moves that Page Up and Page Down go.
const FAR: u32 = 10;

/// The line of a game of `of` moves that shows the moment `at`. Up to
/// `marked` it could be won, if that is known.
pub(super) fn line(at: usize, of: usize, marked: Option<usize>) -> Element<AppCommand> {
    let share = move |moment: usize| moment as f64 / of.max(1) as f64;
    let marked_share = marked.map(share);
    let mut line = slider(at as u32, AppCommand::Moment)
        .range(0..=of as u32)
        .step(1)
        .page(FAR)
        .said(move |at| t!("move-of", moves = at, of = of))
        .track_drawn(&(of, marked), move |painter, cx| {
            let size = cx.size();
            let x = |share: f64| size.width * if cx.right_to_left() { 1.0 - share } else { share };
            let part = |from: f64, to: f64, over: f64| {
                let (one, other) = (x(from), x(to));
                Rect::new(
                    Point::new(one.min(other), (size.height - THICK) / 2.0 - over),
                    Size::new((one - other).abs(), THICK + 2.0 * over),
                )
            };
            let (open, shut) = if cx.high_contrast() {
                (cx.color(Token::Text), cx.color(Token::Muted))
            } else {
                (Color::rgb8(0x3C, 0x8E, 0x5E), Color::rgb8(0x7A, 0x4A, 0x3A))
            };
            let outline = RoundedRect::new(part(0.0, 1.0, 0.0), THICK / 2.0);
            painter.clip(&outline, |painter| {
                // Before the moment is known the line is in one color.
                let up_to = marked_share.unwrap_or(1.0);
                painter.fill(&part(0.0, up_to, 0.0), open);
                painter.fill(&part(up_to, 1.0, 0.0), shut);
                let ticks = Color::rgb8(255, 255, 255).with_alpha(0.35);
                let ticks = if cx.high_contrast() { cx.color(Token::Background) } else { ticks };
                for moment in (0..of).step_by(ticks_of(of, size.width)).skip(1) {
                    let tick = wider(part(share(moment), share(moment), 0.0), 1.0);
                    painter.fill(&tick, ticks);
                }
            });
            if let Some(marked) = marked_share {
                let tick = wider(part(marked, marked, OVER), 1.5);
                painter.fill(&tick, cx.color(Token::Highlight));
            }
        });
    if let Some(marked) = marked {
        line = line.mark(marked as u32);
    }
    line.accessible_name(t!("way-moment")).id("way").width(Length::Fill)
}

/// How many moves are from one tick to the next on a line of `of` moves,
/// `width` wide.
fn ticks_of(of: usize, width: f64) -> usize {
    let room = |step: &usize| width * *step as f64 / of.max(1) as f64 >= TICKS;
    [1, 2, 5, 10, 20, 50, 100, 200, 500].into_iter().find(room).unwrap_or(1000)
}

/// `rect` with `by` more room at each side.
fn wider(rect: Rect, by: f64) -> Rect {
    let corner = Point::new(rect.left() - by, rect.top());
    Rect::new(corner, Size::new(rect.width() + 2.0 * by, rect.height()))
}
