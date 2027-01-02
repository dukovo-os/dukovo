// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text made block by block.

use super::{Block, BlockKind, Code, ListMark, NoteKind, Picture, RichText, StyledText, Table};

/// Makes a [`RichText`] block by block, for a reader of something else than
/// Markdown and for an app's own reports:
///
/// ```
/// use dukui::rich::{ListMark, RichText, StyledText};
///
/// let page = RichText::builder()
///     .heading(1, "Copy a file")
///     .paragraph(StyledText::new().plain("Type ").code("cp a b").plain(":"))
///     .item(ListMark::Number(1), "The first name is the file that is there.")
///     .within(|item| item.code("", "cp notes.txt old.txt"))
///     .item(ListMark::Number(2), "The second is the one that comes to be.")
///     .build();
/// assert_eq!(page.blocks().len(), 5);
/// ```
#[derive(Debug, Default)]
pub struct Builder {
    blocks: Vec<Block>,
    depth: usize,
}

impl Builder {
    /// Adds a block of a kind that has no method of its own.
    #[must_use]
    pub fn block(mut self, kind: BlockKind) -> Builder {
        self.blocks.push(Block::new(self.depth, kind));
        self
    }

    /// Adds words alone.
    #[must_use]
    pub fn paragraph(self, words: impl Into<StyledText>) -> Builder {
        self.block(BlockKind::Paragraph(words.into()))
    }

    /// Adds the name of what follows, of a level from 1 to 6.
    #[must_use]
    pub fn heading(self, level: u8, words: impl Into<StyledText>) -> Builder {
        self.block(BlockKind::Heading(level, words.into()))
    }

    /// Adds an item of a list.
    #[must_use]
    pub fn item(self, mark: ListMark, words: impl Into<StyledText>) -> Builder {
        self.block(BlockKind::Item(mark, words.into()))
    }

    /// Adds what someone else said.
    #[must_use]
    pub fn quote(self, words: impl Into<StyledText>) -> Builder {
        self.block(BlockKind::Quote(words.into()))
    }

    /// Adds a remark in a box.
    #[must_use]
    pub fn note(self, kind: NoteKind, words: impl Into<StyledText>) -> Builder {
        self.block(BlockKind::Note(kind, words.into()))
    }

    /// Adds code in `language`, which is empty for one that nobody knows.
    #[must_use]
    pub fn code(self, language: &str, text: impl Into<String>) -> Builder {
        self.block(BlockKind::Code(Code::new(language, text)))
    }

    /// Adds a table.
    #[must_use]
    pub fn table(self, table: Table) -> Builder {
        self.block(BlockKind::Table(table))
    }

    /// Adds a picture.
    #[must_use]
    pub fn picture(self, picture: Picture) -> Builder {
        self.block(BlockKind::Picture(picture))
    }

    /// Adds what stands in the item, the quote or the note before it.
    #[must_use]
    pub fn within(mut self, add: impl FnOnce(Builder) -> Builder) -> Builder {
        self.depth += 1;
        let mut inner = add(self);
        inner.depth -= 1;
        inner
    }

    /// The text.
    #[must_use]
    pub fn build(self) -> RichText {
        RichText::of(self.blocks)
    }
}
