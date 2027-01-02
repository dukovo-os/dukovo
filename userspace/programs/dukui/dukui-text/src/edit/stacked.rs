// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layouts of a text a control edits (section 14.6 of the design):
//! each paragraph laid out in one style for one width when the editing
//! core or the control first asks for it, and stacked from the top. A
//! paragraph not laid out yet is taken to be one line tall, as a list
//! takes a row it has not measured (section 13.4), so a key in a document
//! of millions of lines lays out the paragraphs it reaches and those in
//! view, and the height each layout finds corrects the estimate from then
//! on. Each paragraph takes its direction from its first strong letter,
//! and the region's where it has none (section 14.8).
//!
//! A code editor cuts a paragraph of more than ten thousand bytes in
//! parts ([`Stacked::in_parts`]), each laid out as it is asked for: they
//! follow one another down where the text wraps, and lie side by side on
//! one line where it does not. A part breaks its last line where it is cut.
//! And it hides the paragraphs of its folds ([`Stacked::hide`]), which then
//! have no height, and leaves room between two for what it draws there itself
//! ([`Stacked::leave_room`]).
//!
//! The control tells the layouts of each change made to its text, its own
//! and the app's, with [`Stacked::changed`], which drops the layouts the
//! change touched and moves the rest with their text; a text made afresh
//! is [`Stacked::forget`]. When a line shows in the wrong place after an
//! edit, start at `changed`, and at the property test that compares the
//! kept layouts with fresh ones.

mod known;

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use dukui_render::geometry::{Point, Size};

use self::known::{
    Hidden, Known, LONG, Lengths, PART, Part, Rooms, cut, first_touched, moved_by, part_at,
    parts_in,
};
use super::{Block, Changes, Layouts, Source, Splice, signed};
use crate::{Direction, Laid, Options, Shaper, TextStyle, first_strong};

/// How many paragraphs keep their layouts: more than three screens of a
/// tall window, so the paragraphs in view, those a screen above and below
/// and those the cursors were last in stay laid out. A control as tall as
/// its text has more in view, which [`Stacked::in_band`] says.
const LAID_KEPT: usize = 512;

/// How many paragraphs keep the height they were found to have once their
/// layouts go. The rest are taken at one line again; the control keeps
/// the text in view still when one above it changes.
const HEIGHTS_KEPT: usize = 16_384;

/// What a text is laid out as: see [`Stacked::shown_as`].
pub type ShownAs = fn(&str) -> Cow<'_, str>;

/// A text's paragraphs, laid out as they are asked for and stacked.
pub struct Stacked {
    shaper: Shaper,
    style: TextStyle,
    options: Options,
    width: Option<f64>,
    scale: f64,
    /// Whether a long paragraph is laid out in parts.
    in_parts: bool,
    /// What a text is laid out as, in as many bytes.
    shown_as: Option<ShownAs>,
    /// The paragraphs that show at no height.
    hidden: Hidden,
    /// The paragraphs with room above them, and how high each room is.
    rooms: Rooms,
    /// An empty paragraph laid out: the height every paragraph not laid
    /// out yet is taken to have.
    blank: Arc<Laid>,
    /// The width of a digit in the style, which a part of a long paragraph
    /// not laid out yet is taken to have for each of its bytes.
    digit: f64,
    /// The paragraphs measured, in the text's order.
    known: Vec<Known>,
    /// For each of `known` and past the last, how much taller than one
    /// line each the paragraphs measured before it are together. Valid up
    /// to `summed`.
    beyond: Vec<f64>,
    summed: usize,
    /// Where the composition showed in the layouts kept.
    splice: Splice,
    /// Counts the asks for a layout, which each paragraph notes its last
    /// of, so the ones asked for longest ago go first.
    clock: u64,
    /// How many paragraphs the control showed at once, at the most, since
    /// the layouts were last forgotten: it holds their layouts itself, and
    /// asks for each of them again at the next key.
    in_band: usize,
    /// How many paragraphs have been laid out, for tests of the work a key
    /// does.
    laid_out: usize,
}

impl Stacked {
    /// Layouts in `style` and `options` for `width` (none: one line a
    /// paragraph) at `scale`, the screen's scale times the person's text
    /// size. `options.direction` is the region's: a paragraph with a
    /// strong letter takes that letter's.
    #[must_use]
    pub fn new(
        shaper: Shaper,
        style: TextStyle,
        options: Options,
        width: Option<f64>,
        scale: f64,
    ) -> Stacked {
        let blank = shaper.layout("", &style, &options, width, scale);
        let digit = digit(&shaper, &style, scale);
        Stacked {
            shaper,
            style,
            options,
            width,
            scale,
            in_parts: false,
            shown_as: None,
            hidden: Hidden::default(),
            rooms: Rooms::default(),
            blank,
            digit,
            known: Vec::new(),
            beyond: vec![0.0],
            summed: 0,
            splice: Splice::default(),
            clock: 0,
            in_band: 0,
            laid_out: 0,
        }
    }

    /// Lays the text out in `options`, for `width` and at `scale` from
    /// here on: the layouts kept go when any of them differs, and then this
    /// says so.
    pub fn set_format(&mut self, options: Options, width: Option<f64>, scale: f64) -> bool {
        if options == self.options && width == self.width && scale == self.scale {
            return false;
        }
        self.options = options;
        self.width = width;
        self.scale = scale;
        self.blank = self.shaper.layout("", &self.style, &self.options, width, scale);
        self.digit = digit(&self.shaper, &self.style, scale);
        self.forget();
        true
    }

    /// Lays a paragraph of more than ten thousand bytes out in parts.
    #[must_use]
    pub fn in_parts(mut self) -> Stacked {
        self.in_parts = true;
        self
    }

    /// Lays each text out as `shown_as` gives it: with other letters in
    /// place of characters that do not show. What it gives has as many
    /// bytes, and its characters start where the text's do.
    #[must_use]
    pub fn shown_as(mut self, shown_as: ShownAs) -> Stacked {
        self.shown_as = Some(shown_as);
        self
    }

    /// Hides `paragraphs`, counted from 0, in order and apart, which then
    /// have no height, and shows all others. The first paragraph always
    /// shows. After a change that moves them in number the control hides
    /// them anew.
    pub fn hide(&mut self, paragraphs: Vec<Range<usize>>) {
        if self.hidden.ranges() != paragraphs {
            self.hidden = Hidden::new(paragraphs);
            self.summed = 0;
        }
    }

    /// Leaves room `high` above each of `paragraphs`, counted from 0 and in
    /// order, for what the control draws between the lines. One named twice has
    /// room for two, and one past the last has it under the text. After a change
    /// that moves them in number the control names them anew.
    pub fn leave_room(&mut self, paragraphs: Vec<usize>, high: f64) {
        self.rooms = Rooms { above: paragraphs, high };
    }

    /// Forgets every layout and height, for a text made afresh that has no
    /// history with the one laid out.
    pub fn forget(&mut self) {
        self.known.clear();
        self.summed = 0;
        self.in_band = 0;
    }

    /// Follows `changes`, made to the text, which `source` holds with them: the
    /// paragraphs they touched are laid out again when next asked for, and
    /// the rest move with their text.
    pub fn changed(&mut self, source: &dyn Source, changes: &Changes) {
        let mut kept = Vec::with_capacity(self.known.len());
        let mut next = 0;
        let mut shift: isize = 0;
        // How far the paragraphs between two changes moved in number,
        // which one of them asks the source; none moved before the first.
        let mut moved: Option<isize> = Some(0);
        for known in self.known.drain(..) {
            while let Some(change) = changes.changes.get(next)
                && change.range.end < known.range.start
            {
                shift += moved_by(change);
                next += 1;
                moved = None;
            }
            let start = known.range.start.saturating_add_signed(shift);
            // A change from the end of the paragraph before to the start
            // of the one after touches it: it joins, splits or extends it.
            let touched =
                changes.changes.get(next).filter(|change| change.range.start <= known.range.end);
            let (end, first_gone) = match touched {
                // The parts of a long paragraph before the change stay as
                // they are.
                Some(change) if change.range.start > known.range.start + PART => {
                    let end = source.paragraph(start).end;
                    if !self.in_parts || known.range.len() <= LONG || end - start <= LONG {
                        continue;
                    }
                    (end, first_touched(known.range.start, change.range.start))
                }
                Some(_) => continue,
                None => (known.range.end.saturating_add_signed(shift), usize::MAX),
            };
            let by = *moved
                .get_or_insert_with(|| signed(source.paragraph_index(start)) - signed(known.index));
            let index = known.index.saturating_add_signed(by);
            let mut parts = known.parts;
            if first_gone != usize::MAX {
                parts.retain(|part| part.number < first_gone);
            }
            kept.push(Known { range: start..end, index, parts, ..known });
        }
        self.known = kept;
        for at in 0..self.known.len() {
            // One cut in parts whose text changed is as long as its parts
            // are taken to be now.
            if self.known[at].range.len() > LONG && self.in_parts {
                self.known[at].size = self.size_of(&self.known[at]);
            }
        }
        self.summed = 0;
    }

    /// The layouts of `source`, the text this follows, with the
    /// composition where `splice` shows it, as the editing core and the
    /// control ask for them.
    pub fn over<'a>(&'a mut self, source: &'a dyn Source, splice: &Splice) -> Over<'a> {
        if *splice != self.splice {
            let old = std::mem::replace(&mut self.splice, splice.clone());
            for head in [old.head(), splice.head()].into_iter().flatten() {
                let at = self.known.partition_point(|known| known.range.end < head);
                if let Some(known) = self.known.get_mut(at)
                    && known.range.start <= head
                {
                    let near = (head - known.range.start) / PART;
                    let whole = !self.in_parts || known.range.len() <= LONG;
                    for part in &mut known.parts {
                        if whole || part.number.abs_diff(near) <= 1 {
                            part.laid = None;
                        }
                    }
                }
            }
        }
        self.keep_to_bounds();
        Over { stacked: self, source }
    }

    /// The height of a line in the style: what a paragraph not laid out
    /// yet is taken to be.
    #[must_use]
    pub fn line_height(&self) -> f64 {
        self.blank.size().height
    }

    /// The first baseline of a line in the style, from its top.
    #[must_use]
    pub fn line_baseline(&self) -> f64 {
        self.blank.first_baseline()
    }

    /// How many paragraphs have been laid out since this was made, for
    /// tests of the work a key does.
    #[must_use]
    pub fn laid_out(&self) -> usize {
        self.laid_out
    }

    /// Where each part measured starts, for a test that has a fresh layout
    /// measure the same.
    #[cfg(test)]
    pub(crate) fn known_parts(&self) -> Vec<usize> {
        let of = |known: &Known| {
            let whole = self.parts_of(&known.range) == 1;
            let start = known.range.start;
            let at = move |part: &Part| if whole { start } else { start + part.number * PART };
            known.parts.iter().map(at).collect::<Vec<usize>>()
        };
        self.known.iter().flat_map(of).collect()
    }

    /// The height a paragraph's top is from, for arithmetic that would
    /// divide by a line of no height.
    fn line(&self) -> f64 {
        self.line_height().max(1.0)
    }

    /// Brings `beyond` up to date.
    fn sum(&mut self) {
        let line = self.line();
        self.beyond.resize(self.known.len() + 1, 0.0);
        for at in self.summed..self.known.len() {
            let known = &self.known[at];
            let hidden = self.hidden.around(known.index).is_some();
            let beyond = if hidden { 0.0 } else { known.size.height - line };
            self.beyond[at + 1] = self.beyond[at] + beyond;
        }
        self.summed = self.known.len();
    }

    /// The top of paragraph `index`, under the room above it.
    fn top(&mut self, index: usize) -> f64 {
        self.top_of_lines(index) + self.rooms.above(index)
    }

    /// The paragraph that shows at height `y`, as [`Stacked::index_among_lines`]
    /// counts it: in the room above one it is that one.
    fn index_at(&mut self, y: f64, count: usize) -> usize {
        // The rooms that begin at or above `y`, which are as much in order as
        // their paragraphs.
        let (mut low, mut high) = (0, self.rooms.above.len());
        while low < high {
            let middle = low + (high - low) / 2;
            let paragraph = self.rooms.above[middle];
            if self.top_of_lines(paragraph) + middle as f64 * self.rooms.high <= y {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let lower = y - low as f64 * self.rooms.high;
        match low.checked_sub(1) {
            Some(last) => {
                let under = self.top_of_lines(self.rooms.above[last]);
                self.index_among_lines(lower.max(under), count)
            }
            None => self.index_among_lines(lower, count),
        }
    }

    /// The top of paragraph `index` without the rooms, from the paragraphs
    /// measured before it and one line for each of the others.
    fn top_of_lines(&mut self, index: usize) -> f64 {
        self.sum();
        let at = self.known.partition_point(|known| known.index < index);
        self.hidden.shown_before(index) as f64 * self.line() + self.beyond[at]
    }

    /// The paragraph that shows at height `y` were there no rooms, counted from
    /// 0, of the `count` the text has: the first above the text, the last below
    /// it.
    fn index_among_lines(&mut self, y: f64, count: usize) -> usize {
        self.sum();
        let line = self.line();
        let hidden = &self.hidden;
        // Counted in the paragraphs that show.
        let place = |at: usize| hidden.shown_before(self.known[at].index);
        let top_of = |at: usize| place(at) as f64 * line + self.beyond[at];
        // The measured paragraphs whose tops are at or above `y` come
        // first; their tops rise with their index.
        let (mut low, mut high) = (0, self.known.len());
        while low < high {
            let middle = low + (high - low) / 2;
            if top_of(middle) <= y {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let shown = match low.checked_sub(1) {
            Some(at) if hidden.around(self.known[at].index).is_some() => {
                place(at) + lines_in(y - top_of(at), line)
            }
            Some(at) => {
                let bottom = top_of(at) + self.known[at].size.height;
                if y < bottom { place(at) } else { place(at) + 1 + lines_in(y - bottom, line) }
            }
            None => lines_in(y, line),
        };
        let before_next = if low < self.known.len() { place(low) } else { usize::MAX };
        let last = hidden.shown_before(count).saturating_sub(1);
        hidden.index_of(shown.min(before_next).min(last))
    }

    /// How many parts `paragraph` is laid out in.
    fn parts_of(&self, paragraph: &Range<usize>) -> usize {
        if self.in_parts && paragraph.len() > LONG { parts_in(paragraph.len()) } else { 1 }
    }

    /// What `len` bytes of a long paragraph not laid out yet are taken to
    /// be.
    fn taken(&self, len: usize) -> Size {
        match self.width {
            Some(width) => {
                let columns = (width / self.digit.max(1.0)).max(1.0);
                Size::new(width, (len as f64 / columns).ceil() * self.line())
            }
            None => Size::new(len as f64 * self.digit, self.line_height()),
        }
    }

    /// The lengths of the parts of `known`, which is cut.
    fn lengths<'k>(&self, known: &'k Known) -> Lengths<'k> {
        let count = self.parts_of(&known.range);
        let (usual, last) =
            (self.taken(PART), self.taken(known.range.len().saturating_sub((count - 1) * PART)));
        let down = self.width.is_some();
        let along = |size: Size| if down { size.height } else { size.width };
        Lengths { parts: &known.parts, count, usual: along(usual), last: along(last), down }
    }

    /// The size of all of `known`, which is cut in parts.
    fn size_of(&self, known: &Known) -> Size {
        let lengths = self.lengths(known);
        let long = lengths.before(lengths.count);
        let widest = known.parts.iter().map(|part| part.size.width).fold(0.0, f64::max);
        if lengths.down { Size::new(widest, long) } else { Size::new(long, self.line_height()) }
    }

    /// The options `text`, a part of `paragraph`, is laid out in: its
    /// direction is the paragraph's first strong letter's. A line of many
    /// parts side by side reads left to right, so that a part's place needs
    /// none of those after it.
    fn direction_of(
        &self,
        source: &dyn Source,
        paragraph: &Range<usize>,
        text: &str,
        whole: bool,
    ) -> Direction {
        let found = if whole {
            first_strong(text)
        } else if self.width.is_none() {
            Some(Direction::LeftToRight)
        } else {
            first_strong(&source.slice(paragraph.start..cut(source, paragraph, 1)))
        };
        found.unwrap_or(self.options.direction)
    }

    /// Part `number` of `paragraph`, a paragraph of `source`: the layout
    /// kept, or one laid out and measured on the spot.
    fn measure(&mut self, source: &dyn Source, paragraph: Range<usize>, number: usize) -> Block {
        self.clock += 1;
        let count = self.parts_of(&paragraph);
        let whole = count == 1;
        let range = if whole {
            paragraph.clone()
        } else {
            cut(source, &paragraph, number)..cut(source, &paragraph, number + 1)
        };
        let ends = number + 1 == count;
        let head = self.splice.head().filter(|head| {
            range.start <= *head && (*head < range.end || (ends && *head == range.end))
        });
        let at = match self.known.binary_search_by_key(&paragraph.start, |k| k.range.start) {
            Ok(at) if self.known[at].range == paragraph => at,
            found => {
                let (Ok(at) | Err(at)) = found;
                let index = source.paragraph_index(paragraph.start);
                let known = Known {
                    range: paragraph.clone(),
                    index,
                    size: Size::default(),
                    parts: Vec::with_capacity(1),
                };
                if found.is_ok() {
                    self.known[at] = known;
                } else {
                    self.known.insert(at, known);
                }
                at
            }
        };
        let place = self.known[at].parts.binary_search_by_key(&number, |part| part.number);
        let kept = place.ok().and_then(|place| {
            let part = &mut self.known[at].parts[place];
            part.used = self.clock;
            part.laid.clone()
        });
        let laid = kept.unwrap_or_else(|| {
            let text = source.slice(range.clone());
            let text = match self.shown_as {
                Some(shown_as) => Cow::Owned(shown_as(&text).into_owned()),
                None => text,
            };
            let shown =
                if head.is_some() { self.splice.shown(&text, range.clone()).0 } else { text };
            let direction = self.direction_of(source, &paragraph, &shown, whole);
            let own;
            let options = if whole && direction == self.options.direction {
                &self.options
            } else {
                own = Options { direction, is_part: !whole, ..self.options.clone() };
                &own
            };
            let laid = self.shaper.layout(&shown, &self.style, options, self.width, self.scale);
            self.laid_out += 1;
            let part =
                Part { number, size: laid.size(), laid: Some(Arc::clone(&laid)), used: self.clock };
            let parts = &mut self.known[at].parts;
            match place {
                Ok(place) => parts[place] = part,
                Err(place) => parts.insert(place, part),
            }
            let size = if whole { laid.size() } else { self.size_of(&self.known[at]) };
            self.known[at].size = size;
            self.summed = self.summed.min(at);
            laid
        });
        let (index, along) = (
            self.known[at].index,
            if whole { 0.0 } else { self.lengths(&self.known[at]).before(number) },
        );
        let top = self.top(index);
        let beside = !whole && self.width.is_none();
        let place = if beside { Point::new(along, top) } else { Point::new(0.0, top + along) };
        Block {
            spliced: head.map(|head| (head - range.start, self.splice.composed())),
            range,
            laid,
            at: place,
            paragraph: index,
            starts: number == 0,
            ends,
            row: beside.then_some(paragraph),
        }
    }
    /// Lets go of the layouts asked for longest ago past [`LAID_KEPT`],
    /// and of the heights past [`HEIGHTS_KEPT`], once a quarter more is
    /// held, so the work is done seldom.
    fn keep_to_bounds(&mut self) {
        let laid_kept = LAID_KEPT.max(self.in_band);
        let heights_kept = HEIGHTS_KEPT.max(self.in_band);
        let laid = |known: &[Known]| {
            let parts = known.iter().flat_map(|known| &known.parts);
            parts.filter(|part| part.laid.is_some()).map(|part| part.used).collect::<Vec<u64>>()
        };
        let held = laid(&self.known);
        if held.len() > laid_kept + laid_kept / 4 {
            let oldest = nth_newest(held, laid_kept);
            for part in self.known.iter_mut().flat_map(|known| &mut known.parts) {
                if part.used < oldest {
                    part.laid = None;
                }
            }
        }
        let line = self.line_height();
        let before = self.known.len();
        // A height of one line is what the estimate gives already.
        self.known.retain(|known| {
            known.size.height != line || known.parts.iter().any(|part| part.laid.is_some())
        });
        if self.known.len() > heights_kept + heights_kept / 4 {
            let used = |known: &Known| known.parts.iter().map(|part| part.used).max().unwrap_or(0);
            let oldest = nth_newest(self.known.iter().map(used).collect(), heights_kept);
            self.known.retain(|known| used(known) >= oldest);
        }
        if self.known.len() != before {
            self.summed = 0;
        }
    }
}

/// The `nth` greatest of `used`: what was used before it is what to let
/// go.
fn nth_newest(mut used: Vec<u64>, nth: usize) -> u64 {
    let Some(at) = used.len().checked_sub(nth) else { return 0 };
    *used.select_nth_unstable(at).1
}

/// The width of a digit in `style`.
fn digit(shaper: &Shaper, style: &TextStyle, scale: f64) -> f64 {
    shaper.layout("0", style, &Options::default(), None, scale).size().width
}

/// How many whole lines of `line` fit in `height`: none for a height
/// above the text.
fn lines_in(height: f64, line: f64) -> usize {
    if height <= 0.0 {
        return 0;
    }
    // Saturates for a height past any text, which the caller clamps.
    (height / line).floor() as usize
}

/// The layouts of one text, as [`Stacked::over`] gives them.
pub struct Over<'a> {
    stacked: &'a mut Stacked,
    source: &'a dyn Source,
}

impl Over<'_> {
    /// The width of the widest paragraph laid out, and the height of them
    /// all, those not laid out yet taken at one line each.
    pub fn size(&mut self) -> Size {
        let count = self.count();
        let height = self.stacked.top(count);
        let width = self.stacked.known.iter().map(|known| known.size.width).fold(0.0, f64::max);
        Size::new(width, height)
    }

    /// Where the paragraph that shows at height `y` starts, as far as the
    /// layouts made say: this makes none.
    pub fn start_at(&mut self, y: f64) -> usize {
        let count = self.count();
        let index = self.stacked.index_at(y, count);
        self.source.paragraph_start(index).unwrap_or(self.source.len())
    }

    /// Where paragraph `index`, counted from 0, begins, under the room above it,
    /// as far as the layouts made say; for one past the last, where the text and
    /// all rooms end.
    pub fn top_of(&mut self, index: usize) -> f64 {
        self.stacked.top(index)
    }

    /// How many paragraphs the text has.
    fn count(&self) -> usize {
        self.source.paragraph_index(self.source.len()) + 1
    }

    /// The paragraph after the `index`th, `paragraph`, or before it: the
    /// next of those that show, when `shown`.
    fn next_to(
        &self,
        paragraph: &Range<usize>,
        index: usize,
        down: bool,
        shown: bool,
    ) -> Option<Range<usize>> {
        let source = self.source;
        let next = if down { index + 1 } else { index.checked_sub(1)? };
        if shown && let Some(hidden) = self.stacked.hidden.around(next) {
            let past = if down { hidden.end } else { hidden.start.checked_sub(1)? };
            return source.paragraph_start(past).map(|start| source.paragraph(start));
        }
        let (gap, at) = if down {
            let gap = source.break_at(paragraph.end);
            (gap, paragraph.end + gap)
        } else {
            let gap = source.break_before(paragraph.start);
            (gap, paragraph.start - gap)
        };
        (gap > 0).then(|| source.paragraph(at))
    }

    /// The paragraph `block` is or is a part of, and which part it is.
    fn paragraph_of(&self, block: &Block) -> (Range<usize>, usize) {
        let paragraph = self.source.paragraph(block.range.start);
        let number = if self.stacked.parts_of(&paragraph) == 1 {
            0
        } else {
            part_at(self.source, &paragraph, block.range.start, false)
        };
        (paragraph, number)
    }

    /// The part of `paragraph`, which has its top at `top`, that is nearest
    /// `at`.
    fn nearest_part(&mut self, paragraph: Range<usize>, top: f64, at: Point) -> Block {
        let number = match self.stacked.parts_of(&paragraph) {
            1 => 0,
            count => {
                let stacked = &self.stacked;
                let start = paragraph.start;
                let found = stacked.known.binary_search_by_key(&start, |known| known.range.start);
                let along = if stacked.width.is_some() { at.y - top } else { at.x };
                match found {
                    Ok(at) => stacked.lengths(&stacked.known[at]).at(along),
                    // Nothing of it is measured, so it counts as one line
                    // until its first part is.
                    Err(_) if stacked.width.is_some() => 0,
                    Err(_) => {
                        let usual = stacked.taken(PART).width.max(1.0);
                        ((along.max(0.0) / usual) as usize).min(count - 1)
                    }
                }
            }
        };
        self.stacked.measure(self.source, paragraph, number)
    }
}

impl Layouts for Over<'_> {
    fn block(&mut self, offset: usize, ending: bool) -> Block {
        let offset = offset.min(self.source.len());
        let paragraph = self.source.paragraph(offset);
        let number = if self.stacked.parts_of(&paragraph) == 1 {
            0
        } else {
            part_at(self.source, &paragraph, offset, ending)
        };
        self.stacked.measure(self.source, paragraph, number)
    }

    fn block_at(&mut self, at: Point) -> Block {
        let count = self.count();
        let index = self.stacked.index_at(at.y, count);
        let start = self.source.paragraph_start(index).unwrap_or(self.source.len());
        let top = self.stacked.top(index);
        self.nearest_part(self.source.paragraph(start), top, at)
    }

    fn beside(&mut self, block: &Block, down: bool, across: f64) -> Option<Block> {
        if block.row.is_none() {
            let (paragraph, number) = self.paragraph_of(block);
            let number = if down { number + 1 } else { number.wrapping_sub(1) };
            if number < self.stacked.parts_of(&paragraph) {
                return Some(self.stacked.measure(self.source, paragraph, number));
            }
        }
        let paragraph = match &block.row {
            Some(row) => row.clone(),
            None => self.source.paragraph(block.range.start),
        };
        let next = self.next_to(&paragraph, block.paragraph, down, true)?;
        if self.stacked.width.is_some() {
            let number = if down { 0 } else { self.stacked.parts_of(&next) - 1 };
            return Some(self.stacked.measure(self.source, next, number));
        }
        Some(self.nearest_part(next, block.at.y, Point::new(across, block.at.y)))
    }

    fn after(&mut self, block: &Block) -> Option<Block> {
        let (paragraph, number) = self.paragraph_of(block);
        if number + 1 < self.stacked.parts_of(&paragraph) {
            return Some(self.stacked.measure(self.source, paragraph, number + 1));
        }
        let next = self.next_to(&paragraph, block.paragraph, true, false)?;
        Some(self.stacked.measure(self.source, next, 0))
    }

    fn before(&mut self, block: &Block) -> Option<Block> {
        let (paragraph, number) = self.paragraph_of(block);
        if number > 0 {
            return Some(self.stacked.measure(self.source, paragraph, number - 1));
        }
        let previous = self.next_to(&paragraph, block.paragraph, false, false)?;
        let last = self.stacked.parts_of(&previous) - 1;
        Some(self.stacked.measure(self.source, previous, last))
    }

    fn band(&mut self, down: Range<f64>, across: Range<f64>) -> Vec<Block> {
        let mut block = self.block_at(Point::new(across.start, down.start));
        let mut band: Vec<Block> = Vec::new();
        loop {
            let (paragraph, mut number) = self.paragraph_of(&block);
            let index = block.paragraph;
            let count = self.stacked.parts_of(&paragraph);
            let beside = block.row.is_some();
            loop {
                let (right, bottom) = (block.at.x + block.laid.size().width, block.bottom());
                band.push(block);
                number += 1;
                let more = if beside { right < across.end } else { bottom < down.end };
                if number >= count || !more {
                    break;
                }
                block = self.stacked.measure(self.source, paragraph.clone(), number);
            }
            let bottom = band.last().map_or(0.0, Block::bottom);
            let next =
                if bottom < down.end { self.next_to(&paragraph, index, true, true) } else { None };
            let Some(next) = next else {
                self.stacked.in_band = self.stacked.in_band.max(band.len());
                return band;
            };
            block = if self.stacked.width.is_none() {
                self.nearest_part(next, bottom, Point::new(across.start, bottom))
            } else {
                self.stacked.measure(self.source, next, 0)
            };
        }
    }
}
