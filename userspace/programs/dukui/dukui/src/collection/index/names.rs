// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of a list's sections, which its index shows and the reader
//! reads: the first text of each header.

use std::any::Any;

use crate::Text;
use crate::controls::WordsKind;
use crate::element::{Kind, Node};

/// The words of the first text in `node` or below it, in reading order.
pub(crate) fn first_words(node: &Node) -> Option<Text> {
    if let Kind::Widget(kind) = &node.kind {
        let kind: &dyn Any = kind.as_ref();
        if let Some(words) = kind.downcast_ref::<WordsKind>() {
            return Some(words.words().clone());
        }
    }
    node.children.iter().find_map(|child| first_words(child))
}
