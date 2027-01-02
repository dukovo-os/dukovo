// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The headings of a text, and the names that links find them by.

use std::collections::HashMap;

use super::{Block, BlockId, BlockKind};

/// A heading of a text, for its table of contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    block: BlockId,
    level: u8,
    words: String,
    anchor: String,
}

impl Heading {
    /// The block it is.
    #[must_use]
    pub fn block(&self) -> BlockId {
        self.block
    }

    /// Its level, from 1 to 6.
    #[must_use]
    pub fn level(&self) -> u8 {
        self.level
    }

    /// Its words, on one line.
    #[must_use]
    pub fn words(&self) -> &str {
        &self.words
    }

    /// The name that a link to it ends with, made as GitHub makes it: "Get
    /// it back" is `get-it-back`, and a second one `get-it-back-1`.
    #[must_use]
    pub fn anchor(&self) -> &str {
        &self.anchor
    }
}

/// The headings among `blocks`.
pub(super) fn of(blocks: &[Block]) -> Vec<Heading> {
    // How often each name was given, as GitHub's own counts.
    let mut given: HashMap<String, u32> = HashMap::new();
    let mut headings = Vec::new();
    for (place, block) in blocks.iter().enumerate() {
        let BlockKind::Heading(level, words) = block.kind() else { continue };
        let words = words.text().replace('\n', " ");
        let name = named(&words);
        let mut anchor = name.clone();
        while given.contains_key(&anchor) {
            let times = given.entry(name.clone()).or_default();
            *times += 1;
            anchor = format!("{name}-{times}");
        }
        given.insert(anchor.clone(), 0);
        headings.push(Heading { block: BlockId::at(place), level: *level, words, anchor });
    }
    headings
}

/// The name of a heading: its letters small, its blanks as hyphens, and
/// without its other signs.
fn named(words: &str) -> String {
    let kept = words.trim().chars().filter_map(|character| match character {
        ' ' => Some('-'),
        '-' | '_' => Some(character),
        _ => character.is_alphanumeric().then_some(character),
    });
    kept.flat_map(char::to_lowercase).collect()
}
