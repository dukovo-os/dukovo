// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is left of a text of someone the person does not know: the kinds
//! of blocks and the styles of a message, all others being words.

use super::{Block, BlockKind, RichText, SpanStyle, StyledText};

/// What stands between two cells of a row.
const BETWEEN: &str = "\u{2003}";

/// The text of `text` with nothing but what a message has.
pub(super) fn of(text: &RichText) -> RichText {
    let mut blocks = Vec::with_capacity(text.blocks().len());
    // Whether each block that the next one stands in is an item, which stays
    // a block that others stand in.
    let mut within: Vec<bool> = Vec::new();
    for block in text.blocks() {
        within.truncate(block.depth());
        let depth = within.iter().filter(|is_item| **is_item).count();
        let mut add = |words| blocks.push(Block::new(depth, BlockKind::Paragraph(words)));
        match block.kind() {
            BlockKind::Item(mark, words) => {
                blocks.push(Block::new(depth, BlockKind::Item(*mark, plain(words))));
            }
            BlockKind::Code(code) => add(code.text().into()),
            BlockKind::Source(source) => add(source.as_str().into()),
            BlockKind::Picture(picture) => add(picture.description().into()),
            BlockKind::Table(table) => {
                for row in 0..table.rows() {
                    let mut words = StyledText::new();
                    for (column, cell) in table.words_of(row).iter().enumerate() {
                        if column > 0 {
                            words.push(BETWEEN, SpanStyle::default());
                        }
                        add_plain(&mut words, cell);
                    }
                    add(words);
                }
            }
            BlockKind::Break => {}
            BlockKind::Paragraph(_)
            | BlockKind::Heading(..)
            | BlockKind::Quote(_)
            | BlockKind::Note(..)
            | BlockKind::Other(_) => add(block.words().map_or_default(plain)),
        }
        if block.holds_more() {
            within.push(matches!(block.kind(), BlockKind::Item(..)));
        }
    }
    RichText::of(blocks)
}

fn plain(words: &StyledText) -> StyledText {
    let mut plain = StyledText::new();
    add_plain(&mut plain, words);
    plain
}

/// Adds `words` to `to`, with the styles that a message has.
fn add_plain(to: &mut StyledText, words: &StyledText) {
    for (words, style) in words.runs() {
        let SpanStyle { strong, emphasis, struck, link, .. } = style;
        let link = link.filter(|link| link.opens().is_some());
        to.push(words, SpanStyle { strong, emphasis, struck, link, ..SpanStyle::default() });
    }
}

#[cfg(test)]
mod tests {
    use crate::rich::{BlockKind, RichText};

    #[test]
    fn a_message_has_paragraphs_lists_and_links_alone() {
        let text = RichText::from_markdown(
            "# One\n\n> [!WARNING]\n> Two\n>\n> - `three`\n>\n>   > four\n\n---\n\n\
             ```sh\nfive\n```\n\n| a | b |\n|---|---|\n| **c** | [d](file:///etc) |\n\n\
             ![six](https://example.org/x.png)\n\n<ins>7</ins> [8](mailto:a@b.org) [9](#one)",
        )
        .basic();
        let is_basic =
            |kind: &BlockKind| matches!(kind, BlockKind::Paragraph(_) | BlockKind::Item(..));
        assert!(text.blocks().iter().all(|block| is_basic(block.kind())));
        assert_eq!(
            text.to_markdown(),
            "One\n\nTwo\n\n- three\n\n  four\n\nfive\n\na\u{2003}b\n\n**c**\u{2003}d\n\nsix\n\n\
             7 [8](mailto:a@b.org) 9\n"
        );
        assert_eq!(text.basic(), text);
    }
}
