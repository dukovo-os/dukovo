// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A way through all of a tree that can be stopped.

use std::num::NonZeroU16;

use tree_sitter::{Node, Tree};

/// How many parts of a tree are looked at between two looks at the time.
const AT_A_TIME: u32 = 512;

/// How deep the parts of a text lie in each other at the most. Nobody writes
/// code as deep, and each level takes memory.
const DEPTH_MAX: usize = 1024;

/// Why there is nothing to tell of a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untold {
    /// It was told to stop, and may be asked again.
    Stopped,
    /// The text has no tree, or too much in it.
    TooMuch,
}

/// A step through a tree.
pub(crate) enum Step<'t> {
    /// Into a part, which its parent has in this field.
    In(Node<'t>, Option<NonZeroU16>),
    /// Out of the last part that was gone into and not out of.
    Out,
}

/// Goes into each part of `tree` that `goes_in` wants, and out of it after
/// those within it.
///
/// # Errors
///
/// [`Untold::Stopped`] when `stops`, which is asked now and then, says so, and
/// [`Untold::TooMuch`] for a tree that is too deep.
pub(crate) fn walk<'t>(
    tree: &'t Tree,
    stops: &mut dyn FnMut() -> bool,
    goes_in: impl Fn(&Node<'t>) -> bool,
    mut step: impl FnMut(Step<'t>) -> Result<(), Untold>,
) -> Result<(), Untold> {
    let mut cursor = tree.walk();
    let (mut looked, mut depth) = (0, 0);
    loop {
        looked += 1;
        if looked % AT_A_TIME == 0 && stops() {
            return Err(Untold::Stopped);
        }
        let node = cursor.node();
        step(Step::In(node, cursor.field_id()))?;
        if goes_in(&node) && cursor.goto_first_child() {
            depth += 1;
            if depth > DEPTH_MAX {
                return Err(Untold::TooMuch);
            }
            continue;
        }
        step(Step::Out)?;
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return Ok(());
            }
            depth -= 1;
            step(Step::Out)?;
        }
    }
}
