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
//! The control tells the layouts of each change made to its text, its own
//! and the app's, with [`Stacked::changed`], which drops the layouts the
//! change touched and moves the rest with their text; a text made afresh
//! is [`Stacked::forget`]. When a line shows in the wrong place after an
//! edit, start at `changed`, and at the property test that compares the
//! kept layouts with fresh ones.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use dukui_render::geometry::Size;
use icu_properties::CodePointMapData;
use icu_properties::props::BidiClass;

use super::{Changes, Layouts, Source, Splice, signed};
use crate::{Direction, Laid, Options, Shaper, TextStyle};

/// How many paragraphs keep their layouts: more than three screens of a
/// tall window, so the paragraphs in view, those a screen above and below
/// and those the cursors were last in stay laid out. A control as tall as
/// its text has more in view, which [`Stacked::in_band`] says.
const LAID_KEPT: usize = 512;

/// How many paragraphs keep the height they were found to have once their
/// layouts go. The rest are taken at one line again; the control keeps
/// the text in view still when one above it changes.
const HEIGHTS_KEPT: usize = 16_384;

/// A text's paragraphs, laid out as they are asked for and stacked.
pub struct Stacked {
    shaper: Shaper,
    style: TextStyle,
    options: Options,
    width: Option<f64>,
    scale: f64,
    /// An empty paragraph laid out: the height every paragraph not laid
    /// out yet is taken to have.
    blank: Arc<Laid>,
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

/// A paragraph measured: where it is, its height, and its layout while
/// it is kept.
#[derive(Clone, Debug)]
struct Known {
    /// Its bytes, without its line break.
    range: Range<usize>,
    /// Which paragraph of the text it is, counted from 0.
    index: usize,
    height: f64,
    width: f64,
    laid: Option<Arc<Laid>>,
    used: u64,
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
        Stacked {
            shaper,
            style,
            options,
            width,
            scale,
            blank,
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
        self.forget();
        true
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
                shift += signed(change.text.len()) - signed(change.range.len());
                next += 1;
                moved = None;
            }
            // A change from the end of the paragraph before to the start
            // of the one after touches it: it joins, splits or extends it.
            if changes.changes.get(next).is_some_and(|change| change.range.start <= known.range.end)
            {
                continue;
            }
            let start = known.range.start.saturating_add_signed(shift);
            let end = known.range.end.saturating_add_signed(shift);
            let by = *moved
                .get_or_insert_with(|| signed(source.paragraph_index(start)) - signed(known.index));
            let index = known.index.saturating_add_signed(by);
            kept.push(Known { range: start..end, index, ..known });
        }
        self.known = kept;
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
                    known.laid = None;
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
            self.beyond[at + 1] = self.beyond[at] + self.known[at].height - line;
        }
        self.summed = self.known.len();
    }

    /// The top of paragraph `index`, from the paragraphs measured before
    /// it and one line for each of the others.
    fn top(&mut self, index: usize) -> f64 {
        self.sum();
        let at = self.known.partition_point(|known| known.index < index);
        index as f64 * self.line() + self.beyond[at]
    }

    /// The paragraph at height `y`, counted from 0, of the `count` the text
    /// has: the first above the text, the last below it.
    fn index_at(&mut self, y: f64, count: usize) -> usize {
        self.sum();
        let line = self.line();
        let top_of = |at: usize| self.known[at].index as f64 * line + self.beyond[at];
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
        let index = match low.checked_sub(1) {
            Some(at) => {
                let (known, top) = (&self.known[at], top_of(at));
                if y < top + known.height {
                    known.index
                } else {
                    known.index + 1 + lines_in(y - top - known.height, line)
                }
            }
            None => lines_in(y, line),
        };
        let before_next = self.known.get(low).map_or(usize::MAX, |known| known.index);
        index.min(before_next).min(count.saturating_sub(1))
    }

    /// The layout of `range`, a paragraph of `source`, and which paragraph
    /// it is: the one kept, or one laid out and measured on the spot.
    fn measure(&mut self, source: &dyn Source, range: Range<usize>) -> (Arc<Laid>, usize) {
        self.clock += 1;
        let found = self.known.binary_search_by_key(&range.start, |known| known.range.start);
        if let Ok(at) = found
            && self.known[at].range == range
            && let Some(laid) = self.known[at].laid.clone()
        {
            self.known[at].used = self.clock;
            return (laid, self.known[at].index);
        }
        let text = source.slice(range.clone());
        let (shown, _) = self.splice.shown(&text, range.clone());
        let options = self.options_for(&shown);
        let laid = self.shaper.layout(&shown, &self.style, &options, self.width, self.scale);
        self.laid_out += 1;
        let size = laid.size();
        match found {
            Ok(at) => {
                let known = &mut self.known[at];
                known.range = range;
                known.height = size.height;
                known.width = size.width;
                known.laid = Some(Arc::clone(&laid));
                known.used = self.clock;
                self.summed = self.summed.min(at);
                (laid, known.index)
            }
            Err(at) => {
                let index = source.paragraph_index(range.start);
                let known = Known {
                    range,
                    index,
                    height: size.height,
                    width: size.width,
                    laid: Some(Arc::clone(&laid)),
                    used: self.clock,
                };
                self.known.insert(at, known);
                self.summed = self.summed.min(at);
                (laid, index)
            }
        }
    }

    /// The options a paragraph whose text is `text` is laid out in: its
    /// direction is its first strong letter's.
    fn options_for(&self, text: &str) -> Cow<'_, Options> {
        match first_strong(text) {
            Some(direction) if direction != self.options.direction => {
                Cow::Owned(Options { direction, ..self.options.clone() })
            }
            _ => Cow::Borrowed(&self.options),
        }
    }

    /// Lets go of the layouts asked for longest ago past [`LAID_KEPT`],
    /// and of the heights past [`HEIGHTS_KEPT`], once a quarter more is
    /// held, so the work is done seldom.
    fn keep_to_bounds(&mut self) {
        let laid_kept = LAID_KEPT.max(self.in_band);
        let heights_kept = HEIGHTS_KEPT.max(self.in_band);
        let laid = self.known.iter().filter(|known| known.laid.is_some()).count();
        if laid > laid_kept + laid_kept / 4 {
            let oldest = nth_newest(self.known.iter().filter(|k| k.laid.is_some()), laid_kept);
            for known in &mut self.known {
                if known.used < oldest {
                    known.laid = None;
                }
            }
        }
        let line = self.line_height();
        let before = self.known.len();
        // A height of one line is what the estimate gives already.
        self.known.retain(|known| known.laid.is_some() || known.height != line);
        if self.known.len() > heights_kept + heights_kept / 4 {
            let oldest = nth_newest(self.known.iter(), heights_kept);
            self.known.retain(|known| known.used >= oldest);
        }
        if self.known.len() != before {
            self.summed = 0;
        }
    }
}

/// The `used` of the `nth` most recently used of `known`: those used
/// before it are the ones to let go.
fn nth_newest<'a>(known: impl Iterator<Item = &'a Known>, nth: usize) -> u64 {
    let mut used: Vec<u64> = known.map(|known| known.used).collect();
    let Some(at) = used.len().checked_sub(nth) else { return 0 };
    *used.select_nth_unstable(at).1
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

/// The direction of the first strong letter of `text`, as Unicode's
/// bidirectional algorithm finds a paragraph's (rules P2 and P3).
fn first_strong(text: &str) -> Option<Direction> {
    let classes = CodePointMapData::<BidiClass>::new();
    text.chars().find_map(|c| match classes.get(c) {
        BidiClass::LeftToRight => Some(Direction::LeftToRight),
        BidiClass::RightToLeft | BidiClass::ArabicLetter => Some(Direction::RightToLeft),
        _ => None,
    })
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
        let width = self.stacked.known.iter().map(|known| known.width).fold(0.0, f64::max);
        Size::new(width, height)
    }

    /// Each paragraph that reaches into the heights of `within`, laid out,
    /// with its top: what the control paints and gives the reader.
    pub fn band(&mut self, within: Range<f64>) -> Vec<(Range<usize>, Arc<Laid>, f64)> {
        let mut band = Vec::new();
        let mut range = self.paragraph_at(within.start);
        let (mut laid, mut top) = self.laid(range.clone());
        loop {
            let height = laid.size().height;
            band.push((range.clone(), laid, top));
            top += height;
            let gap = self.source.break_at(range.end);
            if top >= within.end || gap == 0 {
                self.stacked.in_band = self.stacked.in_band.max(band.len());
                return band;
            }
            range = self.source.paragraph(range.end + gap);
            laid = self.stacked.measure(self.source, range.clone()).0;
        }
    }

    /// How many paragraphs the text has.
    fn count(&self) -> usize {
        self.source.paragraph_index(self.source.len()) + 1
    }
}

impl Layouts for Over<'_> {
    fn laid(&mut self, paragraph: Range<usize>) -> (Arc<Laid>, f64) {
        let (laid, index) = self.stacked.measure(self.source, paragraph);
        (laid, self.stacked.top(index))
    }

    fn paragraph_at(&mut self, y: f64) -> Range<usize> {
        let count = self.count();
        let index = self.stacked.index_at(y, count);
        let start = self.source.paragraph_start(index).unwrap_or(self.source.len());
        self.source.paragraph(start)
    }
}
