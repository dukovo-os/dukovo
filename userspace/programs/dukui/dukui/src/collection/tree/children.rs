// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a tree's `children` method answers (section 13.3).
//!
//! The answer is a [`TreeChildren`]: nothing for a leaf, "not loaded yet",
//! or the children's keys. A method may also return a slice of the
//! component's own keys or a [`Keys`], as a list's `items` do, and the tree
//! reads them without a copy.

use crate::Keys;

use super::super::source::Items;

/// Says what an item of a tree holds, as the tree's `children` method answers.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeChildren<K> {
    /// The item is a leaf: it has no children and shows no arrow.
    None,
    /// The item has children the app has not loaded yet, as a folder not
    /// yet read from disk. It shows an arrow, and a busy row under it
    /// while it is expanded.
    Loading,
    /// The item's children, in order. There may be none, as in an empty
    /// folder.
    Keys(Keys<K>),
}

impl<K: Clone> From<&[K]> for TreeChildren<K> {
    fn from(keys: &[K]) -> TreeChildren<K> {
        TreeChildren::Keys(Keys::from(keys.to_vec()))
    }
}

impl<K: Clone> From<&Vec<K>> for TreeChildren<K> {
    fn from(keys: &Vec<K>) -> TreeChildren<K> {
        TreeChildren::from(keys.as_slice())
    }
}

impl<K: Clone> From<Vec<K>> for TreeChildren<K> {
    fn from(keys: Vec<K>) -> TreeChildren<K> {
        TreeChildren::Keys(Keys::from(keys))
    }
}

impl<K> From<Keys<K>> for TreeChildren<K> {
    fn from(keys: Keys<K>) -> TreeChildren<K> {
        TreeChildren::Keys(keys)
    }
}

/// An answer of a `children` method as the tree reads it: a slice of the
/// component's keys stays borrowed.
pub enum TreeAnswer<'a, K> {
    /// A leaf.
    Leaf,
    /// Children not loaded yet.
    Loading,
    /// The children, borrowed or shared.
    Keys(Items<'a, K>),
}

/// What a tree's `children` method returns: a [`TreeChildren`], or a slice
/// or a [`Keys`] of the children.
pub trait IntoTreeChildren<'a, K> {
    /// The answer.
    fn into_answer(self) -> TreeAnswer<'a, K>;
}

impl<'a, K> IntoTreeChildren<'a, K> for TreeChildren<K> {
    fn into_answer(self) -> TreeAnswer<'a, K> {
        match self {
            TreeChildren::None => TreeAnswer::Leaf,
            TreeChildren::Loading => TreeAnswer::Loading,
            TreeChildren::Keys(keys) => TreeAnswer::Keys(Items::Shared(keys)),
        }
    }
}

impl<'a, K> IntoTreeChildren<'a, K> for &'a [K] {
    fn into_answer(self) -> TreeAnswer<'a, K> {
        TreeAnswer::Keys(Items::Borrowed(self))
    }
}

impl<'a, K> IntoTreeChildren<'a, K> for &'a Vec<K> {
    fn into_answer(self) -> TreeAnswer<'a, K> {
        TreeAnswer::Keys(Items::Borrowed(self))
    }
}

impl<'a, K> IntoTreeChildren<'a, K> for Keys<K> {
    fn into_answer(self) -> TreeAnswer<'a, K> {
        TreeAnswer::Keys(Items::Shared(self))
    }
}

impl<'a, K> IntoTreeChildren<'a, K> for &'a Keys<K> {
    fn into_answer(self) -> TreeAnswer<'a, K> {
        TreeAnswer::Keys(Items::Shared(self.clone()))
    }
}

impl<'a, K: Clone> IntoTreeChildren<'a, K> for Vec<K> {
    fn into_answer(self) -> TreeAnswer<'a, K> {
        TreeAnswer::Keys(Items::Shared(Keys::from(self)))
    }
}

/// A method of a component that answers a tree's `children`, for any
/// lifetime of the component's borrow: `fn children(&self, id: &FileId) ->
/// TreeChildren<FileId>` or `fn children(&self, id: &FileId) -> &[FileId]`.
pub trait ChildrenMethod<'a, T: 'a, K> {
    /// What it returns.
    type Out: IntoTreeChildren<'a, K>;

    /// Calls it with `component` for the item `key`.
    fn call(&self, component: &'a T, key: &K) -> Self::Out;
}

impl<'a, T: 'a, K, F, R> ChildrenMethod<'a, T, K> for F
where
    F: Fn(&'a T, &K) -> R,
    R: IntoTreeChildren<'a, K>,
{
    type Out = R;

    fn call(&self, component: &'a T, key: &K) -> R {
        self(component, key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared<K: Clone>(answer: TreeAnswer<'_, K>) -> Vec<K> {
        match answer {
            TreeAnswer::Keys(Items::Shared(keys)) => keys.to_vec(),
            TreeAnswer::Keys(Items::Borrowed(keys)) => keys.to_vec(),
            TreeAnswer::Leaf | TreeAnswer::Loading => panic!("an answer with no children"),
        }
    }

    #[test]
    fn a_leaf_and_a_loading_item_answer_without_keys() {
        assert!(matches!(TreeChildren::<u8>::None.into_answer(), TreeAnswer::Leaf));
        assert!(matches!(TreeChildren::<u8>::Loading.into_answer(), TreeAnswer::Loading));
    }

    #[test]
    fn a_slice_stays_borrowed_and_keys_stay_shared() {
        let own = [3, 1, 2];
        let slice: &[i32] = &own;
        assert!(matches!(slice.into_answer(), TreeAnswer::Keys(Items::Borrowed(_))));
        let keys = Keys::from(vec![3, 1, 2]);
        assert!(matches!((&keys).into_answer(), TreeAnswer::Keys(Items::Shared(_))));
        assert_eq!(shared(keys.into_answer()), [3, 1, 2]);
    }

    #[test]
    fn the_children_of_a_folder_convert_from_a_slice_a_vec_and_keys() {
        let from_slice = TreeChildren::from([4, 5].as_slice());
        let from_vec = TreeChildren::from(vec![4, 5]);
        let from_keys = TreeChildren::from(Keys::from(vec![4, 5]));
        assert_eq!(from_slice, from_vec);
        assert_eq!(from_vec, from_keys);
        assert_eq!(shared(from_keys.into_answer()), [4, 5]);
    }

    #[test]
    fn a_folder_with_no_children_is_not_a_leaf() {
        let empty = TreeChildren::<u8>::from(Vec::new());
        assert_ne!(empty, TreeChildren::None);
        assert!(shared(empty.into_answer()).is_empty());
    }
}
