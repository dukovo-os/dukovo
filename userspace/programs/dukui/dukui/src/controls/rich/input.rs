// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person does with a text to read: choosing words across its
//! blocks, copying them, going from link to link with Tab and following
//! them.
//!
//! The editing core of the text controls chooses the words, here in a text
//! that nothing types into. When a key does something unexpected, start at
//! `RichWidget::key`; when a link does not open, at `RichWidget::follow`.

use std::ops::Range;
use std::time::Duration;

use dukui_platform::{CursorShape, Key, Named};
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_text::edit::{Intent, Motion, Selection, Source, Unit};

use super::page::{LINE, Page, What};
use super::remote::{LOADING, Offer};
use super::widget::RichWidget;
use crate::access::Action;
use crate::clipboard::ClipboardData;
use crate::rich::{BlockKind, Link, ListMark, RichText, decoded};
use crate::standard::Standard;
use crate::widget::{
    Event, EventCx, Handled, InSight, KeyEvent, KeyPhase, PointerButton, PointerEvent, PointerKind,
    PointerPhase,
};
use crate::{CommandState, Text};

/// How large the button is that copies code.
const BUTTON: f64 = 24.0;

/// The least that a finger needs to press a link, across and down.
const FINGER: f64 = 24.0;

/// The most signs that stand beside a link which stands alone, in bytes.
const MARKS: usize = 32;

/// How often a drag past the view's edge scrolls.
const EVERY: Duration = Duration::from_millis(16);

/// How fast a drag scrolls for each pixel past the edge, in pixels a second,
/// and the fastest it does.
const SPEED: (f64, f64) = (12.0, 1_300.0);

/// A place in the page where the keyboard stops.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stop {
    /// The stretch it is in, and its bytes there.
    pub(super) leaf: usize,
    pub(super) range: Range<usize>,
    pub(super) does: Does,
}

/// What Enter does at a [`Stop`].
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Does {
    Follow(Link),
    /// Copies the code of a block: the stop is the button at its corner.
    Copy(usize),
    /// Loads the text's pictures that are on the web: the stop is the button
    /// under the description of one.
    Load,
    /// Ticks the box of a task, or takes the tick away: the stop is the box,
    /// before the item's words.
    Tick(usize, bool),
}

impl Stop {
    fn is_button(&self) -> bool {
        matches!(self.does, Does::Copy(_) | Does::Load | Does::Tick(..))
    }

    /// Its place among the stops of its stretch: a box is before a link that
    /// begins the item's words.
    pub(super) fn along(&self) -> usize {
        let is_box = matches!(self.does, Does::Tick(..));
        self.range.start + usize::from(!is_box)
    }

    /// The key of its node for the screen reader, which no other has.
    pub(super) fn key(&self) -> u64 {
        // A stretch is a few KiB long, so its places fit the lowest bits.
        1 << 63 | (self.leaf as u64) << 20 | self.along() as u64
    }
}

/// A drag that chooses words: where the pointer is in the widget, and when
/// the page last moved under it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    at: Point,
    last: Duration,
}

impl Page {
    /// The links of `piece`, in order, or the button of the code that begins
    /// with it. Words of one link in several styles are one link.
    pub(super) fn stops(&self, piece: usize) -> Vec<Stop> {
        let mut stops: Vec<Stop> = Vec::new();
        let of = self.pieces[piece];
        if of.what == What::Code {
            let block = of.block as usize;
            let is_code = matches!(self.text.blocks()[block].kind(), BlockKind::Code(_));
            if is_code && self.first_of(block) == Some(piece) {
                let does = Does::Copy(block);
                stops.push(Stop { leaf: of.leaf as usize, range: 0..0, does });
            }
            return stops;
        }
        if let BlockKind::Picture(picture) = self.text.blocks()[of.block as usize].kind() {
            let link = picture.link().map(Link::to).filter(|link| self.leads(link));
            let link = link.map(Does::Follow);
            stops.extend(link.map(|does| Stop { leaf: of.leaf as usize, range: 0..0, does }));
            if self.offers(piece) {
                // It comes after the picture's link, which is at the start.
                stops.push(Stop { leaf: of.leaf as usize, range: 1..1, does: Does::Load });
            }
            return stops;
        }
        if let (BlockKind::Item(ListMark::Task(done), _), true) =
            (self.text.blocks()[of.block as usize].kind(), self.has_boxes)
            && self.first_of(of.block as usize) == Some(piece)
        {
            let does = Does::Tick(of.block as usize, !done);
            stops.push(Stop { leaf: of.leaf as usize, range: 0..0, does });
        }
        stops.extend(self.leaves(piece).flat_map(|leaf| self.links_in(piece, leaf)));
        stops
    }

    /// The links in the words of the stretch `leaf` of `piece`, in order.
    fn links_in(&self, piece: usize, leaf: usize) -> Vec<Stop> {
        let mut stops: Vec<Stop> = Vec::new();
        let Some(words) = self.source(piece, leaf) else { return stops };
        let (from, len) = (self.from(leaf), self.joined.leaf(leaf).len());
        let spans = words.spans();
        let first = spans.partition_point(|span| span.range().end <= from);
        for span in spans[first..].iter().take_while(|it| it.range().start < from + len) {
            let Some(link) = &span.style().link else { continue };
            let range = span.range();
            let range = range.start.max(from) - from..range.end.min(from + len) - from;
            match stops.last_mut() {
                Some(last)
                    if last.range.end == range.start
                        && matches!(&last.does, Does::Follow(it) if it == link) =>
                {
                    last.range.end = range.end;
                }
                _ if !self.leads(link) => {}
                _ => stops.push(Stop { leaf, range, does: Does::Follow(link.clone()) }),
            }
        }
        stops
    }

    /// The stops of `piece` that are in its stretch `leaf`.
    pub(super) fn stops_in(&self, piece: usize, leaf: usize) -> Vec<Stop> {
        if matches!(self.pieces[piece].what, What::Row(_)) {
            return self.links_in(piece, leaf);
        }
        // Every other piece has one stretch.
        self.stops(piece)
    }

    /// The stop after the place `after`, or before it when `back`, a stretch
    /// and [`Stop::along`] it.
    fn next_after(&self, after: (usize, usize), back: bool) -> Option<Stop> {
        let from = self.piece_of(after.0);
        let is_past = |stop: &Stop| {
            let at = (stop.leaf, stop.along());
            if back { at < after } else { at > after }
        };
        if back {
            (0..=from).rev().find_map(|piece| self.stops(piece).into_iter().rfind(is_past))
        } else {
            (from..self.pieces.len()).find_map(|piece| self.stops(piece).into_iter().find(is_past))
        }
    }

    /// Whether `piece` is a picture on the web that the person may ask for.
    fn offers(&self, piece: usize) -> bool {
        self.offer(self.pieces[piece].block as usize).is_some_and(|offer| offer.is_button)
    }

    /// What stands under the description of the picture `block`.
    pub(super) fn offer(&self, block: usize) -> Option<&Offer> {
        self.format.as_ref()?.offers.get(&block)
    }

    /// The block that the stretch `leaf` is in.
    pub(super) fn block_of(&self, leaf: usize) -> usize {
        self.pieces[self.piece_of(leaf)].block as usize
    }

    /// Where the words of `stop` show on the page, a rectangle for each of
    /// its lines. None for one whose piece is not laid out.
    pub(super) fn places(&self, stop: &Stop) -> Vec<Rect> {
        if let Does::Copy(block) = stop.does {
            return vec![self.copy_button(block)];
        }
        let piece = self.piece_of(stop.leaf);
        let block = self.pieces[piece].block as usize;
        if stop.does == Does::Load {
            let button = self.laid(piece).and_then(|set| set.offer.as_ref()?.1);
            let down = Vector::new(0.0, self.top(piece));
            return button
                .map(|rect| Rect::new(rect.origin + down, rect.size))
                .into_iter()
                .collect();
        }
        if self.pieces[piece].what == What::Picture {
            return vec![self.frame(block).rect];
        }
        let Some(set) = self.laid(piece) else { return Vec::new() };
        if matches!(stop.does, Does::Tick(..)) {
            let down = Vector::new(0.0, self.top(piece));
            let place = set.check.map(|(_, rect)| Rect::new(rect.origin + down, rect.size));
            return place.into_iter().collect();
        }
        let words = &set.words[stop.leaf - self.leaves(piece).start];
        let (left, top) = (words.at.x - self.slid(block), self.top(piece) + words.at.y);
        let placed =
            |rect: Rect| Rect::new(Point::new(rect.left() + left, rect.top() + top), rect.size);
        let places = words.laid.range_rects(stop.range.clone()).into_iter().map(placed);
        if !self.slides(block) {
            return places.collect();
        }
        // What is scrolled out of a table does not show beside it.
        let frame = self.frame(block).rect;
        places.filter_map(|place| place.intersect(&frame)).collect()
    }

    /// Whether `stop` is a link in a sentence, which is as tall as its line.
    /// One that stands alone, with no more than a mark beside it, has the
    /// room of a control.
    pub(super) fn is_in_line(&self, stop: &Stop) -> bool {
        if !matches!(stop.does, Does::Follow(_)) {
            return false;
        }
        let line = &self.joined.text()[self.joined.leaf(stop.leaf)];
        let (before, after) = (&line[..stop.range.start], &line[stop.range.end..]);
        let has_words = |mut beside: std::iter::Take<_>| beside.any(char::is_alphanumeric);
        // More than a few signs are no mark either.
        let is_long = |beside: &str| beside.len() > MARKS;
        is_long(before)
            || is_long(after)
            || has_words(before.chars().take(MARKS))
            || has_words(after.chars().take(MARKS))
    }

    /// Where a press is for `stop`: on its words, and for a link that stands
    /// alone or a press `by_finger` in what a finger needs around them.
    pub(super) fn targets(&self, stop: &Stop, by_finger: bool) -> Vec<Rect> {
        let mut places = self.places(stop);
        if by_finger || !self.is_in_line(stop) {
            for place in &mut places {
                let across = (FINGER - place.width()).max(0.0) / 2.0;
                let down = (FINGER - place.height()).max(0.0) / 2.0;
                // At the page's edge it is on one side alone.
                let corner =
                    Point::new((place.left() - across).max(0.0), (place.top() - down).max(0.0));
                let size = Size::new(place.width() + 2.0 * across, place.height() + 2.0 * down);
                *place = Rect::new(corner, size);
            }
        }
        places
    }

    /// Where the button stands that copies the code `block`: at the right
    /// corner, over the ends of the lines, which scroll under it. Code reads
    /// from the left in every text.
    pub(super) fn copy_button(&self, block: usize) -> Rect {
        let frame = self.frame(block).rect;
        let corner = Point::new(frame.right() - 4.0 - BUTTON, frame.top() + 4.0);
        Rect::new(corner, Size::new(BUTTON, BUTTON))
    }

    /// The code whose frame has `at`, a place on the page.
    fn code_at(&self, at: Point) -> Option<usize> {
        let block = self.pieces[self.at(at.y)].block as usize;
        let is_code = matches!(self.text.blocks()[block].kind(), BlockKind::Code(_));
        (is_code && self.frame(block).rect.contains(at)).then_some(block)
    }

    /// The link or the button that a press at `at` on the page is for.
    fn stop_at(&self, at: Point, by_finger: bool) -> Option<Stop> {
        // The button of code is over all of its lines.
        if let Some(block) = self.code_at(at)
            && self.copy_button(block).contains(at)
        {
            return self.stops(self.first_of(block)?).into_iter().next();
        }
        // What is around a link goes over the edge of its piece, and the
        // words themselves go before it.
        let near = self.at(at.y - FINGER / 2.0)..self.at(at.y + FINGER / 2.0) + 1;
        let stops: Vec<Stop> = near.flat_map(|piece| self.stops(piece)).collect();
        let has_it = |places: Vec<Rect>| places.iter().any(|place| place.contains(at));
        // The button of a picture is over the link that all of it is.
        let on = stops.iter().rev().find(|stop| has_it(self.places(stop)));
        on.or_else(|| stops.iter().find(|stop| has_it(self.targets(stop, by_finger)))).cloned()
    }

    /// What `range` of the page's words says, as a text of its own: whole
    /// blocks as they are, and a part of one block as plain words.
    pub(super) fn part(&self, range: &Range<usize>) -> RichText {
        let joined = &self.joined;
        let last = joined.leaf_of(range.end);
        let mut leaf = joined.leaf_of(range.start);
        let mut parts: Vec<(usize, BlockKind)> = Vec::new();
        let mut is_whole = true;
        while leaf <= last {
            let block = self.pieces[self.piece_of(leaf)].block as usize;
            let own = self.own(block);
            let to = last.min(own.end - 1);
            let bytes = |leaf: usize| {
                let all = joined.leaf(leaf);
                let from = range.start.clamp(all.start, all.end) - all.start;
                let to = range.end.clamp(all.start, all.end) - all.start;
                self.from(leaf) + from..self.from(leaf) + to
            };
            let taken = bytes(leaf).start..bytes(to).end;
            let is_all = leaf == own.start
                && to == own.end - 1
                && range.start <= joined.leaf(leaf).start
                && range.end >= joined.leaf(to).end;
            is_whole &= is_all;
            let of = &self.text.blocks()[block];
            let kind = match of.kind() {
                // With what does not show of a very wide one.
                BlockKind::Table(table) if is_all => BlockKind::Table(table.clone()),
                BlockKind::Table(table) => {
                    let cell = |leaf: usize| {
                        let piece = self.piece_of(leaf);
                        (piece - self.piece_of(own.start), leaf - self.leaves(piece).start)
                    };
                    let (first, last) = (cell(leaf), cell(to));
                    if leaf == to {
                        let cell = table.cell(first.0, first.1);
                        BlockKind::Paragraph(cell.map_or_default(|it| it.part(taken)))
                    } else {
                        BlockKind::Table(table.part((first, taken.start), (last, taken.end)))
                    }
                }
                kind => kind.part(taken),
            };
            parts.push((of.depth(), kind));
            leaf = to + 1;
        }
        if let [(_, kind)] = &mut parts[..]
            && !is_whole
            && let Some(words) = kind.words().cloned()
        {
            *kind = BlockKind::Paragraph(words);
        }
        RichText::of_parts(parts)
    }
}

impl RichWidget {
    /// The words that are chosen, as bytes of the page's words.
    pub(super) fn chosen(&self) -> Range<usize> {
        let len = self.page.joined.len();
        let range = self.editing.selections()[0].range();
        range.start.min(len)..range.end.min(len)
    }

    /// Finds where the chosen words in view stand.
    pub(super) fn mark_chosen(&mut self) {
        self.marked.clear();
        if self.page.pieces.is_empty() || self.chosen().is_empty() {
            return;
        }
        let (first, last) = (self.shown.start, self.shown.end.max(1) - 1);
        let down = self.page.top(first)..self.page.top(last) + self.page.tall(last) - 0.5;
        self.marked = self.editing.highlights(&mut self.page, down, 0.0..f64::INFINITY);
        // What is scrolled out of code or a table does not show beside it.
        for frame in &self.frames {
            if !self.page.slides(frame.block) {
                continue;
            }
            let (left, right) = (frame.rect.left(), frame.rect.right());
            for rect in &mut self.marked {
                let middle = rect.top() + rect.height() / 2.0;
                if (frame.rect.top()..frame.rect.bottom()).contains(&middle) {
                    let from = rect.left().clamp(left, right);
                    let to = rect.right().clamp(left, right);
                    let at = Point::new(from, rect.top());
                    *rect = Rect::new(at, Size::new(to - from, rect.height()));
                }
            }
        }
    }

    fn choose(&mut self, cx: &mut EventCx<'_>, intent: Intent) {
        if self.page.pieces.is_empty() {
            return;
        }
        let words = self.page.joined.clone();
        // Nothing here types, so there are no changes to make.
        self.editing.set_movement(crate::system::cursor_movement());
        self.editing.act(intent, &*words, &mut self.page, cx.now());
        self.fill();
        self.moved(cx);
    }

    /// Offers what is chosen for a middle click in another program.
    fn offer(&mut self, cx: &mut EventCx<'_>) {
        let range = self.chosen();
        let chosen = (!range.is_empty()).then(|| self.page.part(&range).to_plain());
        if chosen.is_some() || self.offers {
            self.offers = chosen.is_some();
            cx.set_primary_selection(chosen);
        }
    }

    /// Puts what is chosen on the clipboard: plain, as Markdown and as HTML,
    /// so that each program takes what it reads best.
    fn copy(&self, cx: &mut EventCx<'_>) {
        let range = self.chosen();
        if range.is_empty() {
            cx.announce(Text::message("dukui-field-nothing-selected"));
            return;
        }
        let part = self.page.part(&range);
        let data = ClipboardData::rich(part.to_html(), part.to_plain());
        cx.copy(data.and(ClipboardData::markdown(part.to_markdown())));
        cx.announce(Text::message("dukui-field-copied"));
    }

    pub(super) fn standard_states(&self) -> Vec<(Standard, CommandState)> {
        let copying = if self.chosen().is_empty() {
            CommandState::unavailable(Text::message("dukui-field-nothing-selected"))
        } else {
            CommandState::available()
        };
        vec![(Standard::Copy, copying), (Standard::SelectAll, CommandState::available())]
    }

    /// Does what `event` asks, for one that is not the wheel's or the bar's.
    pub(super) fn act(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Focus(gained) => {
                self.focused = *gained;
                self.moved(cx);
                Handled::Yes
            }
            Event::Standard(Standard::Copy) => {
                self.copy(cx);
                Handled::Yes
            }
            Event::Standard(Standard::SelectAll) => {
                self.choose(cx, Intent::SelectAll);
                self.offer(cx);
                Handled::Yes
            }
            Event::Key(key) if matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) => {
                self.key(cx, key)
            }
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Action(action) => self.reader_asks(cx, action),
            _ => Handled::No,
        }
    }

    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let Key::Named(named) = key.key() else { return Handled::No };
        let modifiers = key.modifiers();
        if modifiers.alt || modifiers.logo {
            return Handled::No;
        }
        if modifiers.shift && !matches!(named, Named::Tab | Named::Space) {
            return self.extend(cx, *named, modifiers.control);
        }
        let page = (self.view.height() - LINE).max(LINE);
        let by = match named {
            Named::Tab if !modifiers.control => return self.next_stop(cx, modifiers.shift),
            Named::Enter => {
                let Some(stop) = self.stop.clone() else { return Handled::No };
                self.go(cx, &stop);
                return Handled::Yes;
            }
            // As on every button. On a link it scrolls, as in a browser.
            Named::Space if self.stop.as_ref().is_some_and(Stop::is_button) => {
                if key.phase() == KeyPhase::Down
                    && let Some(stop) = self.stop.clone()
                {
                    self.go(cx, &stop);
                }
                return Handled::Yes;
            }
            Named::Escape if !self.chosen().is_empty() => {
                let head = self.editing.selections()[0].head;
                let words = self.page.joined.clone();
                self.editing.select(vec![Selection::caret(head)], &*words);
                self.fill();
                self.moved(cx);
                return Handled::Yes;
            }
            Named::Up => -2.0 * LINE,
            Named::Down => 2.0 * LINE,
            Named::Left => return self.slide_by_key(cx, -2.0 * LINE),
            Named::Right => return self.slide_by_key(cx, 2.0 * LINE),
            Named::PageUp => -page,
            Named::Space if modifiers.shift => -page,
            Named::PageDown | Named::Space => page,
            Named::Home => f64::NEG_INFINITY,
            Named::End => f64::INFINITY,
            _ => return Handled::No,
        };
        let went = if by.is_finite() {
            self.scroll_by(by)
        } else {
            self.scroll_to(if by > 0.0 { self.page.height() } else { 0.0 })
        };
        if went {
            self.moved(cx);
        }
        // A page that is all in sight leaves the keys to what is around it.
        if self.scrolls { Handled::Yes } else { Handled::No }
    }

    /// Scrolls the code or the table sideways that the keyboard is at, or the
    /// first in view that is wider than the page.
    fn slide_by_key(&mut self, cx: &mut EventCx<'_>, by: f64) -> Handled {
        let at = self.stop.as_ref().map(|stop| {
            let piece = self.page.piece_of(stop.leaf);
            self.page.pieces[piece].block as usize
        });
        let mut wide = self.frames.iter().map(|frame| frame.block);
        let wide = wide.find(|block| self.page.slides(*block));
        let Some(block) = at.filter(|block| self.page.slides(*block)).or(wide) else {
            return Handled::No;
        };
        if self.slide(block, by) {
            self.moved(cx);
        }
        Handled::Yes
    }

    /// Moves the end of what is chosen, with Shift held.
    fn extend(&mut self, cx: &mut EventCx<'_>, named: Named, by_word: bool) -> Handled {
        let motion = match named {
            Named::Left if by_word => Motion::WordLeft,
            Named::Left => Motion::Left,
            Named::Right if by_word => Motion::WordRight,
            Named::Right => Motion::Right,
            Named::Up => Motion::Up,
            Named::Down => Motion::Down,
            Named::Home if by_word => Motion::Start,
            Named::Home => Motion::LineStart,
            Named::End if by_word => Motion::End,
            Named::End => Motion::LineEnd,
            Named::PageUp => Motion::PageUp(self.view.height()),
            Named::PageDown => Motion::PageDown(self.view.height()),
            _ => return Handled::No,
        };
        self.choose(cx, Intent::Move { motion, extend: true });
        let head = self.editing.selections()[0].head;
        let leaf = self.page.joined.leaf_of(head);
        let within = head - self.page.joined.leaf(leaf).start;
        self.show(leaf, within..within);
        self.offer(cx);
        self.moved(cx);
        Handled::Yes
    }

    /// Goes to the next link, or back to the one before. Past the last the
    /// focus goes on to the next control.
    fn next_stop(&mut self, cx: &mut EventCx<'_>, back: bool) -> Handled {
        if self.page.pieces.is_empty() {
            return Handled::No;
        }
        let next = match &self.stop {
            Some(stop) => self.page.next_after((stop.leaf, stop.along()), back),
            // The keyboard comes in at what is in view.
            None if back => {
                let end = self.page.leaves(self.shown.end.max(1) - 1).end;
                self.page.next_after((end.max(1) - 1, usize::MAX), true)
            }
            None => {
                let start = self.page.leaves(self.shown.start).start;
                let before =
                    start.checked_sub(1).map_or((0, usize::MAX), |leaf| (leaf, usize::MAX));
                let first = (start == 0).then(|| self.page.stops(0).into_iter().next()).flatten();
                first.or_else(|| self.page.next_after(before, false))
            }
        };
        let is_going_on = next.is_some();
        self.stop = next;
        if let Some(stop) = self.stop.clone() {
            self.show(stop.leaf, stop.range);
        }
        self.fill();
        let stop = self.stop.clone();
        self.rest_on(stop.as_ref());
        self.moved(cx);
        if is_going_on { Handled::Yes } else { Handled::No }
    }

    /// Scrolls no more than it takes to bring `range` of the stretch `leaf`
    /// into sight. A page that is all there leaves that to what it stands in.
    pub(super) fn show(&mut self, leaf: usize, range: Range<usize>) {
        if self.page.pieces.is_empty() {
            return;
        }
        let piece = self.page.piece_of(leaf);
        // A piece far away is measured before it is scrolled to.
        if self.scrolls && !self.shown.contains(&piece) {
            let above = piece < self.shown.start;
            let to = self.page.top(piece);
            let to = if above { to } else { to - self.view.height() * 0.6 };
            self.scroll_to(to);
        }
        let set = self.page.set(piece);
        let words = &set.words[leaf - self.page.leaves(piece).start];
        let rects = words.laid.range_rects(range.start..range.end.max(range.start + 1));
        let block = self.page.pieces[piece].block as usize;
        if let Some(first) = rects.first() {
            let left = words.at.x - self.page.slid(block) + first.left();
            if self.page.slide_to(block, left, left + first.width()) {
                self.fill();
            }
        }
        let top = rects.iter().map(Rect::top).fold(f64::INFINITY, f64::min);
        let bottom = rects.iter().map(Rect::bottom).fold(0.0, f64::max);
        let (top, bottom) = if top.is_finite() { (top, bottom) } else { (0.0, LINE) };
        let from = self.page.top(piece) + words.at.y - self.scrolled();
        if !self.scrolls {
            let area = Rect::new(
                Point::new(self.view.left(), from + top - LINE),
                Size::new(self.view.width(), bottom - top + 2.0 * LINE),
            );
            self.in_sight = Some(InSight { area, to_top: false });
            return;
        }
        let (over, under) = (from + top - LINE, from + bottom + LINE - self.view.height());
        if over < 0.0 {
            self.scroll_by(over);
        } else if under > 0.0 {
            self.scroll_by(under.min(over));
        }
    }

    /// Does what `stop` is for.
    fn go(&mut self, cx: &mut EventCx<'_>, stop: &Stop) {
        match &stop.does {
            Does::Follow(link) => self.follow(cx, link),
            Does::Copy(block) => {
                let BlockKind::Code(code) = self.kind.text.blocks()[*block].kind() else { return };
                cx.copy(ClipboardData::text(code.text()));
                cx.announce(Text::message("dukui-field-copied"));
            }
            Does::Load => {
                (self.asked, self.again) = (true, true);
                cx.announce(Text::message(LOADING));
                cx.relayout();
                cx.accessibility_changed();
            }
            Does::Tick(block, ticked) => {
                if let (Some(make), Some(id)) = (&self.kind.on_tick, self.kind.text.id(*block)) {
                    cx.send(make(id, *ticked));
                }
            }
        }
    }

    /// Follows `link`: the app takes it, or it is a heading of this text, or
    /// it opens outside the app.
    fn follow(&mut self, cx: &mut EventCx<'_>, link: &Link) {
        if let Some(act) = self.kind.on_link.as_ref().and_then(|make| make(link)) {
            cx.send(act);
        } else if let Some(anchor) = link.anchor() {
            let anchor = anchor.to_owned();
            if self.go_to(&anchor) {
                self.moved(cx);
            }
        } else if let Some(url) = link.opens() {
            cx.open_url(url);
        }
    }

    /// Scrolls to the heading of the name `anchor`. Returns whether the
    /// page moves.
    pub(super) fn go_to(&mut self, anchor: &str) -> bool {
        let named = |name: &str| {
            let heading = self.kind.text.outline().iter().find(|heading| heading.anchor() == name);
            heading.map(|heading| heading.block().place())
        };
        // One in other letters is often written as numbers.
        let block = named(anchor).or_else(|| named(&decoded(anchor)));
        block.is_some_and(|block| self.go_to_block(block))
    }

    /// Scrolls so that `block` is at the top. Returns whether the page moves.
    pub(super) fn go_to_block(&mut self, block: usize) -> bool {
        let Some(piece) = self.page.first_of(block) else { return false };
        if self.scrolls {
            return self.jump_to_piece(piece, block);
        }
        let place = self.page.frame(block).rect;
        let above = Vector::new(0.0, LINE / 2.0);
        let area = Rect::new(place.origin + self.corner() - above, Size::new(place.width(), LINE));
        self.in_sight = Some(InSight { area, to_top: true });
        true
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        let position = pointer.position();
        let at = self.on_page(position);
        // The margin beside the lines is a part of the text: choosing words may
        // begin there.
        let is_inside = Rect::new(Point::default(), self.size).contains(position)
            && !self.page.pieces.is_empty();
        let by_finger = pointer.kind() == PointerKind::Touch;
        match (pointer.phase(), pointer.button()) {
            (PointerPhase::Down, Some(PointerButton::Primary)) if is_inside => {
                self.stop = None;
                self.pressed = self.page.stop_at(at, by_finger);
                self.rest_on(None);
                if self.pressed.as_ref().is_some_and(Stop::is_button) {
                    self.moved(cx);
                    return Handled::Yes;
                }
                let count = self.clicks.press(position, pointer.time());
                let intent = match count {
                    1 => Intent::Place { at, extend: pointer.modifiers().shift },
                    _ => {
                        let unit = if count == 2 { Unit::Word } else { Unit::Paragraph };
                        Intent::Select(unit, self.offset_at(at))
                    }
                };
                self.drag = Some(Drag { at: position, last: cx.now() });
                self.choose(cx, intent);
                Handled::Yes
            }
            (PointerPhase::Move, _) if self.drag.is_some() => {
                self.drag = Some(Drag { at: position, last: cx.now() });
                self.choose(cx, Intent::Drag { to: at });
                Handled::Yes
            }
            (PointerPhase::Up, Some(PointerButton::Primary))
                if self.drag.is_some() || self.pressed.is_some() =>
            {
                let has_dragged = self.drag.take().is_some() && !self.chosen().is_empty();
                self.offer(cx);
                let pressed = self.pressed.take();
                if !has_dragged
                    && let Some(stop) = pressed
                    && self.page.stop_at(at, by_finger).as_ref() == Some(&stop)
                {
                    self.go(cx, &stop);
                    self.stop = Some(stop);
                }
                Handled::Yes
            }
            (PointerPhase::Leave | PointerPhase::Cancel, _) => {
                self.drag = None;
                self.rest_left();
                if self.pointed.take().is_some() {
                    cx.repaint();
                }
                Handled::No
            }
            (PointerPhase::Move | PointerPhase::Enter, _) if is_inside => {
                let stop = self.page.stop_at(at, by_finger);
                self.rest_on(stop.as_ref());
                cx.set_cursor(match &stop {
                    Some(Stop { does: Does::Follow(_), .. }) => CursorShape::Pointer,
                    Some(_) => CursorShape::Default,
                    None => CursorShape::Text,
                });
                let on_button = stop.as_ref().is_some_and(Stop::is_button);
                let of_block = stop.filter(|stop| matches!(stop.does, Does::Load | Does::Tick(..)));
                let of_block = of_block.map(|stop| self.page.block_of(stop.leaf));
                let under = of_block.or_else(|| self.page.code_at(at));
                let pointed = under.map(|block| (block, on_button));
                if self.pointed != pointed {
                    self.pointed = pointed;
                    cx.repaint();
                }
                Handled::No
            }
            _ => Handled::No,
        }
    }

    /// The byte of the page's words at `at`.
    fn offset_at(&mut self, at: Point) -> usize {
        let mut probe = self.editing.clone();
        let words = self.page.joined.clone();
        let place = Intent::Place { at, extend: false };
        probe.act(place, &*words, &mut self.page, Duration::ZERO);
        probe.selections()[0].head
    }

    /// How fast the page goes by under a drag that is past an edge, in
    /// pixels a second.
    fn drag_speed(&self) -> Option<f64> {
        let at = self.drag?.at.y;
        let out = if at < self.view.top() {
            at - self.view.top()
        } else {
            (at - self.view.bottom()).max(0.0)
        };
        let speed = (out * SPEED.0).clamp(-SPEED.1, SPEED.1);
        (self.scrolls && speed != 0.0).then_some(speed)
    }

    pub(super) fn drag_due(&self) -> Option<Duration> {
        self.drag_speed()?;
        self.drag.map(|drag| drag.last + EVERY)
    }

    /// Scrolls under a drag that is past an edge, and chooses on.
    pub(super) fn drag_on(&mut self, now: Duration) -> bool {
        let (Some(speed), Some(drag)) = (self.drag_speed(), self.drag) else { return false };
        // A window that was away has not been scrolled all the while.
        let passed = now.saturating_sub(drag.last).min(EVERY * 4).as_secs_f64();
        self.drag = Some(Drag { last: now, ..drag });
        if !self.scroll_by(speed * passed) {
            return false;
        }
        let words = self.page.joined.clone();
        let to = self.on_page(drag.at);
        self.editing.act(Intent::Drag { to }, &*words, &mut self.page, now);
        self.fill();
        true
    }

    /// What the screen reader asks of a link.
    fn reader_asks(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        let Some(key) = cx.part() else { return Handled::No };
        let shown = self.shown.clone().flat_map(|piece| self.page.stops(piece));
        let Some(stop) = shown.into_iter().find(|stop| stop.key() == key) else {
            return Handled::No;
        };
        match action {
            Action::Default => self.go(cx, &stop),
            Action::Focus | Action::ScrollIntoView => {
                self.show(stop.leaf, stop.range.clone());
                self.stop = Some(stop);
                self.fill();
                cx.focus_self();
                self.moved(cx);
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }
}
