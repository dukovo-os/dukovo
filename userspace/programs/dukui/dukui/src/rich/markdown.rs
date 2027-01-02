// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Markdown read into blocks: CommonMark with GitHub's tables, tasks,
//! struck words and notes.
//!
//! `pulldown-cmark` tells what the source has as a row of events, with no
//! call inside a call, so a source of any depth takes no stack. What it
//! tells of HTML stays as the text it is, but for the few tags that name a
//! style of [`SpanStyle`] and nothing else (`<kbd>`, `<u>`, `<br>` and the
//! like, without attributes): `write` needs them for what Markdown has no
//! sign for.

mod bounds;

use std::ops::Range;
use std::sync::Arc;

use dukui_text::TextAlign;
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, LinkType, Options, Parser, Tag, TagEnd,
};

use super::words::{Link, SpanStyle, StyledText, TextColor, cleaned_code};
use super::{
    Block, BlockId, BlockKind, Code, DEEPEST, HIGHEST_NUMBER, ListMark, NoteKind, Picture,
    RichText, Table, settle,
};
use crate::document::{Edit, EditKind, TextDocument, breaks};

/// Ties the blocks of a [`RichText`] to the lines of the Markdown they came
/// from, so that a page scrolls with its editor
/// ([`scrolls_with`](crate::RichTextView::scrolls_with)) and a box that is
/// ticked in the page changes the Markdown. A copy shares its memory.
///
/// ```
/// use dukui::rich::RichText;
///
/// let (page, lines) = RichText::from_markdown_mapped("# Trash\n\nA file\nstays here.\n");
/// let words = lines.block_at_line(3).unwrap();
/// assert_eq!(page.block(words).unwrap().words().unwrap().text(), "A file stays here.");
/// assert_eq!(lines.lines_of(words), 2..4);
/// ```
///
/// Lines count from 0.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceMap {
    /// The lines of each block, whose starts are in order.
    lines: Arc<[Range<u32>]>,
    /// The signs in the boxes of the tasks, in order.
    boxes: Arc<[Sign]>,
}

/// The sign in the box of a task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sign {
    block: usize,
    line: u32,
    /// How many bytes after the line's start it is.
    along: usize,
}

impl SourceMap {
    /// The block that `line` is in, or the one before it when it is in
    /// none. Above the first block it is the first.
    #[must_use]
    pub fn block_at_line(&self, line: u32) -> Option<BlockId> {
        let after = self.lines.partition_point(|lines| lines.start <= line);
        (!self.lines.is_empty()).then(|| BlockId::at(after.saturating_sub(1)))
    }

    /// The lines that `block` came from: for an item, a quote or a note,
    /// those of its first words. No lines for a block of another text.
    #[must_use]
    pub fn lines_of(&self, block: BlockId) -> Range<u32> {
        self.lines.get(block.place()).cloned().unwrap_or_default()
    }

    /// The edit of `source`, the Markdown that the text was read from, that
    /// ticks the box of the task `block`, or takes the tick away. None for a
    /// block that is no task, and where the source has no box by now.
    ///
    /// ```
    /// use dukui::TextDocument;
    /// use dukui::rich::RichText;
    ///
    /// let mut source = TextDocument::from("- [x] Tent\n- [ ] Stove\n");
    /// let (page, lines) = RichText::from_markdown_mapped(&source.to_string());
    /// let stove = page.id(1).unwrap();
    /// source.apply(lines.tick(stove, true, &source).unwrap()).unwrap();
    /// assert_eq!(source.to_string(), "- [x] Tent\n- [x] Stove\n");
    /// ```
    #[must_use]
    pub fn tick(&self, block: BlockId, ticked: bool, source: &TextDocument) -> Option<Edit> {
        let at = self.boxes.binary_search_by_key(&block.place(), |sign| sign.block).ok()?;
        let Sign { line, along, .. } = self.boxes[at];
        let words = source.line(line as usize)?;
        let around = words.get(along.checked_sub(1)?..along + 2)?;
        if !matches!(around, "[ ]" | "[x]" | "[X]" | "[\t]") {
            return None;
        }
        let at = source.line_start(line as usize) + along;
        let sign = if ticked { "x" } else { " " };
        Some(Edit::new(vec![(at..at + 1, sign.to_owned())], EditKind::Replace, true))
    }

    /// The blocks that `line` is in, or the ones above it. A fraction is a
    /// part of a line. None above the first block.
    pub(crate) fn around(&self, line: f64) -> Option<Around> {
        let after = self.lines.partition_point(|lines| f64::from(lines.start) <= line);
        let start = self.lines.get(after.checked_sub(1)?)?.start;
        let block = self.lines.partition_point(|lines| lines.start < start);
        let next = self.lines.get(after).map(|lines| (after, lines.start));
        Some(Around { block, start, next })
    }

    /// The line that `block` begins with.
    pub(crate) fn start_of(&self, block: usize) -> Option<u32> {
        self.lines.get(block).map(|lines| lines.start)
    }
}

/// The blocks that begin with one line of a source, and what comes after
/// them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Around {
    /// The first of them.
    pub(crate) block: usize,
    /// The line they begin with.
    pub(crate) start: u32,
    /// The first block that begins with a later line, and that line.
    pub(crate) next: Option<(usize, u32)>,
}

impl RichText {
    /// Reads Markdown: CommonMark, with tables, tasks, struck words and
    /// notes (`> [!NOTE]`) as GitHub writes them.
    ///
    /// It never fails. HTML in it stays as its text and never runs. Reading
    /// takes time in proportion to the source: read a long one in a task,
    /// never in `run`.
    #[must_use]
    pub fn from_markdown(source: &str) -> RichText {
        let source = bounds::tamed(source);
        RichText::settled(read(&source).0.into_iter().map(|(block, _)| block).collect())
    }

    /// Reads Markdown as [`from_markdown`](Self::from_markdown) does, and
    /// gives the lines that each block came from.
    #[must_use]
    pub fn from_markdown_mapped(source: &str) -> (RichText, SourceMap) {
        let source = bounds::tamed(source);
        // The lines are a document's, of which Markdown's may have several.
        let starts = breaks::starts(&source);
        let line = |byte: usize| starts.partition_point(|start| *start <= byte);
        let number = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
        let (blocks, signs) = read(&source);
        let (blocks, lines): (Vec<_>, Vec<_>) = blocks
            .into_iter()
            .map(|(block, from)| {
                // A block ends before the line end that its bytes may have.
                let last = from.end.saturating_sub(1).max(from.start);
                (block, number(line(from.start))..number(line(last)) + 1)
            })
            .unzip();
        let tasks = blocks.iter().enumerate().filter(|(_, block)| block.is_task());
        let boxes = tasks.zip(signs).map(|((block, _), sign)| {
            let line = line(sign);
            let start = line.checked_sub(1).map_or(0, |before| starts[before]);
            Sign { block, line: number(line), along: sign - start }
        });
        let boxes = boxes.collect();
        (RichText::settled(blocks), SourceMap { lines: lines.into(), boxes })
    }
}

/// The blocks of `source`, each with its bytes, and the places of the signs in
/// the boxes of its tasks.
fn read(source: &str) -> (Vec<(Block, Range<usize>)>, Vec<usize>) {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM;
    let mut reader = Reader::default();
    let front = front(source);
    if front > 0 {
        let lines = source[..front].trim_end();
        reader.push(BlockKind::Source(cleaned_code(lines.to_owned())), 0..lines.len());
    }
    for (event, from) in Parser::new_ext(&source[front..], options).into_offset_iter() {
        reader.take(event, from.start + front..from.end + front);
    }
    reader.end_words();
    (settle(reader.blocks), reader.signs)
}

/// How many bytes the lines about the text take, which some programs put
/// above it between two lines of `---`. They are shown as they stand.
///
/// The parser would take any line of `---` for their start, though it is a
/// break where text comes before it or a blank line behind.
fn front(source: &str) -> usize {
    let Some(rest) = source.strip_prefix("---\n") else { return 0 };
    if rest.lines().next().is_none_or(|line| line.trim().is_empty()) {
        return 0;
    }
    let mut at = source.len() - rest.len();
    for line in rest.split_inclusive('\n') {
        at += line.len();
        if line.trim_end() == "---" {
            return at;
        }
    }
    0
}

/// Gathers blocks from the events of a source.
#[derive(Default)]
struct Reader {
    blocks: Vec<(Block, Range<usize>)>,
    /// Where the signs are in the boxes of the tasks.
    signs: Vec<usize>,
    /// How many items, quotes and notes are open.
    depth: usize,
    /// The next number of each open list, for those that have numbers.
    lists: Vec<Option<u64>>,
    /// The level of the heading whose words come.
    heading: Option<u8>,
    words: Words,
    /// The code or the source whose text comes.
    raw: Option<String>,
    /// What stands beside the fence of the code.
    info: String,
    table: Option<(Vec<TextAlign>, Vec<Vec<StyledText>>)>,
    /// The pictures that are open in one another, of which the outermost
    /// shows: its address, its title, and its description so far.
    pictures: usize,
    picture: (String, String, String),
}

impl Reader {
    fn take(&mut self, event: Event<'_>, from: Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, from),
            Event::End(tag) => self.end(tag, from),
            Event::Text(text) => self.text(&text, from),
            Event::Code(text) if self.pictures == 0 => {
                self.words.add(&text, from, |style| style.code = true);
            }
            Event::Code(text) => self.picture.2.push_str(&text),
            Event::Html(text) => self.text(&text, from),
            Event::InlineHtml(tag) if self.pictures == 0 => self.words.tag(&tag, from),
            Event::SoftBreak => self.text(" ", from),
            Event::HardBreak => self.text("\n", from),
            Event::Rule => self.push(BlockKind::Break, from),
            Event::TaskListMarker(done) => {
                if let Some((Block { kind: BlockKind::Item(mark, _), .. }, _)) =
                    self.blocks.last_mut()
                {
                    *mark = ListMark::Task(done);
                    self.signs.push(from.start + 1);
                }
            }
            // The parser is not asked to look for the others.
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>, from: Range<usize>) {
        match tag {
            Tag::Emphasis => self.words.emphasis += 1,
            Tag::Strong => self.words.strong += 1,
            Tag::Strikethrough => self.words.struck += 1,
            Tag::Link { link_type, dest_url, title, .. } => {
                let address = match link_type {
                    LinkType::Email => format!("mailto:{dest_url}"),
                    _ => dest_url.into_string(),
                };
                self.words.link = Some(Link::to(&address).titled(Some(title.into_string())));
            }
            Tag::Image { dest_url, title, .. } => {
                if self.pictures == 0 {
                    self.picture = (dest_url.into_string(), title.into_string(), String::new());
                }
                self.pictures += 1;
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some((_, rows)) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::TableCell => {}
            _ => {
                self.end_words();
                self.start_block(tag, from);
            }
        }
    }

    fn start_block(&mut self, tag: Tag<'_>, from: Range<usize>) {
        let head = from.start..from.start;
        match tag {
            Tag::Heading { level, .. } => self.heading = Some(level as u8),
            Tag::BlockQuote(kind) => {
                // Quotes past the deepest have nothing of their own to show.
                if self.depth < DEEPEST.into() {
                    let words = StyledText::new();
                    let quote = |kind| BlockKind::Note(kind, StyledText::new());
                    self.push(note(kind).map_or(BlockKind::Quote(words), quote), head);
                }
                self.depth += 1;
            }
            Tag::List(first) => self.lists.push(first),
            Tag::Item => {
                let mark = match self.lists.last_mut() {
                    Some(Some(next)) => {
                        let number = u32::try_from(*next).unwrap_or(HIGHEST_NUMBER);
                        *next = next.saturating_add(1);
                        ListMark::Number(number)
                    }
                    _ => ListMark::Bullet,
                };
                self.push(BlockKind::Item(mark, StyledText::new()), head);
                self.depth += 1;
            }
            Tag::CodeBlock(_) | Tag::HtmlBlock => {
                self.raw = Some(String::new());
                if let Tag::CodeBlock(CodeBlockKind::Fenced(info)) = tag {
                    self.info = info.into_string();
                }
            }
            Tag::Table(columns) => {
                let columns = columns.into_iter().map(|side| match side {
                    Alignment::None | Alignment::Left => TextAlign::Start,
                    Alignment::Center => TextAlign::Center,
                    Alignment::Right => TextAlign::End,
                });
                self.table = Some((columns.collect(), Vec::new()));
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd, from: Range<usize>) {
        match tag {
            TagEnd::Emphasis => self.words.emphasis = self.words.emphasis.saturating_sub(1),
            TagEnd::Strong => self.words.strong = self.words.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.words.struck = self.words.struck.saturating_sub(1),
            TagEnd::Link => self.words.link = None,
            TagEnd::Image => self.end_picture(from),
            TagEnd::TableCell => {
                let cell = self.words.finish().0;
                if let Some((_, rows)) = &mut self.table
                    && let Some(row) = rows.last_mut()
                {
                    row.push(cell);
                }
            }
            TagEnd::Table => {
                if let Some((columns, rows)) = self.table.take() {
                    self.push(BlockKind::Table(Table::of(columns, rows)), from);
                }
            }
            TagEnd::Heading(_) => {
                let (words, _) = self.words.finish();
                let level = self.heading.take().unwrap_or(1);
                self.push(BlockKind::Heading(level, words), from);
            }
            TagEnd::BlockQuote(_) | TagEnd::Item => {
                self.end_words();
                self.depth = self.depth.saturating_sub(1);
            }
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::CodeBlock => {
                let mut text = self.raw.take().unwrap_or_default();
                if text.ends_with('\n') {
                    text.pop();
                }
                let info = std::mem::take(&mut self.info);
                self.push(BlockKind::Code(Code::new(info, text)), from);
            }
            TagEnd::HtmlBlock => {
                let text = self.raw.take().unwrap_or_default();
                let text = text.trim_start_matches(' ').trim_end().to_owned();
                self.push(BlockKind::Source(cleaned_code(text)), from);
            }
            TagEnd::Paragraph => self.end_words(),
            _ => {}
        }
    }

    fn text(&mut self, text: &str, from: Range<usize>) {
        if self.pictures > 0 {
            self.picture.2.push_str(text);
        } else if let Some(raw) = &mut self.raw {
            raw.push_str(text);
        } else {
            self.words.add(text, from, |_| {});
        }
    }

    /// A picture stands on lines of its own: the words before it end there.
    /// A heading and a cell have no room for one, and say what it shows.
    fn end_picture(&mut self, from: Range<usize>) {
        self.pictures = self.pictures.saturating_sub(1);
        if self.pictures > 0 {
            return;
        }
        let (address, title, description) = std::mem::take(&mut self.picture);
        if self.heading.is_some() || self.table.is_some() {
            self.words.add(&description, from, |_| {});
            return;
        }
        let mut picture = Picture::new(address, description).titled(Some(title));
        if let Some(link) = &self.words.link {
            picture = picture.linked(link.as_str());
        }
        self.end_words();
        self.push(BlockKind::Picture(picture), from);
    }

    /// Ends the words that came since the last block.
    fn end_words(&mut self) {
        let (words, from) = self.words.finish();
        if !words.is_empty() {
            self.push(BlockKind::Paragraph(words), from);
        }
    }

    fn push(&mut self, kind: BlockKind, from: Range<usize>) {
        self.blocks.push((Block::new(self.depth, kind), from));
    }
}

fn note(kind: Option<BlockQuoteKind>) -> Option<NoteKind> {
    Some(match kind? {
        BlockQuoteKind::Note => NoteKind::Note,
        BlockQuoteKind::Tip => NoteKind::Tip,
        BlockQuoteKind::Important => NoteKind::Important,
        BlockQuoteKind::Warning => NoteKind::Warning,
        BlockQuoteKind::Caution => NoteKind::Caution,
    })
}

/// The words of a block as they come, with what is open around them.
#[derive(Default)]
struct Words {
    text: String,
    pieces: Vec<Piece>,
    from: Option<Range<usize>>,
    emphasis: usize,
    strong: usize,
    struck: usize,
    link: Option<Link>,
    /// The tags of HTML that are open, each with the piece that is its text
    /// until the one that closes it comes. There is one of a kind at most,
    /// so that a source of nothing but tags is read in one go.
    tags: Vec<(Styled, usize)>,
}

struct Piece {
    range: Range<usize>,
    style: SpanStyle,
}

/// What a tag of HTML does to the words in it, for those that name a style.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Styled {
    Strong,
    Emphasis,
    Struck,
    Underlined,
    Code,
    Key,
    Color(TextColor),
}

impl Styled {
    /// The style that the tag `name` names, `color` being for a `span`.
    fn named(name: &str) -> Option<Styled> {
        Some(match name {
            "b" | "strong" => Styled::Strong,
            "i" | "em" => Styled::Emphasis,
            "s" | "del" => Styled::Struck,
            "u" | "ins" => Styled::Underlined,
            "code" => Styled::Code,
            "kbd" => Styled::Key,
            _ => {
                let color = name.strip_prefix("span class=\"")?.strip_suffix('"')?;
                Styled::Color(TextColor::named(color)?)
            }
        })
    }

    /// Whether `closing`, the name in a tag that closes one, closes this.
    fn closes(self, closing: &str) -> bool {
        match self {
            Styled::Color(_) => closing == "span",
            _ => Styled::named(closing) == Some(self),
        }
    }

    fn set(self, style: &mut SpanStyle) {
        match self {
            Styled::Strong => style.strong = true,
            Styled::Emphasis => style.emphasis = true,
            Styled::Struck => style.struck = true,
            Styled::Underlined => style.underlined = true,
            Styled::Code => style.code = true,
            Styled::Key => style.key = true,
            Styled::Color(color) => style.color = Some(color),
        }
    }
}

impl Words {
    fn add(&mut self, text: &str, from: Range<usize>, more: impl FnOnce(&mut SpanStyle)) {
        let start = self.text.len();
        self.text.push_str(text);
        self.from = Some(self.from.take().map_or(from.clone(), |old| old.start..from.end));
        let mut style = SpanStyle {
            strong: self.strong > 0,
            emphasis: self.emphasis > 0,
            struck: self.struck > 0,
            link: self.link.clone(),
            ..SpanStyle::default()
        };
        more(&mut style);
        self.pieces.push(Piece { range: start..self.text.len(), style });
    }

    /// Takes a tag of HTML: one that ends a style gives it to the words
    /// since the one that began it, and every other is its own text.
    fn tag(&mut self, tag: &str, from: Range<usize>) {
        let inside = tag.strip_prefix('<').and_then(|tag| tag.strip_suffix('>'));
        let name = inside.unwrap_or_default();
        if matches!(name, "br" | "br/" | "br /") {
            return self.add("\n", from, |_| {});
        }
        if let Some(closing) = name.strip_prefix('/')
            && let Some(at) = self.tags.iter().rposition(|(open, _)| open.closes(closing))
        {
            let (open, first) = self.tags.remove(at);
            self.pieces[first].range.end = self.pieces[first].range.start;
            for piece in &mut self.pieces[first + 1..] {
                open.set(&mut piece.style);
            }
            return;
        }
        let same = |open: Styled| {
            let color = matches!(open, Styled::Color(_));
            move |other: &(Styled, usize)| {
                other.0 == open || color && matches!(other.0, Styled::Color(_))
            }
        };
        let names_a_style = name.strip_prefix('/').unwrap_or(name);
        let open = Styled::named(name);
        if let Some(open) = open.filter(|open| !self.tags.iter().any(same(*open))) {
            self.tags.push((open, self.pieces.len()));
        }
        // One that has no other to go with is words, and no tag to anyone.
        let is_words = Styled::named(names_a_style).is_some() || names_a_style == "span";
        self.add(tag, from, |style| style.source = !is_words);
    }

    /// The words so far and their bytes in the source, and begins others.
    fn finish(&mut self) -> (StyledText, Range<usize>) {
        let mut words = StyledText::new();
        for Piece { range, style } in self.pieces.drain(..) {
            words.push(&self.text[range], style);
        }
        self.text.clear();
        self.tags.clear();
        (words, self.from.take().unwrap_or_default())
    }
}
