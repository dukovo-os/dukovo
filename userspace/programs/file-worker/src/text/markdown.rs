// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Markdown (CommonMark, with the tables and lists of tasks that are
//! common beside it) as it is meant: headings, lists and links without
//! their marks.

use file_inside::check;
use file_work::inside::What;
use pulldown_cmark::{BlockQuoteKind, Event, Options, Parser, Tag, TagEnd};

use super::tags;
use crate::page::Page;

/// What a line of a quote begins with.
const QUOTE: &str = "\u{2502} ";

/// A text as it is written into a page.
struct Writer<'a> {
    page: &'a mut Page,
    /// What the words are, the innermost last.
    whats: Vec<What>,
    /// The numbers of the next things in the lists around; none in a list
    /// without numbers.
    lists: Vec<Option<u64>>,
    /// How many quotes are around.
    quotes: usize,
    /// Whether the mark of a list was the last thing written.
    is_marked: bool,
    /// Whether these are lines of code.
    is_code: bool,
    /// Whether these are facts about the text, which are not shown.
    is_hidden: bool,
    /// How many tabs stand before the next words, in a row of cells.
    tabs: usize,
    /// The HTML that is being read, which comes line by line.
    html: String,
    /// The first heading, and whether it is being read.
    title: String,
    is_title: bool,
}

/// Writes `text` into `page`, and gives its title: its first heading.
pub fn write(text: &str, page: &mut Page) -> Option<String> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut writer = Writer {
        page,
        whats: Vec::new(),
        lists: Vec::new(),
        quotes: 0,
        is_marked: false,
        is_code: false,
        is_hidden: false,
        tabs: 0,
        html: String::new(),
        title: String::new(),
        is_title: false,
    };
    for event in Parser::new_ext(text, options) {
        if writer.page.is_full() {
            break;
        }
        writer.take(event);
    }
    let title = writer.title.trim();
    (!title.is_empty() && check::word(title)).then(|| title.to_owned())
}

/// The word that a quote is marked with, as it is written there.
fn named(kind: BlockQuoteKind) -> &'static str {
    match kind {
        BlockQuoteKind::Note => "NOTE",
        BlockQuoteKind::Tip => "TIP",
        BlockQuoteKind::Important => "IMPORTANT",
        BlockQuoteKind::Warning => "WARNING",
        BlockQuoteKind::Caution => "CAUTION",
    }
}

impl Writer<'_> {
    fn take(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) if self.is_code => self.lines(&text),
            Event::Text(text) => self.words(&text, self.whats.last().copied()),
            Event::Code(text) => self.words(&text, Some(What::Code)),
            Event::Html(html) => self.html.push_str(&html),
            Event::InlineHtml(html) if html.starts_with("<br") => self.new_line(),
            Event::SoftBreak => self.words(" ", None),
            Event::HardBreak => self.new_line(),
            Event::Rule => {
                self.block();
                self.words(&"\u{2500}".repeat(24), Some(What::Comment));
                self.page.end_line();
            }
            Event::TaskListMarker(true) => self.words("[x] ", None),
            Event::TaskListMarker(false) => self.words("[ ] ", None),
            Event::FootnoteReference(name) => self.words(&format!("[{name}]"), Some(What::Link)),
            Event::InlineHtml(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
        }
    }

    fn words(&mut self, words: &str, what: Option<What>) {
        if self.is_hidden {
            return;
        }
        if self.is_title {
            self.title.push_str(words);
        }
        self.is_marked = false;
        while self.tabs > 0 {
            self.page.tab();
            self.tabs -= 1;
        }
        self.page.push(words, what);
    }

    /// The start of a line, below the lists and quotes that are around.
    fn line(&mut self) {
        self.page.push(&QUOTE.repeat(self.quotes), Some(What::Comment));
        self.page.push(&"    ".repeat(self.lists.len()), None);
    }

    fn new_line(&mut self) {
        self.page.end_line();
        self.line();
    }

    /// Leaves room before something large; none within a list.
    fn apart(&mut self) {
        if self.lists.is_empty() {
            self.page.blank_line();
        } else {
            self.page.end_line();
        }
    }

    /// The start of a paragraph or of anything as large.
    fn block(&mut self) {
        if self.is_marked {
            // It stands beside the mark.
            return;
        }
        self.apart();
        self.line();
    }

    /// Lines of code, of which none is empty by chance.
    fn lines(&mut self, text: &str) {
        for line in text.lines() {
            if self.page.is_at_line_start() {
                self.line();
            }
            self.page.push(line, Some(What::Code));
            self.page.new_line();
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => self.block(),
            Tag::Heading { .. } => {
                self.block();
                self.is_title = self.title.is_empty();
                self.whats.push(What::Heading);
            }
            Tag::BlockQuote(kind) => {
                self.page.blank_line();
                self.quotes += 1;
                if let Some(kind) = kind {
                    self.line();
                    self.words(named(kind), Some(What::Strong));
                }
            }
            Tag::CodeBlock(_) => {
                self.apart();
                self.is_code = true;
            }
            Tag::List(first) => {
                self.apart();
                self.lists.push(first);
            }
            Tag::Item => {
                self.page.end_line();
                self.page.push(&QUOTE.repeat(self.quotes), Some(What::Comment));
                self.page.push(&"    ".repeat(self.lists.len().saturating_sub(1)), None);
                let mark = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let mark = format!("{number}. ");
                        *number = number.saturating_add(1);
                        mark
                    }
                    _ => "\u{2022} ".to_owned(),
                };
                self.page.push(&mark, None);
                self.is_marked = true;
            }
            Tag::FootnoteDefinition(name) => {
                self.page.blank_line();
                self.page.push(&format!("[{name}] "), Some(What::Link));
                self.is_marked = true;
            }
            Tag::Table(_) => self.page.blank_line(),
            Tag::TableHead => self.whats.push(What::Strong),
            Tag::Strong => self.whats.push(What::Strong),
            Tag::Emphasis | Tag::Image { .. } => self.whats.push(What::Emphasis),
            Tag::Strikethrough => self.whats.push(What::Removed),
            Tag::Link { .. } => self.whats.push(What::Link),
            Tag::MetadataBlock(_) => self.is_hidden = true,
            Tag::HtmlBlock => self.page.blank_line(),
            Tag::TableRow
            | Tag::TableCell
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Superscript
            | Tag::Subscript => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Heading(_) | TagEnd::TableHead => {
                self.whats.pop();
                self.is_title = false;
                self.tabs = 0;
                self.page.end_line();
            }
            TagEnd::Strong
            | TagEnd::Emphasis
            | TagEnd::Image
            | TagEnd::Strikethrough
            | TagEnd::Link => {
                self.whats.pop();
            }
            TagEnd::BlockQuote(_) => {
                self.page.end_line();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::CodeBlock => self.is_code = false,
            TagEnd::List(_) => {
                self.page.end_line();
                self.lists.pop();
            }
            TagEnd::Item | TagEnd::FootnoteDefinition => {
                self.page.end_line();
                self.is_marked = false;
            }
            TagEnd::MetadataBlock(_) => self.is_hidden = false,
            TagEnd::Paragraph => self.page.end_line(),
            TagEnd::TableRow => {
                self.tabs = 0;
                self.page.end_line();
            }
            TagEnd::TableCell => self.tabs += 1,
            TagEnd::HtmlBlock => {
                tags::write(&std::mem::take(&mut self.html), self.page);
                self.page.end_line();
            }
            TagEnd::Table
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::Superscript
            | TagEnd::Subscript => {}
        }
    }
}
