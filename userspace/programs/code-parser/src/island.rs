// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A small part of a text that is read for itself, while the parse of the
//! whole goes on: the function, object or section that was edited.
//!
//! It counts only if it is without mistakes and still the one thing that it
//! was. What an edit does to the text around it, as an open quote does, it
//! cannot say, and then it has mistakes.

use std::ops::Range;
use std::time::{Duration, Instant};

use tree_sitter::Tree;

use crate::colors::read;
use crate::syntax::Syntax;
use crate::text::Text;

/// The largest part that is read so. It takes less than a millisecond.
const ISLAND_MAX: usize = 4 << 10;

/// How many parts, each in the one before, are tried.
const TRIES: usize = 4;

/// How long that may take in all.
const TIME: Duration = Duration::from_millis(3);

/// A part of a text, and its tree.
#[derive(Debug)]
pub(crate) struct Island {
    /// Where it is.
    pub(crate) range: Range<usize>,
    /// Its bytes, which the tree is of.
    pub(crate) text: Text,
    pub(crate) tree: Tree,
}

impl Island {
    /// The largest part around `touched` that can be read for itself, by
    /// `old`, the tree of the text before, which was told of the edits.
    pub(crate) fn around(
        touched: &Range<usize>,
        text: &Text,
        old: &Tree,
        syntax: Syntax,
        until: Instant,
    ) -> Option<Island> {
        let until = until.min(Instant::now() + TIME);
        let mut cursor = old.walk();
        let mut tries = 0;
        while tries < TRIES && cursor.goto_first_child_for_byte(touched.start).is_some() {
            let node = cursor.node();
            let range = node.byte_range();
            // At its edge an edit may be of what is beside it.
            if range.start >= touched.start || range.end <= touched.end {
                return None;
            }
            if range.len() > ISLAND_MAX || !node.is_named() {
                continue;
            }
            tries += 1;
            let part = text.slice(range.clone());
            let tree = read(syntax, part.as_bytes(), until)?;
            if is_whole(&tree, node.kind_id(), part.len()) {
                return Some(Island { range, text: part.as_str().into(), tree });
            }
        }
        None
    }
}

/// Whether the text of `tree` is one thing of this kind.
fn is_whole(tree: &Tree, kind: u16, length: usize) -> bool {
    if tree.root_node().has_error() {
        return false;
    }
    let mut cursor = tree.walk();
    while cursor.node().byte_range() == (0..length) {
        if cursor.node().kind_id() == kind {
            return true;
        }
        if !cursor.goto_first_child() {
            break;
        }
    }
    false
}
