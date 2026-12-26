// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bars that the lanes and the flame graph are drawn with.
//!
//! They are laid out with the widget and drawn later, as only a layout knows
//! the person's language. A row gives no more bars than it has columns, and
//! what is narrower than a column is drawn together with its neighbors, so a
//! picture costs the same however long the trace is.

use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::widget::{LayoutCx, PaintCx, TextLayout};
use trace_model::lanes::What;
use trace_model::rows::Row;
use trace_model::{Doing, Thing, Time, To, Trace};

/// The narrowest bar, in points: one that is not seen says nothing.
const LEAST: f64 = 2.0;
/// Below this width, in points, a bar is drawn with one that it touches.
const NARROW: f64 = 3.0;
/// The narrowest that has words in it.
const WORDS_LEAST: f64 = 24.0;
/// The room beside the words of a bar.
const INSIDE: f64 = 5.0;
/// How many letters are left of cut words at the least.
const LETTERS_LEAST: usize = 3;
/// How large they are.
const WORDS: f32 = 11.0;
/// How round the corners of a bar are.
const ROUND: f64 = 2.0;

/// The colors of what was done. They are light, with dark words, in every
/// theme: a color says what something is, and is the same in every picture
/// of a trace.
pub const BLUE: Color = Color::hex("#7CBDF7");
pub const GREEN: Color = Color::hex("#8BE37E");
pub const AMBER: Color = Color::hex("#FFB866");
pub const VIOLET: Color = Color::hex("#C2A6FF");
pub const TEAL: Color = Color::hex("#6FD9D0");
pub const SEA: Color = Color::hex("#5FA3A0");
pub const ROSE: Color = Color::hex("#F59A8A");
pub const GRAY: Color = Color::hex("#A9B8CA");
const ON_BARS: Color = Color::hex("#07131F");
/// The line around a bar, over its own color.
const AROUND: Color = Color::hex("#00000059");

/// The color of `thing` in the lane `what`.
pub fn color_in_lane(trace: &Trace, what: What, thing: Thing) -> Color {
    match what {
        What::Commands => BLUE,
        What::Frames if trace.frame(thing).is_some_and(|frame| frame.missed > 0) => AMBER,
        What::Frames => GREEN,
        What::Files => AMBER,
        What::Services => VIOLET,
        What::Network => SEA,
        What::Thread(_) => match trace.span(thing).map(|span| span.doing) {
            Some(Doing::Turn | Doing::Command | Doing::View) => BLUE,
            Some(Doing::Layout | Doing::Paint | Doing::Draw) => TEAL,
            Some(Doing::Own) | None => color(trace, thing),
        },
    }
}

/// The color of `thing` in the flame graph.
pub fn color(trace: &Trace, thing: Thing) -> Color {
    match thing {
        Thing::Wait(_) => return ROSE,
        Thing::Frame(_) => return color_in_lane(trace, What::Frames, thing),
        Thing::Call(_) | Thing::Span(_) => {}
    }
    let of_call = trace.call(thing).map(|call| match call.to {
        To::System | To::Desktop => GRAY,
        To::File => AMBER,
        To::Service => VIOLET,
        To::Network => SEA,
        To::Wait => ROSE,
    });
    of_call.unwrap_or_else(|| match trace.span(thing).map(|span| span.doing) {
        Some(Doing::Own) | None => VIOLET,
        Some(Doing::Turn | Doing::Command | Doing::View) => BLUE,
        Some(Doing::Layout | Doing::Paint) => TEAL,
        Some(Doing::Draw) => GREEN,
    })
}

/// Words, and where they are.
type Words = (TextLayout, Point);

/// A bar as it is drawn.
struct Drawn {
    place: Rect,
    color: Color,
    /// What it stands for, if that is one thing alone.
    thing: Option<Thing>,
    words: Option<Words>,
}

/// Bars, placed in their widget.
#[derive(Default)]
pub struct Bars(Vec<Drawn>);

/// A row of bars to be laid out.
pub struct Laying<'a> {
    /// The trace it is of.
    pub trace: &'a Trace,
    /// The stretch it shows.
    pub time: &'a Time,
    /// Where in the widget it is.
    pub place: Rect,
    /// Whether words that are longer than their bar are cut. Otherwise they
    /// are left out, which is right for numbers.
    pub cuts: bool,
}

impl Laying<'_> {
    /// Where in the widget the moment `ns` is, from left to right in every
    /// language.
    pub fn x(&self, ns: u64) -> f64 {
        let Time { start, end } = *self.time;
        let part = ns.clamp(start, end).saturating_sub(start) as f64 / (end - start).max(1) as f64;
        self.place.left() + part * self.place.width()
    }
}

impl Bars {
    /// Adds the bars of `row`, with the words that `words` has for each that
    /// has room for them.
    pub fn add(
        &mut self,
        cx: &LayoutCx<'_>,
        laying: &Laying<'_>,
        row: &Row,
        color: impl Fn(Thing) -> Color,
        words: impl Fn(Thing) -> Option<Text>,
    ) {
        let Laying { trace, time, place, cuts } = *laying;
        // Not wider than any screen.
        let columns = place.width().clamp(0.0, 16_384.0) as u32;
        let scale = place.width() / f64::from(columns.max(1));
        let from = self.0.len();
        row.bars(trace, time, columns, |bar| {
            let left = place.left() + bar.start * scale;
            let right = (place.left() + bar.end * scale).max(left + LEAST).min(place.right());
            let left = left.min(right - LEAST);
            let color = color(bar.thing);
            let thing = (bar.count == 1).then_some(bar.thing);
            // What is narrow, or already many, and touches the bar before it is
            // drawn with it.
            if let Some(last) = self.0[from..].last_mut()
                && last.color == color
                && (bar.count > 1 || right - left < NARROW)
                && left <= last.place.right()
                && last.words.is_none()
            {
                let width = right.max(last.place.right()) - last.place.left();
                last.place.size.width = width;
                last.thing = None;
                return;
            }
            let mut bar =
                Rect::new(Point::new(left, place.top()), Size::new(right - left, place.height()));
            // A line of what is below shows between two that touch.
            if bar.width() > 3.0 * LEAST {
                bar.size.width -= 1.0;
            }
            let words = (bar.width() >= WORDS_LEAST).then(|| words(thing?)).flatten();
            let words = words.and_then(|words| in_the_middle(cx, &words, bar, cuts));
            self.0.push(Drawn { place: bar, color, thing, words });
        });
    }

    /// Adds a bar for `thing` alone, at `place`.
    pub fn add_one(
        &mut self,
        cx: &LayoutCx<'_>,
        place: Rect,
        thing: Thing,
        color: Color,
        words: &Text,
    ) {
        let words = in_the_middle(cx, words, place, true);
        self.0.push(Drawn { place, color, thing: Some(thing), words });
    }

    /// Draws them, `at` being the corner of the widget.
    pub fn paint(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, at: Point) {
        let line = StrokeStyle::new(1.0);
        for Drawn { place, color, words, .. } in &self.0 {
            let place = moved(*place, at);
            if place.width() <= LEAST {
                painter.fill(&place, *color);
                continue;
            }
            painter.fill(&RoundedRect::new(place, ROUND), *color);
            painter.stroke(&RoundedRect::new(place.inset(0.5), ROUND), AROUND, &line);
            if let Some((words, corner)) = words {
                let corner = Point::new(corner.x + at.x, corner.y + at.y);
                painter.clip(&place, |painter| cx.draw_text(painter, words, corner, ON_BARS));
            }
        }
    }

    /// Where the bar of `thing` is, if it has one of its own.
    pub fn place_of(&self, thing: Thing) -> Option<Rect> {
        self.0.iter().find(|bar| bar.thing == Some(thing)).map(|bar| bar.place)
    }

    /// Where each bar ends and the next one begins.
    pub fn gaps(&self) -> impl Iterator<Item = (Option<Thing>, Rect, Option<f64>)> + '_ {
        let nexts = self.0.iter().skip(1).map(|bar| Some(bar.place.left())).chain([None]);
        self.0.iter().zip(nexts).map(|(bar, next)| (bar.thing, bar.place, next))
    }
}

/// `words` in one line in the middle of the height of `bar`, at its left. If
/// there is no room for them, they are cut, or without `cuts` left out.
fn in_the_middle(cx: &LayoutCx<'_>, words: &Text, bar: Rect, cuts: bool) -> Option<Words> {
    let room = bar.width() - 2.0 * INSIDE;
    let words = if cuts {
        fitted(cx, words, &small(), room)?
    } else {
        let words = cx.layout_text(&cx.words(words), &small(), None);
        (words.width() <= room).then_some(words)?
    };
    let y = bar.top() + (bar.height() - words.height()) / 2.0;
    Some((words, Point::new(bar.left() + INSIDE, y)))
}

/// The style of the words in a bar.
pub fn small() -> TextStyle {
    TextStyle::body().size(WORDS)
}

/// `words` in one line that is not longer than `room`, with an ellipsis in
/// place of what is cut. None if too little of them fits to say anything.
pub fn fitted(cx: &LayoutCx<'_>, words: &Text, style: &TextStyle, room: f64) -> Option<TextLayout> {
    let words = cx.words(words);
    let whole = cx.layout_text(&words, style, None);
    if whole.width() <= room {
        return Some(whole);
    }
    let left = room - cx.layout_text("…", style, None).width();
    let runs_left = whole.caret_rect(0).left() > whole.width() / 2.0;
    let x = if runs_left { whole.width() - left } else { left };
    let cut = whole.hit_test(Point::new(x, whole.height() / 2.0)).filter(|_| left > 0.0)?;
    let kept = words[..cut].trim_end();
    let letters = kept.chars().filter(|one| one.is_alphanumeric()).count();
    (letters >= LETTERS_LEAST).then(|| cx.layout_text(&format!("{kept}…"), style, None))
}

/// `place`, `by` further to the right and down.
pub fn moved(place: Rect, by: Point) -> Rect {
    Rect::new(Point::new(place.left() + by.x, place.top() + by.y), place.size)
}

/// Draws the frame around the bar at `place` that the panel is about: in
/// the color of words, with the ground between it and the bar, so that it
/// is seen on every color.
pub fn ring(cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect) {
    let (ground, ink) = (cx.color(Token::Background), cx.color(Token::Text));
    let around = |by: f64| RoundedRect::new(place.outset(by), ROUND + by);
    painter.stroke(&around(0.5), ground, &StrokeStyle::new(1.0));
    painter.stroke(&around(1.75), ink, &StrokeStyle::new(1.5));
}
