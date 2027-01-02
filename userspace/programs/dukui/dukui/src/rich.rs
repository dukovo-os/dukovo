// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text with its form (section 14.8 of the design): headings, lists,
//! quotes, tables, pictures and code, as a help page, a description in the
//! Store or an assistant's answer has them.
//!
//! A [`RichText`] is a value: a list of [`Block`]s, each with its words, a
//! [`StyledText`]. It comes from Markdown ([`RichText::from_markdown`]), from
//! code ([`RichText::builder`]) or from JSON, as a command's argument does,
//! and [`rich_text`](crate::rich_text) shows it:
//!
//! ```
//! use dukui::rich::RichText;
//!
//! let page = RichText::from_markdown("# Trash\n\nA file stays here for **30 days**.");
//! assert_eq!(page.outline()[0].anchor(), "trash");
//! assert_eq!(page.to_plain(), "Trash\n\nA file stays here for 30 days.");
//! ```
//!
//! Every way in goes through `settle`, which gives each text one form
//! alone, so that two texts that read the same are equal and Markdown goes
//! out and back in unchanged. When a text loses something on the way, look
//! there first, and then at what `markdown` reads and `write` writes.
//! `rich/tests/there_and_back.rs` holds them to each other with texts made
//! at random, and the fuzz target `rich-text` with what no one would write.

mod basic;
mod builder;
mod find;
mod html;
mod json;
mod markdown;
mod outline;
mod plain;
mod words;
mod write;

#[cfg(test)]
mod tests;

use std::fmt;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use dukui_text::TextAlign;

pub use self::builder::Builder;
pub use self::find::Find;
pub(crate) use self::find::Place as FoundPlace;
pub use self::markdown::SourceMap;
pub use self::outline::Heading;
pub(crate) use self::words::decoded;
pub use self::words::{Link, Span, SpanStyle, StyledText, TextColor};

use self::json::BlockForm;
use self::words::{cleaned, cleaned_code};

/// How deep blocks stand in one another at the most. A page has no room to
/// show more, and a text from outside cannot ask for it.
pub(crate) const DEEPEST: u8 = 16;

/// The highest number an item of a list can have, which is the highest that
/// Markdown writes.
const HIGHEST_NUMBER: u32 = 999_999_999;

/// Text with its form: blocks of words, each with its kind.
///
/// It is cheap to clone, and two are equal when they read the same. An app
/// keeps it in its state, gives it in a command, and shows it with
/// [`rich_text`](crate::rich_text).
#[derive(Clone, Default)]
pub struct RichText(Arc<Inner>);

#[derive(Default)]
struct Inner {
    blocks: Vec<Block>,
    outline: OnceLock<Vec<Heading>>,
}

/// Names a block of a [`RichText`]: a view goes to it, and a
/// [`SourceMap`] ties it to the lines it was written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(u32);

/// A part of a text that stands on lines of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    depth: u8,
    kind: BlockKind,
}

/// What a [`Block`] is, with its words.
///
/// An item of a list, a quote and a note hold their first words themselves.
/// What else stands in them follows as blocks of its own, one
/// [`deeper`](Block::depth).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum BlockKind {
    /// Words alone.
    Paragraph(StyledText),
    /// The name of what follows, of a level from 1 to 6.
    Heading(u8, StyledText),
    /// An item of a list, with the mark before it.
    Item(ListMark, StyledText),
    /// What someone else said.
    Quote(StyledText),
    /// A remark in a box.
    Note(NoteKind, StyledText),
    /// Code, whose spaces and line ends stay as they are.
    Code(Code),
    /// Rows of cells.
    Table(Table),
    /// A picture.
    Picture(Picture),
    /// A line between two parts of a text.
    Break,
    /// What Markdown has and DukUI does not, such as HTML, as it was
    /// written. It shows as text and never runs.
    Source(String),
    /// A block of a kind that a later version of DukUI brings. It shows as
    /// its words, and its JSON is what it was.
    Other(Other),
}

/// A block of a kind this version of DukUI does not know.
#[derive(Clone, Debug, PartialEq)]
pub struct Other(Box<BlockForm>);

/// What stands before an item of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ListMark {
    /// A dot.
    Bullet,
    /// The item's number.
    Number(u32),
    /// A check box, and whether it is checked.
    Task(bool),
}

/// What a note is for, which gives its color and its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NoteKind {
    /// Something worth knowing.
    Note,
    /// Something that makes it easier.
    Tip,
    /// Something that has to be known.
    Important,
    /// Something that can go wrong.
    Warning,
    /// Something that can do harm.
    Caution,
}

/// Code in a text, with the language it is in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Code {
    info: String,
    text: String,
}

/// A table of a text. Its first row names its columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    columns: Vec<TextAlign>,
    /// Without the empty cells that end a row.
    rows: Vec<Vec<StyledText>>,
}

/// A picture in a text: its address, and what it shows in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    address: Arc<str>,
    description: String,
    title: Option<String>,
    link: Option<Arc<str>>,
}

impl RichText {
    /// Makes a text block by block, for one that comes from something else
    /// than Markdown.
    #[must_use]
    pub fn builder() -> Builder {
        Builder::default()
    }

    /// The text of blocks that stand as deep as is beside each, from the
    /// least of them on.
    pub(crate) fn of_parts(parts: Vec<(usize, BlockKind)>) -> RichText {
        let least = parts.iter().map(|(depth, _)| *depth).min().unwrap_or(0);
        let blocks = parts.into_iter().map(|(depth, kind)| Block::new(depth - least, kind));
        RichText::of(blocks.collect())
    }

    /// The text of `blocks` in the one form it has.
    fn of(blocks: Vec<Block>) -> RichText {
        let blocks = blocks.into_iter().map(|block| (block, 0..0)).collect();
        RichText::settled(settle(blocks).into_iter().map(|(block, _)| block).collect())
    }

    /// The text of blocks that `settle` went through.
    fn settled(blocks: Vec<Block>) -> RichText {
        RichText(Arc::new(Inner { blocks, outline: OnceLock::new() }))
    }

    /// What a message of a person has: paragraphs, lists, strong, stressed
    /// and struck words, and the links that open a page or a mail. It is for
    /// a text of someone the person does not know, such as a review, which
    /// stands beside the app's own words and must not pass for them: a
    /// heading, a note, code, a row of a table and the description of a
    /// picture become paragraphs, and nothing else is drawn or asked for.
    ///
    /// ```
    /// use dukui::rich::RichText;
    ///
    /// let review = RichText::from_markdown(
    ///     "# Great!\n\nIt is **fast**, see [mine](https://example.org) and ![me](me.png).",
    /// );
    /// let shown = RichText::from_markdown(
    ///     "Great!\n\nIt is **fast**, see [mine](https://example.org) and\n\nme\n\n.",
    /// );
    /// assert_eq!(review.basic(), shown);
    /// ```
    #[must_use]
    pub fn basic(&self) -> RichText {
        basic::of(self)
    }

    /// Its blocks, from the top.
    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.0.blocks
    }

    /// The name of the block at `place` among [`blocks`](Self::blocks), if
    /// there is one.
    #[must_use]
    pub fn id(&self, place: usize) -> Option<BlockId> {
        (place < self.0.blocks.len()).then(|| BlockId::at(place))
    }

    /// The block `id` names, if this text has it.
    #[must_use]
    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.0.blocks.get(id.place())
    }

    /// Whether there is nothing in it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.blocks.is_empty()
    }

    /// Its headings in order, for a table of contents.
    #[must_use]
    pub fn outline(&self) -> &[Heading] {
        self.0.outline.get_or_init(|| outline::of(&self.0.blocks))
    }

    /// Whether `other` is a clone of this one.
    pub(crate) fn is_clone_of(&self, other: &RichText) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl PartialEq for RichText {
    fn eq(&self, other: &RichText) -> bool {
        self.is_clone_of(other) || self.0.blocks == other.0.blocks
    }
}

/// How many blocks it has, and never its words: a log may keep it.
impl fmt::Debug for RichText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RichText").field("blocks", &self.0.blocks.len()).finish()
    }
}

/// The text of Markdown.
impl From<&str> for RichText {
    fn from(source: &str) -> RichText {
        RichText::from_markdown(source)
    }
}

impl BlockId {
    #[expect(clippy::cast_possible_truncation, reason = "a text in memory has fewer blocks")]
    pub(crate) fn at(place: usize) -> BlockId {
        BlockId(place as u32)
    }

    /// Its block's place among those of its text.
    #[must_use]
    pub fn place(self) -> usize {
        self.0 as usize
    }
}

impl BlockKind {
    /// Its words, for one that has words of its own.
    pub(crate) fn words(&self) -> Option<&StyledText> {
        match self {
            BlockKind::Paragraph(words)
            | BlockKind::Heading(_, words)
            | BlockKind::Item(_, words)
            | BlockKind::Quote(words)
            | BlockKind::Note(_, words) => Some(words),
            BlockKind::Other(other) => Some(other.words()),
            _ => None,
        }
    }

    /// It with only the bytes `range` of its words or its code.
    pub(crate) fn part(&self, range: Range<usize>) -> BlockKind {
        match self {
            BlockKind::Paragraph(words) => BlockKind::Paragraph(words.part(range)),
            BlockKind::Heading(level, words) => BlockKind::Heading(*level, words.part(range)),
            BlockKind::Item(mark, words) => BlockKind::Item(*mark, words.part(range)),
            BlockKind::Quote(words) => BlockKind::Quote(words.part(range)),
            BlockKind::Note(kind, words) => BlockKind::Note(*kind, words.part(range)),
            BlockKind::Other(other) => BlockKind::Paragraph(other.words().part(range)),
            BlockKind::Code(code) => BlockKind::Code(Code::new(code.info(), &code.text()[range])),
            BlockKind::Source(source) => BlockKind::Source(source[range].to_owned()),
            whole => whole.clone(),
        }
    }
}

impl Block {
    fn new(depth: usize, kind: BlockKind) -> Block {
        Block { depth: u8::try_from(depth).map_or(DEEPEST, |depth| depth.min(DEEPEST)), kind }
    }

    /// How many items, quotes and notes it stands in.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.depth.into()
    }

    /// What it is.
    #[must_use]
    pub fn kind(&self) -> &BlockKind {
        &self.kind
    }

    /// Its own words, for a block that has some.
    #[must_use]
    pub fn words(&self) -> Option<&StyledText> {
        self.kind.words()
    }

    /// Whether it is an item that has a box to tick.
    pub(crate) fn is_task(&self) -> bool {
        matches!(self.kind, BlockKind::Item(ListMark::Task(_), _))
    }

    /// Whether others can stand in it.
    pub(crate) fn holds_more(&self) -> bool {
        matches!(self.kind, BlockKind::Item(..) | BlockKind::Quote(_) | BlockKind::Note(..))
    }
}

impl Other {
    /// What a later version calls its kind.
    #[must_use]
    pub fn kind(&self) -> &str {
        self.0.kind()
    }

    /// The words it has, as far as this version finds them.
    #[must_use]
    pub fn words(&self) -> &StyledText {
        self.0.words()
    }
}

impl Code {
    /// The code `text` in `language`, which is empty for one that nobody
    /// knows.
    #[must_use]
    pub fn new(language: impl Into<String>, text: impl Into<String>) -> Code {
        // The language stands on a line of its own.
        let info = cleaned(language.into()).replace(['\n', '\t'], " ").trim().to_owned();
        Code { info, text: cleaned_code(text.into()) }
    }

    /// The code as it is written, without the line end after its last line.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The name of its language, such as `rust`, if it has one. What else
    /// was written beside it, such as `rust,ignore`, is left out.
    #[must_use]
    pub fn language(&self) -> Option<&str> {
        let name = self.info.split([' ', ',', '{']).next();
        name.filter(|name| !name.is_empty())
    }

    /// All that was written beside its language.
    fn info(&self) -> &str {
        &self.info
    }
}

impl Table {
    /// A table whose columns have the names and sides of `columns`. A row
    /// of `rows` that is shorter ends with empty cells, and one that is
    /// longer loses what no column names.
    ///
    /// ```
    /// use dukui::TextAlign;
    /// use dukui::rich::Table;
    ///
    /// let sizes = Table::new(
    ///     [("Disk".into(), TextAlign::Start), ("Free".into(), TextAlign::End)],
    ///     [vec!["SANDISK".into(), "12 GB".into()]],
    /// );
    /// assert_eq!(sizes.cell(1, 1).unwrap().text(), "12 GB");
    /// ```
    #[must_use]
    pub fn new(
        columns: impl IntoIterator<Item = (StyledText, TextAlign)>,
        rows: impl IntoIterator<Item = Vec<StyledText>>,
    ) -> Table {
        let (names, columns): (Vec<_>, Vec<_>) = columns.into_iter().unzip();
        Table::of(columns, std::iter::once(names).chain(rows).collect())
    }

    /// A table of what is chosen in this one, from a byte of one cell to a
    /// byte of another, each named by its row and its column. Of a single row
    /// it has the columns chosen; of more it has all of them, with the cells
    /// empty that are not chosen, so that the others stay where they were.
    pub(crate) fn part(
        &self,
        (first, from): ((usize, usize), usize),
        (last, to): ((usize, usize), usize),
    ) -> Table {
        let end = self.rows.len().min(last.0 + 1);
        let mut rows = self.rows[first.0.min(end)..end].to_vec();
        if let Some(cell) = rows.last_mut().and_then(|row| row.get_mut(last.1)) {
            *cell = cell.part(0..to);
        }
        if let Some(row) = rows.last_mut() {
            row.truncate(last.1 + 1);
        }
        if let Some(row) = rows.first_mut() {
            let left = row.len().min(first.1);
            row[..left].fill(StyledText::new());
            if let Some(cell) = row.get_mut(first.1) {
                *cell = cell.part(from..usize::MAX);
            }
        }
        if let [row] = &mut rows[..] {
            let columns = self.columns[first.1..=last.1].to_vec();
            return Table::of(columns, vec![row.split_off(first.1.min(row.len()))]);
        }
        Table::of(self.columns.clone(), rows)
    }

    /// The cells of `row` up to the last that has words. A table of many
    /// columns whose rows are short is small, and what goes through its cells
    /// goes through these.
    pub(crate) fn words_of(&self, row: usize) -> &[StyledText] {
        self.rows.get(row).map_or(&[], Vec::as_slice)
    }

    fn of(columns: Vec<TextAlign>, mut rows: Vec<Vec<StyledText>>) -> Table {
        for row in &mut rows {
            row.truncate(columns.len());
            for cell in &mut *row {
                cell.trim();
            }
            let filled = row.iter().rposition(|cell| !cell.is_empty()).map_or(0, |last| last + 1);
            row.truncate(filled);
        }
        Table { columns, rows }
    }

    /// The side that the words of each column stand at.
    #[must_use]
    pub fn columns(&self) -> &[TextAlign] {
        &self.columns
    }

    /// How many rows it has, with the one that names the columns.
    #[must_use]
    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    /// The words of a cell, if there are any. Row 0 has the names of the
    /// columns.
    #[must_use]
    pub fn cell(&self, row: usize, column: usize) -> Option<&StyledText> {
        self.rows.get(row)?.get(column)
    }
}

impl Picture {
    /// The picture at `address`, which `description` tells the ones who do
    /// not see it. An address without a scheme is one the app knows, such
    /// as that of a file beside the text.
    #[must_use]
    pub fn new(address: impl AsRef<str>, description: impl Into<String>) -> Picture {
        let description = cleaned(description.into()).replace('\n', " ").trim().to_owned();
        Picture { address: words::address(address.as_ref()), description, title: None, link: None }
    }

    /// Has a press on it follow a link.
    #[must_use]
    pub fn linked(mut self, address: impl AsRef<str>) -> Picture {
        self.link = Some(words::address(address.as_ref()));
        self
    }

    fn titled(mut self, title: Option<String>) -> Picture {
        self.title = title.and_then(words::title);
        self
    }

    /// Where it is, as it was written.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// What it shows, in words.
    #[must_use]
    pub fn description(&self) -> &str {
        &self.description
    }

    /// The address a press on it follows, if it has one.
    #[must_use]
    pub fn link(&self) -> Option<&str> {
        self.link.as_deref()
    }
}

/// Gives `blocks`, each with the bytes it was read from, the one form that
/// says the same: a block stands no deeper than the one before it has room
/// for, an item, a quote and a note hold their first words themselves, and
/// what has nothing in it is not there.
fn settle(blocks: Vec<(Block, Range<usize>)>) -> Vec<(Block, Range<usize>)> {
    let mut settled: Vec<(Block, Range<usize>)> = Vec::with_capacity(blocks.len());
    for (mut block, from) in blocks {
        let before = settled.last();
        let most = before.map_or(0, |(before, _)| before.depth + u8::from(before.holds_more()));
        block.depth = block.depth.min(most).min(DEEPEST);
        match &mut block.kind {
            BlockKind::Heading(level, words) => {
                *level = (*level).clamp(1, 6);
                words.trim();
            }
            BlockKind::Item(mark, words) => {
                if let ListMark::Number(number) = mark {
                    *number = (*number).min(HIGHEST_NUMBER);
                }
                words.trim();
            }
            BlockKind::Quote(words) | BlockKind::Note(_, words) => words.trim(),
            BlockKind::Paragraph(words) => {
                words.trim();
                if words.is_empty() {
                    continue;
                }
                if let Some((holder, holder_from)) = settled.last_mut()
                    && holder.depth < block.depth
                    && let BlockKind::Item(_, first)
                    | BlockKind::Quote(first)
                    | BlockKind::Note(_, first) = &mut holder.kind
                    && first.is_empty()
                {
                    *first = std::mem::take(words);
                    holder_from.end = holder_from.end.max(from.end);
                    continue;
                }
            }
            BlockKind::Table(table) if table.columns.is_empty() || table.rows.is_empty() => {
                continue;
            }
            BlockKind::Source(source) if source.is_empty() => continue,
            BlockKind::Table(_)
            | BlockKind::Code(_)
            | BlockKind::Picture(_)
            | BlockKind::Break
            | BlockKind::Source(_)
            | BlockKind::Other(_) => {}
        }
        settled.push((block, from));
    }
    settled
}
