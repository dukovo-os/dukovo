// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table of a tree: `.children(..)` of a table whose items are keys.
//!
//! Its rows are those of a tree's list, whose source walks the items that
//! are expanded and has the level of each. The cell that names a row holds
//! what a tree's row holds around the app's words: the arrow, and the room
//! before it for the row's level.

use std::fmt;
use std::hash::Hash;
use std::rc::Rc;

use super::super::tree::{Around, ChildrenMethod, Tree, tree_of};
use super::shared::Shared;
use super::{Table, describe_row, element_of};
use crate::element::{Element, IntoElement};
use crate::{Component, Keys, Text};

/// A table of a tree being described, made by [`Table::children`].
pub struct TreeTable<T: Component, K> {
    tree: Tree<T, K>,
    shared: Rc<Shared>,
}

impl<T, K> Table<T, K, K, ()>
where
    T: Component,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    /// Makes the table one of a tree, whose top items are the table's: `children` answers for the
    /// items under one, as the `children` of a [`tree`](crate::tree()) does. The cell that names a
    /// row has the arrow, and is moved in by the row's level. Left and Right collapse and expand,
    /// as in a tree.
    ///
    /// It comes after the table's own options, and `.expanded` and `.on_expand` come after it. The
    /// app sorts the items under each other item, in the order its `.sort` says.
    #[must_use]
    pub fn children<N>(self, children: N) -> TreeTable<T, K>
    where
        N: for<'a> ChildrenMethod<'a, T, K> + 'static,
    {
        let Table { list, shared, cells } = self;
        shared.branches.set(true);
        let row = {
            let shared = Rc::clone(&shared);
            move |component: &T, key: &K, around: Around<'_, T::Command>| {
                describe_row(&shared, &cells, component, key, around)
            }
        };
        let tree = tree_of(Rc::clone(&list.source.items), children, row).with_options_of(list);
        TreeTable { tree, shared }
    }
}

impl<T, K> TreeTable<T, K>
where
    T: Component,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    /// The items expanded, which the app holds, as a tree's `.expanded`.
    #[must_use]
    pub fn expanded(
        mut self,
        expanded: &Keys<K>,
        make: impl Fn(Keys<K>) -> T::Command + 'static,
    ) -> Self {
        self.tree = self.tree.expanded(expanded, make);
        self
    }

    /// Sends the command `make` gives for an item whose children are loading, as a tree's
    /// `.on_expand` does.
    #[must_use]
    pub fn on_expand(mut self, make: impl Fn(K) -> T::Command + 'static) -> Self {
        self.tree = self.tree.on_expand(make);
        self
    }

    /// Says `words` under an expanded item without children, as a tree's `.empty_item` does.
    #[must_use]
    pub fn empty_item(mut self, words: impl Fn(&T, &K) -> Option<Text> + 'static) -> Self {
        self.tree = self.tree.empty_item(words);
        self
    }
}

impl<T, K> IntoElement<T::Command> for TreeTable<T, K>
where
    T: Component,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    fn into_element(self) -> Element<T::Command> {
        element_of(self.tree.into_parts(), self.shared)
    }
}
