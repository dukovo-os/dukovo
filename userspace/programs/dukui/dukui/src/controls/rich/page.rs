// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text as a page: its pieces, one under the other, and where each word
//! of them stands.
//!
//! A piece is what is laid out at a time: the words of a block, a line of
//! code, a row of a table. Only the pieces in view are laid out, and the
//! others stand as tall as their length lets guess, so that the first
//! screen of a long text is there at once. What the text says is one string,
//! [`Joined`], in which the editing core chooses words across the pieces.
//!
//! When words stand in the wrong place, look at [`Page::set`]; when what is
//! chosen is not what the pointer went over, at [`Joined`] and at the
//! `Layouts` below.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_text::edit::{Block as Lines, Layouts, Source};
use dukui_text::{
    Direction, Laid, Options, Parts, Shaper, TextAlign, TextStyle, Weight, first_strong,
};

use super::OnLink;
use super::remote::Offer;
use crate::collection::Heights;
use crate::layout::{Bar, TRACK};
use crate::rich::{BlockKind, FoundPlace, Link, ListMark, NoteKind, RichText, StyledText, Table};

/// How tall a line of the text is, which a page to read needs more of than
/// a label.
pub(super) const LINE: f64 = 21.0;

/// How tall a line of code is.
const CODE_LINE: f64 = 18.0;

/// How far the words of a list stand in from its marks' start.
const INDENT: f64 = 20.0;

/// Between a mark and its words.
const MARK_GAP: f64 = 5.0;

/// How far the words of a quote stand in, with the bar beside them.
const QUOTE: f64 = 14.0;

/// Around the words of a note and of code, with the line around them.
pub(super) const PAD: f64 = 11.0;

/// Beside and above the words of a cell.
const CELL: Size = Size::new(10.0, 6.0);

/// Around the words of a button, and above it.
const AROUND: Size = Size::new(12.0, 3.0);
const BETWEEN: f64 = 6.0;

/// Around the words of `code` in a sentence and of a key.
pub(super) const ROOM: u8 = 4;

/// The least room words are given, however deep they stand.
const NARROWEST: f64 = 60.0;

/// The longest words laid out as one piece, in bytes: a paragraph that is
/// longer is cut at a blank, as laying out takes time in proportion.
const LONGEST: usize = 8 * 1024;

/// The most columns of a table that are shown: more are no table to read,
/// and each is laid out for each row in view.
pub(super) const COLUMNS: usize = 256;

/// How many cells are laid out to find the widths of a table's columns.
const MEASURED: usize = 512;

/// The widest a column is made for its words, before they take more lines.
const WIDEST: f64 = 340.0;

/// The narrowest a column with many words gets before the table scrolls.
const LEAST: f64 = 96.0;

/// No block.
const NONE: u32 = u32::MAX;

/// Everything the text says as one string, a line for each stretch of words
/// that is laid out on its own.
#[derive(Debug, Default)]
pub(super) struct Joined {
    text: String,
    /// Where each stretch starts; one byte parts it from the one before.
    starts: Vec<usize>,
}

impl Joined {
    /// Adds a stretch. A line's end within it is a blank here: it is no end
    /// of the stretch.
    fn push(&mut self, words: &str) {
        if !self.starts.is_empty() {
            self.text.push('\n');
        }
        self.starts.push(self.text.len());
        if words.contains('\n') {
            self.text.push_str(&words.replace('\n', " "));
        } else {
            self.text.push_str(words);
        }
    }

    /// The bytes of the stretch `leaf`.
    pub(super) fn leaf(&self, leaf: usize) -> Range<usize> {
        let start = self.starts.get(leaf).copied().unwrap_or(self.text.len());
        let end = self.starts.get(leaf + 1).map_or(self.text.len(), |next| next - 1);
        start..end
    }

    /// The stretch that `offset` is in.
    pub(super) fn leaf_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|start| *start <= offset).saturating_sub(1)
    }

    /// How many stretches there are.
    pub(super) fn leaves(&self) -> usize {
        self.starts.len()
    }

    /// All of it.
    pub(super) fn text(&self) -> &str {
        &self.text
    }
}

impl Source for Joined {
    fn len(&self) -> usize {
        self.text.len()
    }

    fn paragraph(&self, offset: usize) -> Range<usize> {
        self.leaf(self.leaf_of(offset))
    }

    fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        Cow::Borrowed(&self.text[range])
    }

    fn break_at(&self, at: usize) -> usize {
        usize::from(at < self.text.len() && self.paragraph(at).end == at)
    }

    fn break_before(&self, at: usize) -> usize {
        usize::from(at > 0 && self.paragraph(at).start == at)
    }

    fn floor_char(&self, offset: usize) -> usize {
        self.text.floor_char_boundary(offset)
    }

    fn paragraph_index(&self, offset: usize) -> usize {
        self.leaf_of(offset)
    }

    fn paragraph_start(&self, index: usize) -> Option<usize> {
        self.starts.get(index).copied()
    }
}

/// What a piece is of its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum What {
    /// Its words, or a stretch of them.
    Words,
    /// A line of its code.
    Code,
    /// A row of its table.
    Row(u32),
    Picture,
    Break,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Piece {
    pub(super) block: u32,
    /// The first of its stretches in [`Joined`].
    pub(super) leaf: u32,
    pub(super) what: What,
}

/// Where a block stands among the others.
#[derive(Clone, Copy, Debug)]
struct Stand {
    /// The item, the quote or the note it is in.
    parent: u32,
    /// Its pieces, with those of the blocks in it.
    first: u32,
    end: u32,
    /// The list it is an item of, and which of its items, from 1.
    list: u32,
    position: u32,
    /// The way it reads: as its first letter does, and one without letters
    /// as what stands before it. None where nothing in the text has any.
    way: Option<Direction>,
}

/// What is known of a list.
#[derive(Clone, Copy, Debug, Default)]
struct List {
    /// The greatest of its numbers, which its marks leave room for.
    greatest: u32,
    items: u32,
}

/// Words laid out: which, and where from the top of their piece.
pub(super) struct Words {
    pub(super) said: StyledText,
    pub(super) laid: Arc<Laid>,
    pub(super) at: Point,
}

/// A piece laid out.
pub(super) struct Set {
    /// What is free above it, outside of a box that begins with it.
    pub(super) gap: f64,
    /// What is free under it, outside of a box that ends with it.
    pub(super) under: f64,
    /// How tall it is with both.
    pub(super) height: f64,
    /// Its stretches.
    pub(super) words: Vec<Words>,
    /// The mark of an item, or the name of a note.
    pub(super) mark: Option<Words>,
    /// The box of a task.
    pub(super) check: Option<(bool, Rect)>,
    /// What is under the description of a picture that is on the web, and
    /// the button around it.
    pub(super) offer: Option<(Words, Option<Rect>)>,
}

/// What a page is laid out for.
#[derive(Clone)]
pub(super) struct Format {
    pub(super) shaper: Shaper,
    pub(super) width: f64,
    /// The room above the first piece and under the last, which scrolls with
    /// them.
    pub(super) above: f64,
    pub(super) under: f64,
    pub(super) scale: f64,
    /// The way the page reads and its language.
    pub(super) options: Options,
    /// What each kind of note is called.
    pub(super) names: Rc<[String; 5]>,
    /// What stands under the descriptions of pictures that are on the web, by
    /// their blocks.
    pub(super) offers: Rc<HashMap<usize, Offer>>,
    /// Whether the headings of sections are as large as the text.
    pub(super) small_headings: bool,
}

impl Format {
    fn is_same(&self, other: &Format) -> bool {
        self.width == other.width
            && (self.above, self.under) == (other.above, other.under)
            && self.scale == other.scale
            && self.options == other.options
            && self.names == other.names
            && self.offers == other.offers
            && self.small_headings == other.small_headings
    }
}

/// The way the first letter of `words` reads, as far as a piece goes.
fn way_of_words(words: &str) -> Option<Direction> {
    first_strong(&words[..words.floor_char_boundary(LONGEST)])
}

/// The way the first letter of `kind` reads. Code is no language that is
/// spoken, and reads from the left wherever it stands.
fn way_of(kind: &BlockKind) -> Option<Direction> {
    match kind {
        BlockKind::Table(table) => {
            let columns = table.columns().len();
            let cells = (0..table.rows().min(MEASURED)).flat_map(|row| {
                (0..columns.min(COLUMNS)).filter_map(move |column| table.cell(row, column))
            });
            cells.take(MEASURED).find_map(|words| way_of_words(words.text()))
        }
        BlockKind::Picture(picture) => way_of_words(picture.description()),
        kind => kind.words().and_then(|words| way_of_words(words.text())),
    }
}

/// How many cells of `row` have a stretch: those up to its last words, so
/// that a table of many columns whose rows are empty takes no room.
fn cells_of(table: &Table, row: usize) -> usize {
    table.words_of(row).len().clamp(1, COLUMNS)
}

/// The columns of a table: where each starts from the table's start side,
/// and at last where they end.
type Columns = Rc<[f64]>;

/// A box or a bar behind pieces.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub(super) block: usize,
    pub(super) rect: Rect,
}

pub(super) struct Page {
    pub(super) text: RichText,
    /// What the app does with a link.
    pub(super) on_link: Option<OnLink>,
    /// Whether the boxes of tasks can be ticked.
    pub(super) has_boxes: bool,
    pub(super) joined: Rc<Joined>,
    /// Where each stretch begins in the words of its block.
    from: Vec<u32>,
    pub(super) pieces: Vec<Piece>,
    places: Vec<Stand>,
    lists: Vec<List>,
    heights: Heights,
    pub(super) format: Option<Format>,
    sets: HashMap<usize, Rc<Set>>,
    columns: HashMap<usize, Columns>,
    /// How large the pictures are that show, by their blocks.
    pictures: HashMap<usize, Size>,
    /// How far code and tables are scrolled sideways, by their blocks.
    slid: HashMap<usize, f64>,
}

/// `text` cut at blanks into parts that are laid out one by one.
fn cuts(text: &str) -> impl Iterator<Item = Range<usize>> {
    let mut at = Some(0);
    std::iter::from_fn(move || {
        let from = at?;
        let rest = &text[from..];
        if rest.len() <= LONGEST {
            at = None;
            return Some(from..text.len());
        }
        let most = rest.floor_char_boundary(LONGEST);
        let cut = rest[..most].rfind(' ').filter(|cut| *cut > 0);
        at = Some(from + cut.map_or(most, |cut| cut + 1));
        Some(from..from + cut.unwrap_or(most))
    })
}

/// The styles of `words` as the layout takes them. Code keeps some room
/// around it for its ground, and a key for its cap.
pub(super) fn options_of(words: &StyledText, base: &Options) -> Options {
    let mut options = base.clone();
    let mut parts = Parts::default();
    for span in words.spans() {
        let (range, style) = (span.range(), span.style());
        if style.strong {
            options.weights.push((range.clone(), Weight::Semibold));
        }
        if style.emphasis {
            parts.slanted.push(range.clone());
        }
        if style.code || style.source {
            parts.mono.push(range.clone());
        }
        if style.code || style.key {
            // Behind the character before it, and behind its last.
            for end in [range.start, range.end] {
                let before = words.text()[..end].char_indices().next_back();
                parts.room.extend(before.map(|(at, _)| (at, ROOM)));
            }
        }
    }
    options.parts = parts;
    options
}

/// The style of the words of a heading, where those of sections are `small`
/// or not.
fn heading(level: u8, small: bool) -> TextStyle {
    match level {
        2 if small => heading(3, small),
        1 => TextStyle::body().size(20.0).on_lines(26.0),
        2 => TextStyle::body().size(15.0).on_lines(21.0).weight(Weight::Semibold),
        _ => TextStyle::body().on_lines(LINE as f32).weight(Weight::Semibold),
    }
}

/// How wide the greatest number of a list makes its marks' column.
fn indent(greatest: u32) -> f64 {
    let digits = f64::from(greatest.checked_ilog10().unwrap_or(0) + 1);
    (digits * 7.5 + 2.0 * MARK_GAP).ceil().max(INDENT)
}

impl Page {
    pub(super) fn new(text: &RichText, on_link: Option<OnLink>) -> Page {
        let mut joined = Joined::default();
        let mut from = Vec::new();
        let mut pieces: Vec<Piece> = Vec::new();
        let mut places: Vec<Stand> = Vec::with_capacity(text.blocks().len());
        let mut lists: Vec<List> = Vec::new();
        // The blocks around, and the list that is open beside each.
        let mut around: Vec<u32> = Vec::new();
        let mut open: Vec<u32> = vec![NONE];
        for (number, block) in text.blocks().iter().enumerate() {
            let number = number as u32;
            let now = pieces.len() as u32;
            for done in around.drain(block.depth().min(around.len())..) {
                places[done as usize].end = now;
            }
            open.truncate(around.len() + 1);
            let (mut list, mut position) = (NONE, 0);
            let here = open.len() - 1;
            if let BlockKind::Item(mark, _) = block.kind() {
                if open[here] == NONE {
                    open[here] = lists.len() as u32;
                    lists.push(List::default());
                }
                list = open[here];
                let of = &mut lists[list as usize];
                of.items += 1;
                position = of.items;
                if let ListMark::Number(number) = mark {
                    of.greatest = of.greatest.max(*number);
                }
            } else {
                open[here] = NONE;
            }
            let parent = around.last().copied().unwrap_or(NONE);
            let mut piece = |joined: &Joined, what| {
                let leaf = joined.starts.len() as u32;
                pieces.push(Piece { block: number, leaf, what });
            };
            let mut push = |joined: &mut Joined, at: usize, words: &str| {
                from.push(at as u32);
                joined.push(words);
            };
            match block.kind() {
                BlockKind::Code(code) => {
                    let mut at = 0;
                    for line in code.text().split('\n') {
                        for part in cuts(line) {
                            piece(&joined, What::Code);
                            push(&mut joined, at + part.start, &line[part]);
                        }
                        at += line.len() + 1;
                    }
                }
                BlockKind::Table(table) => {
                    for row in 0..table.rows() {
                        piece(&joined, What::Row(row as u32));
                        for column in 0..cells_of(table, row) {
                            let words = table.cell(row, column).map_or("", StyledText::text);
                            push(&mut joined, 0, &words[..words.floor_char_boundary(LONGEST)]);
                        }
                    }
                }
                BlockKind::Picture(_) => {
                    piece(&joined, What::Picture);
                    push(&mut joined, 0, "");
                }
                BlockKind::Break => {
                    piece(&joined, What::Break);
                    push(&mut joined, 0, "");
                }
                BlockKind::Source(source) => {
                    let mut at = 0;
                    for line in source.split('\n') {
                        for part in cuts(line) {
                            piece(&joined, What::Code);
                            push(&mut joined, at + part.start, &line[part]);
                        }
                        at += line.len() + 1;
                    }
                }
                _ => {
                    let words = block.words().map_or("", StyledText::text);
                    for part in cuts(words) {
                        piece(&joined, What::Words);
                        push(&mut joined, part.start, &words[part]);
                    }
                }
            }
            let way = way_of(block.kind());
            let end = pieces.len() as u32;
            places.push(Stand { parent, first: now, end, list, position, way });
            if block.holds_more() {
                around.push(number);
                open.push(NONE);
            }
        }
        for done in around {
            places[done as usize].end = pieces.len() as u32;
        }
        let mut way = places.iter().find_map(|place| place.way);
        for place in &mut places {
            way = place.way.or(way);
            place.way = way;
        }
        Page {
            text: text.clone(),
            on_link,
            has_boxes: false,
            joined: Rc::new(joined),
            from,
            heights: Heights::new(pieces.len(), LINE),
            pieces,
            places,
            lists,
            format: None,
            sets: HashMap::new(),
            columns: HashMap::new(),
            pictures: HashMap::new(),
            slid: HashMap::new(),
        }
    }

    /// The page with boxes of tasks that can be ticked, or that only show.
    pub(super) fn with_boxes(self, has_boxes: bool) -> Page {
        Page { has_boxes, ..self }
    }

    /// Takes the page to be laid out for `format`. Returns whether that is
    /// another than before, for which every piece is laid out again.
    pub(super) fn format(&mut self, format: Format) -> bool {
        if self.format.as_ref().is_some_and(|before| before.is_same(&format)) {
            return false;
        }
        self.sets.clear();
        self.columns.clear();
        self.format = Some(format);
        self.heights = Heights::of((0..self.pieces.len()).map(|piece| self.guess(piece)), LINE);
        true
    }

    fn kind(&self, block: usize) -> &BlockKind {
        self.text.blocks()[block].kind()
    }

    /// Whether `block` reads from the right. A text without letters reads
    /// as the window does.
    pub(super) fn is_rtl(&self, block: usize) -> bool {
        let way = self.places.get(block).and_then(|place| place.way);
        let way = way.or(self.format.as_ref().map(|format| format.options.direction));
        way == Some(Direction::RightToLeft)
    }

    /// The left edge of what stands in `block`, and how wide it is. Marks and
    /// bars stand at the side where the words beside them begin.
    fn inside(&self, block: u32) -> (f64, f64) {
        let (mut left, mut right) = (0.0, 0.0);
        let mut block = block;
        while block != NONE {
            let place = &self.places[block as usize];
            let start = if self.is_rtl(block as usize) { &mut right } else { &mut left };
            match self.kind(block as usize) {
                BlockKind::Item(..) => *start += indent(self.lists[place.list as usize].greatest),
                BlockKind::Quote(_) => *start += QUOTE,
                BlockKind::Note(..) => {
                    left += PAD;
                    right += PAD;
                }
                _ => {}
            }
            block = place.parent;
        }
        let width = self.format.as_ref().map_or(0.0, |format| format.width);
        // What stands deeper than there is room for stands in no further.
        let spare = (width - NARROWEST).max(0.0);
        let left: f64 = left.min(spare);
        let right = right.min(spare - left);
        (left, width - left - right)
    }

    /// What is free above `piece`, outside of a box that begins with it.
    fn gap(&self, piece: usize) -> f64 {
        if piece == 0 {
            return self.format.as_ref().map_or(0.0, |format| format.above);
        }
        let block = self.pieces[piece].block as usize;
        let place = &self.places[block];
        if place.first as usize != piece || block == 0 {
            return 0.0;
        }
        let (this, last) = (self.kind(block), self.kind(block - 1));
        let has_no_words = |kind: &BlockKind| matches!(kind, BlockKind::Item(_, words) | BlockKind::Quote(words) if words.is_empty());
        if place.parent as usize == block - 1 && has_no_words(last) {
            return 0.0;
        }
        match (last, this) {
            (_, BlockKind::Heading(1, _)) => 26.0,
            (_, BlockKind::Heading(2, _)) => 22.0,
            (_, BlockKind::Heading(..)) => 18.0,
            (BlockKind::Heading(1, _), _) => 12.0,
            (BlockKind::Heading(..), _) => 8.0,
            (BlockKind::Item(..), BlockKind::Item(..)) => 5.0,
            _ => 10.0,
        }
    }

    /// What is free under `piece`, outside of a box that ends with it: the
    /// room under the page.
    fn under(&self, piece: usize) -> f64 {
        let is_end = piece + 1 == self.pieces.len();
        self.format.as_ref().filter(|_| is_end).map_or(0.0, |format| format.under)
    }

    /// The room that the boxes which end with `piece` keep under it: that of
    /// all of them, or of those around `of`.
    fn below(&self, piece: usize, of: Option<usize>) -> f64 {
        let ends = |block: u32| self.places[block as usize].end as usize == piece + 1;
        let mut block = match of {
            Some(of) => self.places[of].parent,
            None => self.pieces[piece].block,
        };
        let mut below = 0.0;
        while block != NONE && ends(block) {
            let kind = self.kind(block as usize);
            if matches!(kind, BlockKind::Note(..) | BlockKind::Code(_) | BlockKind::Source(_)) {
                below += PAD - 1.0;
            }
            block = self.places[block as usize].parent;
        }
        below
    }

    /// How far the first line of `piece` stands under the edge of a box that
    /// begins with it.
    fn pad(&self, piece: usize) -> f64 {
        let of = self.pieces[piece];
        let begins = self.places[of.block as usize].first as usize == piece;
        let is_box = matches!(
            self.kind(of.block as usize),
            BlockKind::Note(..) | BlockKind::Code(_) | BlockKind::Source(_)
        );
        if begins && is_box { PAD - 1.0 } else { 0.0 }
    }

    /// How tall `piece` is likely to be.
    fn guess(&self, piece: usize) -> f64 {
        let of = self.pieces[piece];
        let free = self.gap(piece) + self.under(piece);
        let around = free + self.pad(piece) + self.below(piece, None);
        let bytes = self.joined.leaf(of.leaf as usize).len() as f64;
        let lines = |letter: f64| {
            let (_, width) = self.inside(of.block);
            (bytes * letter / width).ceil().max(1.0)
        };
        around
            + match (of.what, self.kind(of.block as usize)) {
                (What::Code, _) => CODE_LINE,
                (What::Row(_), _) => LINE + 2.0 * CELL.height,
                (What::Picture, _) => {
                    self.pictures.get(&(of.block as usize)).map_or(LINE, |size| size.height)
                }
                (What::Break, _) => 1.0,
                (_, BlockKind::Heading(1, _)) => 26.0 * lines(9.8),
                (_, BlockKind::Note(..)) => {
                    LINE + if bytes > 0.0 { LINE * lines(6.4) } else { 0.0 }
                }
                _ if self.is_only_a_mark(piece) => 0.0,
                _ => LINE * lines(6.4),
            }
    }

    /// Whether `piece` is an item or a quote with no words of its own, whose
    /// mark stands beside what is in it.
    fn is_only_a_mark(&self, piece: usize) -> bool {
        let block = self.pieces[piece].block as usize;
        let place = &self.places[block];
        let has_more = place.end - place.first > 1;
        has_more
            && matches!(
                self.kind(block),
                BlockKind::Item(_, words) | BlockKind::Quote(words) if words.is_empty()
            )
    }

    /// The words that the stretch `leaf` of `piece` is of: those of its block
    /// or of its cell, and none for code.
    pub(super) fn source(&self, piece: usize, leaf: usize) -> Option<&StyledText> {
        let of = self.pieces[piece];
        match (of.what, self.kind(of.block as usize)) {
            (What::Row(row), BlockKind::Table(table)) => {
                table.cell(row as usize, leaf - of.leaf as usize)
            }
            (What::Words, _) => self.text.blocks()[of.block as usize].words(),
            _ => None,
        }
    }

    /// Whether a press on `link` does something: the app takes it, or it
    /// goes to a heading, or it opens outside the app. Any other is words, as
    /// a link that does nothing looks like one that is broken.
    pub(super) fn leads(&self, link: &Link) -> bool {
        self.on_link.as_ref().is_some_and(|make| make(link).is_some())
            || link.anchor().is_some()
            || link.opens().is_some()
    }

    /// The words of the stretch `leaf` of `piece`, with their styles.
    fn words(&self, piece: usize, leaf: usize) -> StyledText {
        let from = self.from(leaf);
        let part = from..from + self.joined.leaf(leaf).len();
        let mut words = self.source(piece, leaf).map_or_default(|words| words.part(part));
        words.keep_links(|link| self.leads(link));
        words
    }

    /// `piece` laid out, now if it was not.
    pub(super) fn set(&mut self, piece: usize) -> Rc<Set> {
        if let Some(set) = self.sets.get(&piece) {
            return set.clone();
        }
        let set = Rc::new(self.lay(piece));
        self.heights.measure(piece, set.height);
        self.sets.insert(piece, set.clone());
        set
    }

    /// `piece` as it was laid out last.
    pub(super) fn laid(&self, piece: usize) -> Option<&Rc<Set>> {
        self.sets.get(&piece)
    }

    fn lay(&mut self, piece: usize) -> Set {
        let Some(mut format) = self.format.clone() else {
            unreachable!("a page is laid out for a format");
        };
        let of = self.pieces[piece];
        let rtl = self.is_rtl(of.block as usize);
        // What DukUI says itself reads as the page does.
        let own_way = format.options.clone();
        if let Some(way) = self.places[of.block as usize].way {
            format.options.direction = way;
        }
        let (gap, pad) = (self.gap(piece), self.pad(piece));
        let mut top = gap + pad;
        let block = of.block as usize;
        let (left, width) = self.inside(of.block);
        let laid = |words: &str, style: &TextStyle, options: &Options, width: Option<f64>| {
            format.shaper.layout(words, style, options, width, format.scale)
        };
        let plain = |laid, at| Words { said: StyledText::new(), laid, at };
        let body = TextStyle::body().on_lines(LINE as f32);
        let first = of.leaf as usize;
        let (mut mark, mut check, mut offer) = (None, None, None);
        let mut words = Vec::new();
        let content = match (of.what, self.kind(block)) {
            (What::Row(row), BlockKind::Table(table)) => {
                let sides: Vec<TextAlign> = table.columns().to_vec();
                let table_rows = table.rows();
                let columns = self.columns(block, width);
                let whole = columns.last().copied().unwrap_or(0.0).max(width);
                let mut tall: f64 = LINE;
                let filled = self.leaves(piece).len();
                for (column, side) in sides.iter().enumerate().take(COLUMNS) {
                    let has_words = column < filled;
                    let cell = if has_words {
                        self.words(piece, first + column)
                    } else {
                        StyledText::new()
                    };
                    let mut options = options_of(&cell, &format.options);
                    // A cell reads its own way, at the side of its column.
                    options.align = *side;
                    if let Some(own) = way_of_words(cell.text())
                        && own != options.direction
                    {
                        options.direction = own;
                        options.align = match side {
                            TextAlign::Start => TextAlign::End,
                            TextAlign::Center => TextAlign::Center,
                            TextAlign::End => TextAlign::Start,
                        };
                    }
                    let style =
                        if row == 0 { body.clone().weight(Weight::Semibold) } else { body.clone() };
                    let (from, to) = (columns[column], columns[column + 1]);
                    let room = (to - from - 2.0 * CELL.width).max(1.0);
                    let shown = laid(cell.text(), &style, &options, Some(room));
                    tall = tall.max(shown.size().height);
                    let from = if rtl { width - to } else { from };
                    debug_assert!(to <= whole + 0.5, "a column ends in its table");
                    let at = Point::new(left + from + CELL.width, top + CELL.height);
                    words.push(Words { said: cell, laid: shown, at });
                }
                // Room for the bar of a table that is wider than its frame.
                let is_last = row as usize + 1 == table_rows;
                let bar = if is_last && whole > width + 0.5 { TRACK } else { 0.0 };
                tall + 2.0 * CELL.height + bar
            }
            (What::Code, _) => {
                let options =
                    Options { direction: Direction::LeftToRight, ..format.options.clone() };
                let text = &self.joined.text()[self.joined.leaf(first)];
                let shown = laid(text, &TextStyle::mono(), &options, None);
                let at = Point::new(left + PAD, top);
                words.push(plain(shown, at));
                CODE_LINE
            }
            (What::Picture, BlockKind::Picture(picture)) => {
                words.push(plain(laid("", &body, &format.options, None), Point::new(left, top)));
                match self.pictures.get(&block) {
                    Some(size) => size.height,
                    None => {
                        let told = match picture.description() {
                            "" => picture.address(),
                            description => description,
                        };
                        let shown = laid(told, &body, &format.options, Some(width - 2.0 * PAD));
                        let under = PAD + shown.size().height;
                        mark = Some(plain(shown, Point::new(left + PAD, top + PAD)));
                        match format.offers.get(&block) {
                            None => under + PAD,
                            Some(said) => {
                                let edge = if said.is_button { AROUND } else { Size::default() };
                                let room = (width - 2.0 * (PAD + edge.width)).max(1.0);
                                let mut shown = laid(&said.words, &body, &own_way, None);
                                if shown.size().width > room {
                                    shown = laid(&said.words, &body, &own_way, Some(room));
                                }
                                let across = shown.size().width + 2.0 * edge.width;
                                let down = shown.size().height + 2.0 * edge.height;
                                let from = if rtl { width - PAD - across } else { PAD };
                                let corner = Point::new(left + from, top + under + BETWEEN);
                                let at = corner + Vector::new(edge.width, edge.height);
                                let button = Rect::new(corner, Size::new(across, down));
                                offer = Some((plain(shown, at), said.is_button.then_some(button)));
                                under + BETWEEN + down + PAD
                            }
                        }
                    }
                }
            }
            (What::Picture | What::Break, _) => {
                let shown = laid("", &body, &format.options, Some(width));
                words.push(plain(shown, Point::new(left, top)));
                if of.what == What::Break { 1.0 } else { LINE }
            }
            (_, kind) => {
                let style = match kind {
                    BlockKind::Heading(level, _) => heading(*level, format.small_headings),
                    _ => body.clone(),
                };
                let begins = self.places[block].first as usize == piece;
                match kind {
                    BlockKind::Item(ListMark::Task(done), _) if begins => {
                        const SIDE: f64 = 13.0;
                        let x = if rtl { left + width + MARK_GAP } else { left - MARK_GAP - SIDE };
                        let place = Point::new(x, top + (LINE - SIDE) / 2.0);
                        check = Some((*done, Rect::new(place, Size::new(SIDE, SIDE))));
                    }
                    BlockKind::Item(sign, _) if begins => {
                        let shown = laid(&sign.sign(), &body, &format.options, None);
                        let x = if rtl {
                            left + width + MARK_GAP
                        } else {
                            left - MARK_GAP - shown.size().width
                        };
                        mark = Some(plain(shown, Point::new(x, top)));
                    }
                    BlockKind::Note(kind, _) if begins => {
                        let name = &format.names[place_of(*kind)];
                        let style = body.clone().weight(Weight::Semibold);
                        let shown = laid(name, &style, &format.options, Some(width));
                        mark = Some(plain(shown, Point::new(left, top)));
                        top += LINE;
                    }
                    _ => {}
                }
                let part = self.words(piece, first);
                let options = options_of(&part, &format.options);
                let shown = laid(part.text(), &style, &options, Some(width));
                let tall = shown.size().height.max(style.line_height().into());
                let is_empty = part.is_empty();
                words.push(Words { said: part, laid: shown, at: Point::new(left, top) });
                let has_name = mark.is_some() && matches!(kind, BlockKind::Note(..));
                match (has_name, is_empty) {
                    _ if self.is_only_a_mark(piece) => 0.0,
                    (true, true) => LINE,
                    (true, false) => LINE + tall,
                    _ => tall,
                }
            }
        };
        let under = self.under(piece);
        let height = gap + pad + content + self.below(piece, None) + under;
        Set { gap, under, height, words, mark, check, offer }
    }

    /// Where the columns of the table `block` stand in `width`: each as wide
    /// as its words where all fit, and else the wide ones narrower.
    fn columns(&mut self, block: usize, width: f64) -> Columns {
        if let Some(columns) = self.columns.get(&block) {
            return columns.clone();
        }
        let format = self.format.clone();
        let BlockKind::Table(table) = self.kind(block) else { return Rc::new([0.0]) };
        let count = table.columns().len().min(COLUMNS);
        let mut widths = vec![0.0_f64; count];
        let rows = table.rows().min(MEASURED.div_ceil(count.max(1)));
        for (row, column) in (0..rows).flat_map(|row| (0..count).map(move |column| (row, column))) {
            let (Some(words), Some(format)) = (table.cell(row, column), &format) else { continue };
            let words = words.part(0..words.text().floor_char_boundary(1024));
            let options = options_of(&words, &format.options);
            let weight = if row == 0 { Weight::Semibold } else { Weight::Regular };
            let style = TextStyle::body().weight(weight);
            let laid = format.shaper.layout(words.text(), &style, &options, None, format.scale);
            widths[column] = widths[column].max(laid.size().width.ceil() + 1.0);
        }
        widths.iter_mut().for_each(|wide| *wide = wide.min(WIDEST) + 2.0 * CELL.width);
        let mut natural = widths.clone();
        natural.sort_by(f64::total_cmp);
        if natural.iter().sum::<f64>() > width {
            // The narrow columns keep their words, and the others share what
            // is left.
            let mut left = width;
            let mut share = LEAST;
            for (at, wide) in natural.iter().enumerate() {
                share = left / (count - at) as f64;
                if *wide > share {
                    break;
                }
                left -= wide;
            }
            widths.iter_mut().for_each(|wide| *wide = wide.min(share.max(LEAST)));
        }
        let mut at = 0.0;
        let columns = std::iter::once(0.0).chain(widths.iter().map(|wide| {
            at += wide;
            at
        }));
        let columns: Columns = columns.collect();
        self.columns.insert(block, columns.clone());
        columns
    }

    /// The boxes and bars behind the pieces `shown`, the outermost first.
    pub(super) fn frames(&mut self, shown: Range<usize>) -> Vec<Frame> {
        let mut found: Vec<usize> = Vec::new();
        for piece in shown {
            let mut block = self.pieces[piece].block;
            while block != NONE && !found.contains(&(block as usize)) {
                found.push(block as usize);
                block = self.places[block as usize].parent;
            }
        }
        found.sort_unstable();
        let has_frame = |block: &usize| {
            matches!(
                self.kind(*block),
                BlockKind::Quote(_)
                    | BlockKind::Note(..)
                    | BlockKind::Code(_)
                    | BlockKind::Source(_)
                    | BlockKind::Table(_)
                    | BlockKind::Picture(_)
                    | BlockKind::Break
            )
        };
        found.into_iter().filter(has_frame).map(|block| self.frame(block)).collect()
    }

    /// Where the box or the bar of `block` stands.
    pub(super) fn frame(&self, block: usize) -> Frame {
        let place = &self.places[block];
        let (first, last) = (place.first as usize, place.end as usize - 1);
        let (left, wide) = self.inside(place.parent);
        let top = self.heights.top(first) + self.gap(first);
        let free = self.below(last, Some(block)) + self.under(last);
        let bottom = self.heights.top(last) + self.heights.height(last) - free;
        let rect = Rect::new(Point::new(left, top), Size::new(wide, (bottom - top).max(0.0)));
        Frame { block, rect }
    }

    /// How wide the content of `block` is, that scrolls sideways in its
    /// frame, as far as it is laid out.
    pub(super) fn wide(&self, block: usize) -> f64 {
        if let Some(columns) = self.columns.get(&block) {
            return columns.last().copied().unwrap_or(0.0);
        }
        let place = &self.places[block];
        // Only what was laid out is looked at, which is what is near the
        // view, however long the code is.
        let within = place.first as usize..place.end as usize;
        let sets = self.sets.iter().filter(|(piece, _)| within.contains(piece));
        let widths = sets.flat_map(|(_, set)| &set.words).map(|words| words.laid.size().width);
        widths.fold(0.0, f64::max) + 2.0 * PAD
    }

    /// How far `block` is scrolled sideways.
    pub(super) fn slid(&self, block: usize) -> f64 {
        self.slid.get(&block).copied().unwrap_or(0.0)
    }

    /// Scrolls `block` sideways by `by`, as far as it goes. Returns whether
    /// it moved.
    pub(super) fn slide(&mut self, block: usize, by: f64) -> bool {
        let limit = (self.wide(block) - self.frame(block).rect.width()).max(0.0);
        let (before, is_code) = (self.slid(block), !self.columns.contains_key(&block));
        let rtl = self.is_rtl(block) && !is_code;
        let to =
            if rtl { (before + by).clamp(-limit, 0.0) } else { (before + by).clamp(0.0, limit) };
        self.slid.insert(block, to);
        to != before
    }

    /// Whether `block` is wider than its frame, so that it scrolls.
    pub(super) fn slides(&self, block: usize) -> bool {
        matches!(self.kind(block), BlockKind::Code(_) | BlockKind::Source(_) | BlockKind::Table(_))
            && self.wide(block) > self.frame(block).rect.width() + 0.5
    }

    /// The bar under the content of `block` that scrolls it sideways, its
    /// track on the page, and the way it runs. None for one that is all
    /// there.
    pub(super) fn wide_bar(&self, block: usize) -> Option<(Bar, Rect, Direction)> {
        if !self.slides(block) {
            return None;
        }
        let frame = self.frame(block).rect.inset(1.0);
        let content = self.wide(block);
        let bar = Bar {
            length: frame.width(),
            content,
            offset: self.slid(block).abs(),
            limit: (content - frame.width()).max(1.0),
            touchpad: false,
            down: false,
            across_track: 0.0,
        };
        let is_table = matches!(self.kind(block), BlockKind::Table(_));
        let way = if is_table && self.is_rtl(block) {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        };
        Some((bar, bar.track(frame, Direction::LeftToRight), way))
    }

    /// Scrolls `block` sideways by no more than it takes to have what goes
    /// from `left` to `right` on the page in its frame.
    pub(super) fn slide_to(&mut self, block: usize, left: f64, right: f64) -> bool {
        if !self.slides(block) {
            return false;
        }
        let frame = self.frame(block).rect;
        let (over, under) = (left - frame.left() - PAD, right - frame.right() + PAD);
        let by = if over < 0.0 { over } else { under.clamp(0.0, over) };
        by != 0.0 && self.slide(block, by)
    }

    /// How tall the page is, as far as is known.
    pub(super) fn height(&self) -> f64 {
        self.heights.total()
    }

    /// Where `piece` begins.
    pub(super) fn top(&self, piece: usize) -> f64 {
        self.heights.top(piece)
    }

    /// How tall `piece` is, as far as is known.
    pub(super) fn tall(&self, piece: usize) -> f64 {
        self.heights.height(piece)
    }

    /// The piece at `y`, the nearest above the page or under it.
    pub(super) fn at(&self, y: f64) -> usize {
        self.heights.at(y.max(0.0)).min(self.pieces.len().saturating_sub(1))
    }

    /// Whether `piece` is the last of its block's own.
    pub(super) fn is_last(&self, piece: usize) -> bool {
        let next = self.pieces.get(piece + 1);
        next.is_none_or(|next| next.block != self.pieces[piece].block)
    }

    /// The piece that has the stretch `leaf`.
    pub(super) fn piece_of(&self, leaf: usize) -> usize {
        self.pieces.partition_point(|piece| piece.leaf as usize <= leaf).saturating_sub(1)
    }

    /// The stretches of `piece`: one for each part of its words, and for each
    /// cell of a row up to the last that has words.
    pub(super) fn leaves(&self, piece: usize) -> Range<usize> {
        let end =
            self.pieces.get(piece + 1).map_or(self.joined.starts.len(), |it| it.leaf as usize);
        self.pieces[piece].leaf as usize..end
    }

    /// Which item of its list `block` is, from 1, and how many there are.
    pub(super) fn position(&self, block: usize) -> (usize, usize) {
        let place = &self.places[block];
        let items = self.lists.get(place.list as usize).map_or(0, |list| list.items);
        (place.position as usize, items as usize)
    }

    /// Which list of the page the item `block` is in.
    pub(super) fn list_of(&self, block: usize) -> u64 {
        self.places[block].list.into()
    }

    /// How many lists the item `block` stands in, with its own.
    pub(super) fn list_level(&self, block: usize) -> usize {
        let (mut level, mut block) = (0, block as u32);
        while block != NONE {
            level += usize::from(matches!(self.kind(block as usize), BlockKind::Item(..)));
            block = self.places[block as usize].parent;
        }
        level
    }

    /// The first piece of `block`.
    pub(super) fn first_of(&self, block: usize) -> Option<usize> {
        self.places.get(block).map(|place| place.first as usize)
    }

    /// Takes how large the pictures are that show.
    pub(super) fn show_pictures(&mut self, sizes: HashMap<usize, Size>) {
        if sizes == self.pictures {
            return;
        }
        let before = std::mem::replace(&mut self.pictures, sizes);
        let blocks = before.keys().chain(self.pictures.keys()).copied().collect::<Vec<_>>();
        for block in blocks {
            let piece = self.places[block].first as usize;
            self.sets.remove(&piece);
            let guessed = self.guess(piece);
            self.heights.measure(piece, guessed);
        }
    }

    /// How large the picture `block` is, where it shows and not its
    /// description.
    pub(super) fn picture(&self, block: usize) -> Option<Size> {
        self.pictures.get(&block).copied()
    }

    /// The left edge of `block`, and how wide it is.
    pub(super) fn room_of(&self, block: usize) -> (f64, f64) {
        self.inside(self.places[block].parent)
    }

    /// The stretches of `block` itself, without those of the blocks in it.
    pub(super) fn own(&self, block: usize) -> Range<usize> {
        let first = self.places[block].first as usize;
        let next = self.places.get(block + 1).map_or(self.pieces.len(), |it| it.first as usize);
        self.pieces[first].leaf as usize..self.leaves(next - 1).end
    }

    /// The stretch that has `place`, and the bytes of it there. A place that
    /// goes over the end of a stretch ends with it.
    pub(super) fn place(&self, place: &FoundPlace) -> Option<(usize, Range<usize>)> {
        let own = (place.block < self.places.len()).then(|| self.own(place.block))?;
        let leaf = if let BlockKind::Table(table) = self.kind(place.block) {
            let (row, column) =
                (place.cell / table.columns().len(), place.cell % table.columns().len());
            // Columns past the last that shows are not laid out.
            self.leaves(self.first_of(place.block)? + row).nth(column)?
        } else {
            let from = &self.from[own.clone()];
            own.start + from.partition_point(|from| *from as usize <= place.range.start).max(1) - 1
        };
        let from = self.from[leaf] as usize;
        let len = self.joined.leaf(leaf).len();
        let within = |at: usize| at.saturating_sub(from).min(len);
        Some((leaf, within(place.range.start)..within(place.range.end)))
    }

    /// Where the stretch `leaf` begins in the words of its block, its code or
    /// its cell.
    pub(super) fn from(&self, leaf: usize) -> usize {
        self.from[leaf] as usize
    }

    /// The bytes of the code `block` that the pieces `shown` have.
    pub(super) fn code_in(&self, block: usize, shown: &Range<usize>) -> Range<usize> {
        let place = &self.places[block];
        let first = (place.first as usize).max(shown.start);
        let last = (place.end as usize).min(shown.end).max(first + 1) - 1;
        let (start, end) = (self.pieces[first].leaf as usize, self.pieces[last].leaf as usize);
        self.from(start)..self.from(end) + self.joined.leaf(end).len()
    }

    /// Lets go of what is laid out away from the pieces `near`.
    pub(super) fn keep(&mut self, near: &Range<usize>) {
        self.sets.retain(|piece, _| near.contains(piece));
    }

    fn lines(&mut self, leaf: usize) -> Lines {
        let piece = self.piece_of(leaf);
        let set = self.set(piece);
        let block = self.pieces[piece].block as usize;
        let words = &set.words[leaf - self.pieces[piece].leaf as usize];
        let top = self.heights.top(piece) + words.at.y;
        let mut lines = Lines::whole(self.joined.leaf(leaf), words.laid.clone(), leaf, top);
        lines.at.x = words.at.x - self.slid(block);
        lines
    }

    /// The stretch of `piece` that is nearest to `x`.
    fn nearest(&mut self, piece: usize, x: f64) -> Lines {
        let set = self.set(piece);
        let x = x + self.slid(self.pieces[piece].block as usize);
        let away = |words: &Words| {
            let (left, right) = (words.at.x, words.at.x + words.laid.size().width);
            (left - x).max(x - right).max(0.0)
        };
        // A cell without words behind the last that has some has no stretch.
        let leaves = self.leaves(piece);
        let nearest = leaves.zip(&set.words).min_by(|a, b| away(a.1).total_cmp(&away(b.1)));
        self.lines(nearest.map_or(self.pieces[piece].leaf as usize, |(leaf, _)| leaf))
    }
}

/// The place of the name of a note of `kind` in [`Format::names`].
pub(super) fn place_of(kind: NoteKind) -> usize {
    match kind {
        NoteKind::Note => 0,
        NoteKind::Tip => 1,
        NoteKind::Important => 2,
        NoteKind::Warning => 3,
        NoteKind::Caution => 4,
    }
}

impl Layouts for Page {
    fn block(&mut self, offset: usize, _ending: bool) -> Lines {
        self.lines(self.joined.leaf_of(offset))
    }

    fn block_at(&mut self, at: Point) -> Lines {
        let piece = self.at(at.y);
        self.nearest(piece, at.x)
    }

    fn beside(&mut self, block: &Lines, down: bool, across: f64) -> Option<Lines> {
        let piece = self.piece_of(block.paragraph);
        let next = if down { piece + 1 } else { piece.checked_sub(1)? };
        (next < self.pieces.len()).then(|| self.nearest(next, across))
    }

    fn after(&mut self, block: &Lines) -> Option<Lines> {
        let next = block.paragraph + 1;
        (next < self.joined.starts.len()).then(|| self.lines(next))
    }

    fn before(&mut self, block: &Lines) -> Option<Lines> {
        block.paragraph.checked_sub(1).map(|before| self.lines(before))
    }

    fn band(&mut self, down: Range<f64>, _across: Range<f64>) -> Vec<Lines> {
        let pieces = self.at(down.start)..self.at(down.end) + 1;
        let leaves = pieces.flat_map(|piece| self.leaves(piece)).collect::<Vec<_>>();
        leaves.into_iter().map(|leaf| self.lines(leaf)).collect()
    }
}
