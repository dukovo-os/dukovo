// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The options of a [`Tree`] whose items are things a person arranges, as
//! folders are: those a list has for the same (`collection/arranging.rs`).

use std::fmt::Debug;
use std::hash::Hash;
use std::rc::Rc;

use crate::controls::menu::IntoMenuSource;
use crate::drag::DropOffer;
use crate::layout::Gap;
use crate::{Component, IntoElement, Keys, Text};

use super::super::row_edit::{RowEdit, row_edit};
use super::super::selecting::Selecting;
use super::super::state::RowState;
use super::builder::Tree;

impl<T, K> Tree<T, K>
where
    T: Component,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    /// How the pointer chooses items beyond a press on one, as a list's
    /// `.selecting`.
    #[must_use]
    pub fn selecting(mut self, selecting: Selecting) -> Self {
        self.source.inner.selecting = selecting;
        self
    }

    /// The command a press of the middle button on an item sends, as a
    /// list's `.on_middle_press`.
    #[must_use]
    pub fn on_middle_press(mut self, make: impl Fn(K) -> Option<T::Command> + 'static) -> Self {
        self.source.inner.on_middle = Some(Rc::new(make));
        self
    }

    /// The command of the item that the keyboard comes to, by an arrow or by
    /// letters of its name. These select nothing then: Enter, Space and a
    /// press do. It is for a tree whose items open as they are selected,
    /// as the places at the side of a file manager do, where going past
    /// one is not going there.
    #[must_use]
    pub fn on_walk(mut self, make: impl Fn(K) -> T::Command + 'static) -> Self {
        self.source.inner.on_walk = Some(Rc::new(make));
        self
    }

    /// Sets items apart from the rest, fainter or busy, as a list's
    /// `.row_state`: `state` is given each item's key.
    #[must_use]
    pub fn row_state(mut self, state: impl Fn(&T, &K) -> RowState<T::Command> + 'static) -> Self {
        self.source.inner.row_state =
            Some(Rc::new(move |component, node| state(component, &node.key).erased()));
        self
    }

    /// Lets the person rename an item in place, as a list's `.edit_row`.
    #[must_use]
    pub fn edit_row<N: Into<Text>>(
        self,
        text_of: impl Fn(&T, &K) -> N + 'static,
        make: impl Fn(K, String) -> T::Command + 'static,
    ) -> Self {
        self.edit_row_with(row_edit(text_of, make))
    }

    /// Lets the person rename an item in place as `edit` says, as a list's
    /// `.edit_row_with`.
    #[must_use]
    pub fn edit_row_with(mut self, edit: RowEdit<T, K, T::Command>) -> Self {
        self.source.inner.edit_row = Some(edit);
        self
    }

    /// Draws `picture`'s element at the pointer for the items dragged, as a
    /// list's `.drag_preview`.
    #[must_use]
    pub fn drag_preview<E: IntoElement<T::Command>>(
        mut self,
        picture: impl Fn(&T, &Keys<K>) -> E + 'static,
    ) -> Self {
        self.source
            .inner
            .drag
            .preview::<T, K>(move |component, keys| picture(component, keys).into_element());
        self
    }

    /// The words under what is dragged of a drop here, as a list's
    /// `.drop_words`.
    #[must_use]
    pub fn drop_words(mut self, words: impl Fn(&T, &DropOffer) -> Text + 'static) -> Self {
        self.source.inner.drag.words::<T>(words);
        self
    }

    /// Has a drag that rests on an item send a command, as a list's
    /// `.spring_loaded`. A collapsed branch that sends none expands, as it
    /// does without this.
    #[must_use]
    pub fn spring_loaded(mut self, make: impl Fn(&T, &K) -> Option<T::Command> + 'static) -> Self {
        self.source.inner.springs = Some(Rc::new(make));
        self
    }

    /// Has a drag that leaves the tree, or ends, with nothing dropped on it
    /// send `command`, once `.spring_loaded` sent one: what the rests opened
    /// closes again, as the folder shown before them comes back. The branches
    /// that opened by themselves fold with or without it.
    #[must_use]
    pub fn spring_back(mut self, command: T::Command) -> Self {
        self.source.inner.spring_back = Some(command);
        self
    }

    /// Lets the secondary button drag the rows as well: what it drops
    /// [asks](crate::drag::DropData::asks) the person what to do, so the
    /// target opens a menu with "Copy here" and "Move here". The menu that a
    /// press of that button opens waits for the button to come up. It comes
    /// with `.drag`.
    #[must_use]
    pub fn drag_with_secondary(mut self) -> Self {
        self.source.inner.drag.with_secondary();
        self
    }

    /// Opens `menu` where a press of the secondary button is on no item, as
    /// in the room below the last one: the folder's own menu in a file manager. It
    /// is a `menu!` or a method of the component, as `.context_menu` takes,
    /// and the selection stays. The Menu key asks for `.context_menu`.
    #[must_use]
    pub fn empty_menu<M>(mut self, menu: impl IntoMenuSource<T::Command, M>) -> Self {
        self.source.inner.empty_menu = Some(menu.into_source());
        self
    }

    /// Leaves room around the items that scrolls with them, as a list's
    /// `.inset`.
    #[must_use]
    pub fn inset(mut self, room: impl Into<Gap>) -> Self {
        self.look.inset = Some(room.into());
        self
    }
}
