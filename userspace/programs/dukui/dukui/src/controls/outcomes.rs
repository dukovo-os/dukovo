// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `outcomes(went_well, letter, description)`: how the last ones went, a row
//! of small tiles with the newest at the end, as for the last games a person
//! played. One that went well is filled and has a letter, which tells it by
//! more than its color; the others are an outline with a dot. Where they
//! don't all fit, the newest show.

use dukui_render::geometry::{Circle, Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_text::{TextStyle, Weight};
use dukui_tokens::Token;

use super::canvas::{CanvasCx, canvas};
use super::look::clearer_on;
use crate::Text;
use crate::element::{Element, IntoElement};
use crate::format::in_words;
use crate::layout::Length;
use crate::render::Painter;

/// A tile's size, the gap to the next, how round its corners are, how large
/// its letter is and the radius of its dot.
const TILE: Size = Size::new(17.0, 26.0);
const GAP: f64 = 4.0;
const CORNER: f64 = 3.0;
const LETTER: f32 = 11.0;
const DOT: f64 = 1.5;

/// A tile for each of `went_well`, the oldest first: whether it did. The
/// `letter` stands for one that did, in the person's language ("W" for a
/// win), and the screen reader hears the `description` in place of the tiles.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view(games: &[bool]) -> Element<()> {
/// let won = games.iter().filter(|won| **won).count();
/// let about = format!("The last {} games: {won} won", games.len());
/// outcomes(games.iter().copied(), Text::verbatim("W"), Text::data(&about))
/// # }
/// ```
#[must_use]
#[track_caller]
pub fn outcomes<C>(
    went_well: impl IntoIterator<Item = bool>,
    letter: Text,
    description: impl Into<Text>,
) -> Element<C> {
    let outcomes: Vec<bool> = went_well.into_iter().collect();
    let width = (outcomes.len() as f64 * (TILE.width + GAP) - GAP).max(0.0);
    let key = (outcomes.clone(), letter.clone());
    canvas(move |painter, cx| paint(painter, cx, &outcomes, &in_words(&letter)))
        .redraw_when(&key)
        .describe(description)
        .width(Length::Fixed(width))
        .height(Length::Fixed(TILE.height))
}

fn paint(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>, outcomes: &[bool], letter: &str) {
    let style = TextStyle::body().size(LETTER).weight(Weight::Semibold);
    let room = cx.size().width;
    let fit = ((room + GAP) / (TILE.width + GAP)).floor() as usize;
    let newest = &outcomes[outcomes.len().saturating_sub(fit)..];
    for (at, &well) in newest.iter().enumerate() {
        let from_start = at as f64 * (TILE.width + GAP);
        let left = if cx.right_to_left() { room - from_start - TILE.width } else { from_start };
        let place = Rect::new(Point::new(left, 0.0), TILE);
        if !well {
            let edge = RoundedRect::new(place.inset(0.5), CORNER - 0.5);
            painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
            painter.fill(&Circle::new(place.center(), DOT), cx.color(Token::Muted));
            continue;
        }
        let fill = cx.color(Token::Ok);
        painter.fill(&RoundedRect::new(place, CORNER), fill);
        let ink = clearer_on(fill, [cx.color(Token::Text), cx.color(Token::Background)]);
        let words = cx.layout_text(letter, &style, None);
        let corner = Point::new(
            place.left() + (TILE.width - words.width()) / 2.0,
            place.top() + (TILE.height - words.height()) / 2.0,
        );
        cx.draw_text(painter, &words, corner, ink);
    }
}
