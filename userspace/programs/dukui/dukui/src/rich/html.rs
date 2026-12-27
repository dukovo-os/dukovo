// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text written as HTML, for the clipboard, a mail and an export.
//!
//! Only what the model holds is in it, each sign of the words written so
//! that it stands for itself, so a text from outside puts no tag of its own
//! into it.

use std::fmt::Write as _;

use dukui_text::TextAlign;

use super::words::{SpanStyle, StyledText};
use super::{Block, BlockKind, ListMark, NoteKind, RichText, Table};

impl RichText {
    /// The text as HTML, without a page around it.
    #[must_use]
    pub fn to_html(&self) -> String {
        let mut page = Page::default();
        for block in self.blocks() {
            page.add(block);
        }
        page.close(0);
        page.out
    }
}

#[derive(Default)]
struct Page {
    out: String,
    /// What is open, outermost first, with the depth it stands at.
    open: Vec<(usize, Open)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Bullets,
    Numbers,
    Item,
    Quote,
}

impl Open {
    fn end(self) -> &'static str {
        match self {
            Open::Bullets => "</ul>\n",
            Open::Numbers => "</ol>\n",
            Open::Item => "</li>\n",
            Open::Quote => "</blockquote>\n",
        }
    }
}

impl Page {
    /// Ends what stands at `depth` or deeper.
    fn close(&mut self, depth: usize) {
        while let Some((_, open)) = self.open.pop_if(|(at, _)| *at >= depth) {
            self.out.push_str(open.end());
        }
    }

    /// Ends what is open but for the list that an item `mark` at `depth`
    /// goes on with, or begins one.
    fn go_on(&mut self, depth: usize, mark: ListMark) {
        self.close(depth + 1);
        while let Some((_, open)) =
            self.open.pop_if(|(at, open)| *at == depth && matches!(open, Open::Item | Open::Quote))
        {
            self.out.push_str(open.end());
        }
        let list = match mark {
            ListMark::Number(_) => Open::Numbers,
            ListMark::Bullet | ListMark::Task(_) => Open::Bullets,
        };
        if self.open.last() == Some(&(depth, list)) {
            return;
        }
        self.close(depth);
        match mark {
            ListMark::Number(first) if first != 1 => {
                let _ = writeln!(self.out, "<ol start=\"{first}\">");
            }
            ListMark::Number(_) => self.out.push_str("<ol>\n"),
            ListMark::Bullet | ListMark::Task(_) => self.out.push_str("<ul>\n"),
        }
        self.open.push((depth, list));
    }

    fn add(&mut self, block: &Block) {
        let depth = block.depth();
        if let BlockKind::Item(mark, words) = &block.kind {
            self.go_on(depth, *mark);
            match mark {
                ListMark::Number(number) => {
                    let _ = write!(self.out, "<li value=\"{number}\">");
                }
                ListMark::Bullet => self.out.push_str("<li>"),
                ListMark::Task(done) => {
                    let checked = if *done { " checked" } else { "" };
                    let _ = write!(self.out, "<li><input type=\"checkbox\" disabled{checked}> ");
                }
            }
            self.words(words);
            self.open.push((depth, Open::Item));
            return;
        }
        self.close(depth);
        match &block.kind {
            BlockKind::Quote(words) => {
                self.out.push_str("<blockquote>");
                self.paragraph(words);
                self.open.push((depth, Open::Quote));
            }
            BlockKind::Note(kind, words) => {
                let _ =
                    write!(self.out, "<blockquote><p><strong>{}</strong></p>", note_name(*kind));
                self.paragraph(words);
                self.open.push((depth, Open::Quote));
            }
            BlockKind::Heading(level, words) => {
                let _ = write!(self.out, "<h{level}>");
                self.words(words);
                let _ = writeln!(self.out, "</h{level}>");
            }
            BlockKind::Code(code) => {
                let class = code
                    .language()
                    .map(|language| format!(" class=\"language-{}\"", escaped(language)));
                let class = class.unwrap_or_default();
                let _ =
                    writeln!(self.out, "<pre><code{class}>{}</code></pre>", escaped(code.text()));
            }
            BlockKind::Table(table) => self.table(table),
            BlockKind::Picture(picture) => {
                let (address, words) = (escaped(picture.address()), escaped(picture.description()));
                let _ = writeln!(self.out, "<p><img src=\"{address}\" alt=\"{words}\"></p>");
            }
            BlockKind::Break => self.out.push_str("<hr>\n"),
            BlockKind::Source(source) => {
                let _ = writeln!(self.out, "<pre>{}</pre>", escaped(source));
            }
            BlockKind::Paragraph(_) | BlockKind::Other(_) | BlockKind::Item(..) => {
                if let Some(words) = block.words() {
                    self.paragraph(words);
                }
            }
        }
    }

    fn paragraph(&mut self, words: &StyledText) {
        if !words.is_empty() {
            self.out.push_str("<p>");
            self.words(words);
            self.out.push_str("</p>\n");
        }
    }

    fn table(&mut self, table: &Table) {
        self.out.push_str("<table>\n");
        for row in 0..table.rows() {
            let cell = if row == 0 { "th" } else { "td" };
            self.out.push_str("<tr>");
            for (words, side) in table.words_of(row).iter().zip(table.columns()) {
                let side = match side {
                    TextAlign::Start => "",
                    TextAlign::Center => " align=\"center\"",
                    TextAlign::End => " align=\"right\"",
                };
                let _ = write!(self.out, "<{cell}{side}>");
                self.words(words);
                let _ = write!(self.out, "</{cell}>");
            }
            self.out.push_str("</tr>\n");
        }
        self.out.push_str("</table>\n");
    }

    fn words(&mut self, words: &StyledText) {
        for (text, style) in words.runs() {
            let tags = tags(&style);
            for (tag, _) in &tags {
                let _ = write!(self.out, "<{tag}>");
            }
            self.out.push_str(&escaped(text).replace('\n', "<br>\n"));
            for (_, end) in tags.iter().rev() {
                let _ = write!(self.out, "</{end}>");
            }
        }
    }
}

/// The tags around words in `style`, outermost first, each with its name. A
/// color has none: what takes the words has colors of its own.
fn tags(style: &SpanStyle) -> Vec<(String, &'static str)> {
    let mut tags = Vec::new();
    // An address that runs something has no place in what others open.
    if let Some(link) = style.link.as_ref().filter(|link| is_harmless(link.as_str())) {
        tags.push((format!("a href=\"{}\"", escaped(link.as_str())), "a"));
    }
    let plain = [
        (style.strong, "strong"),
        (style.emphasis, "em"),
        (style.struck, "del"),
        (style.underlined, "u"),
        (style.key, "kbd"),
        (style.code, "code"),
    ];
    tags.extend(plain.into_iter().filter(|(is, _)| *is).map(|(_, tag)| (tag.to_owned(), tag)));
    tags
}

/// Whether `address` names a place, and nothing that a browser runs.
fn is_harmless(address: &str) -> bool {
    match address.split_once([':', '/', '?', '#']) {
        Some((scheme, _)) if address[scheme.len()..].starts_with(':') => {
            ["http", "https", "mailto", "tel"].iter().any(|safe| scheme.eq_ignore_ascii_case(safe))
        }
        _ => true,
    }
}

fn note_name(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Note => "Note",
        NoteKind::Tip => "Tip",
        NoteKind::Important => "Important",
        NoteKind::Warning => "Warning",
        NoteKind::Caution => "Caution",
    }
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(character),
        }
    }
    out
}
