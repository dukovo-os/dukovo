// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Trees: `tree(roots, children, row)`, a list of the items that are
//! visible, each moved in by its level (section 13.3 of the design).
//!
//! A tree is a list whose items are the nodes of a walk. Reading it asks
//! `children` for each expanded item, which says whether it is a leaf, has
//! children yet to load, or has these keys, and walks into them
//! (`flatten.rs`); the list needs their count. A collapsed item is asked
//! when its row is described, which a list does for the rows in and near
//! view, so a tree of a million collapsed folders asks for a screenful. `source.rs` hands the walk to a list's
//! source, so selection, activation, typing to find and what is in view
//! are a list's; what is left for the tree is expansion (`expansion.rs`),
//! the keys that expand and collapse (`input.rs`), and the row's arrow
//! and its busy or empty row (`row.rs`).
//!
//! # Where to look
//!
//! - A row shows the wrong arrow or level: `flatten.rs`; the arrow itself
//!   is drawn by `row.rs`.
//! - `.on_expand` is sent twice or not at all: `TreeSource::read` in
//!   `source.rs` compares the items waiting for their children with the
//!   last read's.
//! - An item expands in one place and not another: the widget keeps the
//!   expansion in its snapshot unless `.expanded` gave it to the app.

mod arranging;
mod branches;
mod builder;
mod children;
mod expansion;
mod flatten;
mod input;
mod row;
mod source;
mod steady;

#[cfg(all(test, feature = "testing"))]
mod tests;

pub(crate) use branches::{Branches, Expansion, Place};
pub(super) use builder::{Around, tree_of};
pub use builder::{Tree, tree};
pub use children::{ChildrenMethod, IntoTreeChildren, TreeAnswer, TreeChildren};
pub(super) use row::{narrowed, paint_arrow};
