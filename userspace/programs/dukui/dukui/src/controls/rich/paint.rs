// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a text to read looks: the boxes and bars behind its pieces, the
//! grounds of code and keys in a sentence, and the words over them.

use std::collections::HashMap;
use std::ops::Range;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size, Vector};
use dukui_render::glyph::Antialias;
use dukui_render::paper::Tag;
use dukui_render::stroke::StrokeStyle;
use dukui_text::Laid;
use dukui_tokens::Token;

use super::input::Does;
use super::page::{Frame, ROOM, Set, What, Words};
use super::widget::RichWidget;
use crate::controls::look::{Look, LookState, paint_icon};
use crate::controls::toggle::paint_check_box;
use crate::layout::{paint_bar, paint_thumb};
use crate::render::Painter;
use crate::rich::{BlockId, BlockKind, NoteKind};
use crate::widget::PaintCx;

/// How wide the bar beside a quote is.
const BAR: f64 = 3.0;

/// How wide the line of the focus ring is.
const RING: f64 = 2.0;

/// The ground of words that were found, of the highlight's color.
const FOUND: f32 = 0.3;

/// The ground of a note, of the color of its kind.
const GROUND: f32 = 0.1;

/// The color of a kind of note.
fn note_color(kind: NoteKind) -> Token {
    match kind {
        NoteKind::Note | NoteKind::Important => Token::Accent,
        NoteKind::Tip => Token::Ok,
        NoteKind::Warning => Token::Warn,
        NoteKind::Caution => Token::Bad,
    }
}

fn shifted(rect: Rect, by: Vector) -> Rect {
    Rect::new(rect.origin + by, rect.size)
}

/// The middle of the ring around the whole text in `bounds`: outside it, as
/// its words begin at its edge, with [`ROOM`] free inside the line. A side
/// whose end of the text is in the `visible` part is in it whole, however
/// little room there is; one that the text runs past goes with the text.
fn ring_of_all(bounds: Rect, visible: Rect) -> Rect {
    let half = RING / 2.0;
    let (ring, most) = (bounds.outset(f64::from(ROOM) + half), visible.inset(half));
    let start = |ring: f64, text: f64, seen: f64, most: f64| {
        if text < seen { ring } else { ring.max(most) }
    };
    let end = |ring: f64, text: f64, seen: f64, most: f64| {
        if text > seen { ring } else { ring.min(most) }
    };
    Rect::from_points(
        Point::new(
            start(ring.left(), bounds.left(), visible.left(), most.left()),
            start(ring.top(), bounds.top(), visible.top(), most.top()),
        ),
        Point::new(
            end(ring.right(), bounds.right(), visible.right(), most.right()),
            end(ring.bottom(), bounds.bottom(), visible.bottom(), most.bottom()),
        ),
    )
}

/// The middle of the ring around words of a link in `rect`, which is as tall
/// as their line. At the sides it is in the middle of the space that parts
/// them from the words beside them.
fn ring_of_words(rect: Rect) -> Rect {
    let aside = Vector::new(RING, RING / 2.0);
    Rect::from_points(rect.origin - aside, Point::new(rect.right(), rect.bottom()) + aside)
}

impl RichWidget {
    pub(super) fn draw(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let view = shifted(self.view, Vector::new(bounds.left(), bounds.top()));
        let page = Vector::new(view.left(), view.top() - self.scrolled());
        // The ground of code that begins a line goes over the page's edge.
        let over = f64::from(ROOM);
        let inside = Rect::new(
            Point::new(bounds.left() - over, view.top()),
            Size::new(bounds.width() + 2.0 * over, view.height()),
        );
        painter.clip(&inside, |painter| {
            for frame in &self.frames {
                self.draw_frame(cx, painter, *frame, page);
            }
            let chosen = cx.color_named("selection");
            for rect in &self.marked {
                painter.fill(&shifted(*rect, page), chosen);
            }
            // A text without an end to its room shows all of itself, of which
            // a page around it has a part in view.
            let seen = painter.visible();
            let first = self.page.at(seen.top() - page.y).max(self.shown.start);
            let end = (self.page.at(seen.bottom() - page.y) + 1).min(self.shown.end);
            let seen = first..end.max(first);
            let colors = self.colors_of_code(&seen);
            for piece in seen {
                let Some(set) = self.page.laid(piece) else { continue };
                let corner = Vector::new(page.x, self.page.top(piece) + page.y);
                self.tagged(painter, piece, |painter| {
                    self.draw_piece(cx, painter, (piece, set), corner, &colors);
                });
            }
            for frame in &self.frames {
                if let Some((bar, track, way)) = self.page.wide_bar(frame.block)
                    && !painter.for_paper()
                {
                    let thumb = bar.thumb_rect(shifted(track, page), way);
                    paint_thumb(cx, painter, thumb, false);
                }
            }
            cx.paint_children(painter);
            self.draw_copy_button(cx, painter, page);
        });
        if cx.ringed() {
            // The ring around words of the first or the last line in view goes
            // over the text's edge.
            let over = Vector::new(0.0, RING);
            let end = Point::new(inside.right(), inside.bottom());
            let room = Rect::from_points(inside.origin - over, end + over);
            painter.clip(&room, |painter| {
                for rect in &self.ring {
                    let around = ring_of_words(shifted(*rect, page));
                    cx.focus_ring(painter, &RoundedRect::new(around, 3.0));
                }
            });
        }
        if cx.ringed() && self.stop.is_none() {
            let radius = cx.token_size("corner.field");
            let ring = ring_of_all(bounds, painter.visible());
            cx.focus_ring(painter, &RoundedRect::new(ring, radius));
        }
        if let Some(bar) = self.bar() {
            paint_bar(cx, painter, bounds, &bar, true);
        }
    }

    /// The parts with a color of the code in the pieces `seen`, by its block.
    fn colors_of_code(&self, seen: &Range<usize>) -> HashMap<usize, Vec<(Range<usize>, Token)>> {
        let Some(parts) = &self.kind.code_colors else { return HashMap::new() };
        let blocks = seen.clone().map(|piece| self.page.pieces[piece].block as usize);
        let is_code =
            |block: &usize| matches!(self.kind.text.blocks()[*block].kind(), BlockKind::Code(_));
        let mut blocks: Vec<usize> = blocks.filter(is_code).collect();
        blocks.dedup();
        let of = |block| parts(BlockId::at(block), self.page.code_in(block, seen));
        blocks.into_iter().map(|block| (block, of(block))).collect()
    }

    /// The button that copies code: on the code that the pointer is over, and
    /// on the one that the keyboard is at.
    fn draw_copy_button(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, page: Vector) {
        let stop = self.stop.as_ref().filter(|_| self.focused).and_then(|stop| match stop.does {
            Does::Copy(block) => Some((block, false)),
            Does::Follow(_) | Does::Load | Does::Tick(..) => None,
        });
        let is_code =
            |block: usize| matches!(self.kind.text.blocks()[block].kind(), BlockKind::Code(_));
        let pointed = self.pointed.filter(|(block, _)| is_code(*block));
        for (block, is_on) in pointed.into_iter().chain(stop) {
            let rect = shifted(self.page.copy_button(block), page);
            let is_held = is_on && self.pressed.is_some();
            let state = LookState { hovered: is_on, pressed: is_held, ..LookState::default() };
            cx.control(painter, Look::Button, state, rect);
            paint_icon(cx, painter, "edit-copy", rect.inset(4.0));
        }
    }

    /// The box or the bar of a block, whose place on the page is moved by
    /// `page`.
    fn draw_frame(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, frame: Frame, page: Vector) {
        let rect = shifted(frame.rect, page);
        let radius = cx.token_size("corner.field");
        let line = |painter: &mut Painter<'_>, color: Color| {
            let edge = RoundedRect::new(rect.inset(0.5), radius);
            painter.stroke(&edge, color, &StrokeStyle::new(1.0));
        };
        match self.kind.text.blocks()[frame.block].kind() {
            BlockKind::Quote(_) => {
                let is_rtl = self.page.is_rtl(frame.block);
                let left = if is_rtl { rect.right() - BAR } else { rect.left() };
                let bar = Rect::new(Point::new(left, rect.top()), Size::new(BAR, rect.height()));
                painter.fill(&RoundedRect::new(bar, BAR / 2.0), cx.color(Token::AreaBorder));
            }
            BlockKind::Note(kind, _) => {
                let color = cx.color(note_color(*kind));
                let ground = if cx.high_contrast() { 0.0 } else { GROUND };
                painter.fill(&RoundedRect::new(rect, radius), color.with_alpha(ground));
                line(painter, color);
            }
            BlockKind::Code(_) | BlockKind::Source(_) => {
                painter.fill(&RoundedRect::new(rect, radius), cx.color(Token::Sunken));
                line(painter, cx.color(Token::Border));
            }
            BlockKind::Picture(_) if self.page.picture(frame.block).is_none() => {
                painter.fill(&RoundedRect::new(rect, radius), cx.color(Token::Pane));
                line(painter, cx.color(Token::Border));
            }
            BlockKind::Break => painter.fill(&rect, cx.color(Token::Border)),
            _ => {}
        }
    }

    /// A piece whose top left is at `corner`.
    fn draw_piece(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        (piece, set): (usize, &Set),
        corner: Vector,
        colored: &HashMap<usize, Vec<(Range<usize>, Token)>>,
    ) {
        let of = self.page.pieces[piece];
        let block = of.block as usize;
        let kind = self.kind.text.blocks()[block].kind();
        let ink = match kind {
            // On paper they are black, as the words are.
            BlockKind::Heading(..) if !painter.for_paper() => cx.color(Token::Instruction),
            BlockKind::Source(_) => cx.color(Token::Muted),
            _ => cx.color(Token::Text),
        };
        if let Some(mark) = &set.mark {
            let color = match kind {
                BlockKind::Note(kind, _) => cx.color(note_color(*kind)),
                BlockKind::Picture(_) => cx.color(Token::Muted),
                _ => cx.color(Token::Text),
            };
            mark.laid.paint(painter, mark.at + corner, color, Antialias::Gray);
        }
        if let Some((words, button)) = &set.offer {
            if let Some(button) = button {
                let hovered = self.pointed == Some((block, true));
                let pressed = hovered && self.pressed.is_some();
                let state = LookState { hovered, pressed, ..LookState::default() };
                cx.control(painter, Look::Button, state, shifted(*button, corner));
            }
            let ink = cx.color(if button.is_some() { Token::Text } else { Token::Muted });
            words.laid.paint(painter, words.at + corner, ink, Antialias::Gray);
        }
        if let Some((done, place)) = set.check {
            let hovered = self.pointed == Some((block, true));
            paint_check_box(cx, painter, shifted(place, corner), (done, hovered));
        }
        let from = self.page.from(of.leaf as usize);
        let to = from + self.page.joined.leaf(of.leaf as usize).len();
        let (cells, bytes) = match (of.what, kind) {
            (What::Row(row), BlockKind::Table(table)) => {
                let first = row as usize * table.columns().len();
                (first..first + table.columns().len(), 0..usize::MAX)
            }
            _ => (0..1, from..to),
        };
        let found: Vec<(usize, Range<usize>, bool)> = self
            .kind
            .find
            .within(block, cells, bytes)
            .filter_map(|(place, is_chosen)| {
                let (leaf, range) = self.page.place(place)?;
                Some((leaf.checked_sub(of.leaf as usize)?, range, is_chosen))
            })
            .filter(|(at, ..)| *at < set.words.len())
            .collect();
        let parts = colored.get(&block).map_or(Vec::new(), |parts| {
            let first = parts.partition_point(|(range, _)| range.end <= from);
            let here = parts[first..].iter().take_while(|(range, _)| range.start < to);
            here.map(|(range, token)| {
                (range.start.max(from) - from..range.end.min(to) - from, cx.color(*token))
            })
            .collect()
        });
        let draw = |painter: &mut Painter<'_>, corner: Vector| {
            for (at, words) in set.words.iter().enumerate() {
                let here = found.iter().filter(|(of, ..)| *of == at);
                let here = here.map(|(_, range, is_chosen)| (range.clone(), *is_chosen));
                let places = (here.collect(), &parts[..]);
                let tag = match of.what {
                    What::Row(0) => Some(Tag::ColumnHeader),
                    What::Row(_) => Some(Tag::Cell),
                    _ => None,
                };
                let write = |painter: &mut Painter<'_>| {
                    draw_words(cx, painter, words, (corner, ink), places);
                };
                match tag {
                    Some(tag) => painter.tagged(tag, None, write),
                    None => write(painter),
                }
            }
        };
        let across = match of.what {
            What::Code | What::Row(_) => {
                let frame = self.page.frame(block).rect;
                Some((frame, Vector::new(corner.x - self.page.slid(block), corner.y)))
            }
            _ => None,
        };
        let Some((frame, slid)) = across else {
            draw(painter, corner);
            return;
        };
        let line = Rect::new(
            Point::new(corner.x + frame.left() + 1.0, corner.y),
            Size::new(frame.width() - 2.0, set.height),
        );
        let is_last = self.page.is_last(piece);
        painter.clip(&line, |painter| {
            draw(painter, slid);
            if of.what != What::Code && !is_last {
                let at = Point::new(line.left(), line.bottom() - 1.0);
                let under = Rect::new(at, Size::new(line.width(), 1.0));
                painter.fill(&under, cx.color(Token::Border));
            }
        });
    }
}

/// Gives `range` the color `color` in `colors`, which are in order and
/// apart.
fn cover(colors: &mut Vec<(Range<usize>, Color)>, range: &Range<usize>, color: Color) {
    let mut covered = Vec::with_capacity(colors.len() + 2);
    for (own, color) in colors.drain(..) {
        covered.push((own.start..own.end.min(range.start), color));
        covered.push((own.start.max(range.end)..own.end, color));
    }
    covered.push((range.clone(), color));
    covered.retain(|(range, _)| range.start < range.end);
    covered.sort_by_key(|(range, _)| range.start);
    *colors = covered;
}

/// The places that were found in words, each with whether it is the chosen
/// one.
type Places = Vec<(Range<usize>, bool)>;

/// Words with their styles, whose place is moved by `corner`, and the places
/// `found` in them, each with whether it is the chosen one. `parts` are those
/// of code that have a color.
fn draw_words(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    words: &Words,
    (corner, ink): (Vector, Color),
    (found, parts): (Places, &[(Range<usize>, Color)]),
) {
    let (laid, at) = (&words.laid, words.at + corner);
    let mut colors = parts.to_vec();
    for span in words.said.spans() {
        let (range, style) = (span.range(), span.style());
        let color = match (&style.link, style.color) {
            (Some(_), _) => Some(cx.color(Token::Link)),
            (None, Some(color)) => Some(cx.color(color.token())),
            (None, None) if style.source => Some(cx.color(Token::Muted)),
            _ => None,
        };
        colors.extend(color.map(|color| (range.clone(), color)));
        if style.key {
            draw_grounds(cx, painter, laid, at, &range, true);
        } else if style.code {
            draw_grounds(cx, painter, laid, at, &range, false);
        }
    }
    let highlight = cx.color(Token::Highlight);
    for (range, is_chosen) in found {
        for rect in laid.range_rects(range.clone()) {
            let shape = RoundedRect::new(shifted(rect, Vector::new(at.x, at.y)), 2.0);
            if is_chosen {
                painter.fill(&shape, highlight);
            } else {
                painter.fill(&shape, highlight.with_alpha(FOUND));
                painter.stroke(&shape, highlight, &StrokeStyle::new(1.0));
            }
        }
        if is_chosen {
            cover(&mut colors, &range, cx.color(Token::OnAccent));
        }
    }
    if colors.is_empty() {
        laid.paint(painter, at, ink, Antialias::Gray);
    } else {
        laid.paint_parts(painter, at, ink, &colors, Antialias::Gray);
    }
    for span in words.said.spans() {
        let (range, style) = (span.range(), span.style());
        let own = colors.iter().find(|(colored, _)| colored.start == range.start);
        let color = own.map_or(ink, |(_, color)| *color);
        if style.link.is_some() || style.underlined {
            for line in laid.underlines(range.clone()) {
                painter.fill(&shifted(line, Vector::new(at.x, at.y)), color);
            }
        }
        if style.struck {
            laid.strike(painter, at, range, color);
        }
    }
}

/// What is behind code in a sentence, or the cap of a key.
fn draw_grounds(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    laid: &Laid,
    at: Point,
    range: &Range<usize>,
    is_key: bool,
) {
    // The room behind the last letter is a part of the last rectangle.
    let room = f64::from(ROOM) - 1.0;
    for rect in laid.range_rects(range.clone()) {
        let rect = shifted(rect, Vector::new(at.x, at.y));
        let rect = Rect::new(
            Point::new(rect.left() - room, rect.top() + 1.5),
            Size::new(rect.width() + room - 1.0, rect.height() - 3.0),
        );
        let shape = RoundedRect::new(rect, 3.0);
        let ground = match (is_key, cx.high_contrast()) {
            (true, true) => Token::Background,
            (true, false) => Token::Pane,
            (false, _) => Token::Sunken,
        };
        painter.fill(&shape, cx.color(ground));
        let line = if is_key && cx.high_contrast() { Token::Text } else { Token::Border };
        let edge = RoundedRect::new(rect.inset(0.5), 3.0);
        painter.stroke(&edge, cx.color(line), &StrokeStyle::new(1.0));
        if is_key && !cx.high_contrast() {
            let lip = Point::new(rect.left() + 2.0, rect.bottom() - 2.0);
            let lip = Rect::new(lip, Size::new(rect.width() - 4.0, 1.0));
            painter.fill(&lip, cx.color(line));
        }
    }
}
