// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text as words alone, for a place that keeps nothing else.

use super::{Block, BlockKind, ListMark, RichText, StyledText};

/// How far in what stands in an item begins, for each it stands in.
const INDENT: &str = "  ";

impl RichText {
    /// The text without its form: an item keeps its mark, and the cells of a
    /// row stand with tabs between them, as a spreadsheet takes them.
    #[must_use]
    pub fn to_plain(&self) -> String {
        let mut out = String::new();
        let mut last: Option<&Block> = None;
        for block in self.blocks() {
            if let Some(last) = last {
                let items = |block: &Block| matches!(block.kind, BlockKind::Item(..));
                out.push_str(if items(last) && items(block) { "\n" } else { "\n\n" });
            }
            let indent = INDENT.repeat(block.depth());
            for (number, line) in lines(block).split('\n').enumerate() {
                if number > 0 {
                    out.push('\n');
                    if matches!(block.kind, BlockKind::Item(..)) && !line.is_empty() {
                        out.push_str(INDENT);
                    }
                }
                if !line.is_empty() {
                    out.push_str(&indent);
                }
                out.push_str(line);
            }
            last = Some(block);
        }
        out
    }
}

fn lines(block: &Block) -> String {
    match &block.kind {
        BlockKind::Item(mark, words) => format!("{} {}", mark.sign(), words.text()),
        BlockKind::Code(code) => code.text().to_owned(),
        BlockKind::Table(table) => {
            let row = |row: usize| {
                // A tab or a line end in a cell would begin another.
                let cell = |words: &StyledText| words.text().replace(['\t', '\n'], " ");
                table.words_of(row).iter().map(cell).collect::<Vec<_>>().join("\t")
            };
            (0..table.rows()).map(row).collect::<Vec<_>>().join("\n")
        }
        BlockKind::Picture(picture) => picture.description().to_owned(),
        BlockKind::Break => "\u{2014}\u{2014}\u{2014}".into(),
        BlockKind::Source(source) => source.clone(),
        BlockKind::Paragraph(_)
        | BlockKind::Heading(..)
        | BlockKind::Quote(_)
        | BlockKind::Note(..)
        | BlockKind::Other(_) => block.words().map_or_default(|words| words.text().to_owned()),
    }
}

impl ListMark {
    /// The mark in words alone.
    pub(crate) fn sign(self) -> String {
        match self {
            ListMark::Bullet => "\u{2022}".into(),
            ListMark::Number(number) => format!("{number}."),
            ListMark::Task(false) => "\u{2610}".into(),
            ListMark::Task(true) => "\u{2611}".into(),
        }
    }
}
