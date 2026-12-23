// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The options of a [`List`] whose rows are things a person arranges, as
//! files are (section 13.1 of the design): how the pointer chooses, rows
//! set apart from the rest, drags that say what they carry and what a drop
//! would do, rows that open under a drag, and sizes the wheel changes.
//!
//! A table and a grid list hand each of them on to the list they are made
//! of (`options.rs`); a tree has its own (`tree/arranging.rs`).

use std::fmt::Debug;
use std::hash::Hash;
use std::rc::Rc;

use crate::drag::DropOffer;
use crate::layout::Gap;
use crate::{Component, IntoElement, Keys, Text};

use super::list::List;
use super::row_edit::RowEdit;
use super::selecting::Selecting;
use super::state::RowState;

/// How a list's rows are set in its view, whatever they show.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Look {
    /// The room around the rows, which scrolls with them.
    pub(crate) inset: Option<Gap>,
    /// Whether a line runs under each row.
    pub(crate) ruled: bool,
}

impl<T, I, K, S> List<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + Debug + Send + Sync + 'static,
{
    /// How the pointer chooses rows beyond a press on one: by drawing a
    /// frame around them, by their section's header, by check boxes. It
    /// does nothing without `.selection`.
    #[must_use]
    pub fn selecting(mut self, selecting: Selecting) -> Self {
        self.source.selecting = selecting;
        self
    }

    /// The command a press of the middle button on a row sends, by the row's
    /// key, or none for a row it does nothing on: a file manager opens a
    /// folder in a new tab.
    #[must_use]
    pub fn on_middle_press(mut self, make: impl Fn(K) -> Option<T::Command> + 'static) -> Self {
        self.source.on_middle = Some(Rc::new(make));
        self
    }

    /// Sets rows apart from the rest: `state`, a method of the component,
    /// says of each row in view whether it is drawn fainter, or busy with
    /// words and a button of its own.
    #[must_use]
    pub fn row_state(mut self, state: impl Fn(&T, &I) -> RowState<T::Command> + 'static) -> Self {
        self.source.row_state =
            Some(Rc::new(move |component: &T, item: &I| state(component, item).erased()));
        self
    }

    /// Lets the person rename a row in place as `edit` says, which
    /// [`row_edit`](super::row_edit) makes: `.edit_row` with a say in how
    /// much of the name is selected, what is wrong with a name while it is
    /// typed, and where Tab goes.
    #[must_use]
    pub fn edit_row_with(mut self, edit: RowEdit<T, K, T::Command>) -> Self {
        self.source.edit_row = Some(edit);
        self
    }

    /// Draws `picture`'s element at the pointer in place of the row a drag
    /// began on: a method of the component, given the keys of the rows
    /// dragged. [`drag_stack`](crate::drag::drag_stack) makes a pile of
    /// icons of them. The count of the rows stands at its corner.
    #[must_use]
    pub fn drag_preview<E: IntoElement<T::Command>>(
        mut self,
        picture: impl Fn(&T, &Keys<K>) -> E + 'static,
    ) -> Self {
        self.source
            .drag
            .preview::<T, K>(move |component, keys| picture(component, keys).into_element());
        self
    }

    /// The words under what is dragged while a drop at the place the offer
    /// names would land: a method of the component, as "Move to Receipts".
    /// The offer's proposed operation is the one the drop would perform.
    #[must_use]
    pub fn drop_words(mut self, words: impl Fn(&T, &DropOffer) -> Text + 'static) -> Self {
        self.source.drag.words::<T>(words);
        self
    }

    /// Has a drag that rests on a row send the command `make` gives for its
    /// key, once for each rest, as a folder opens under files held over it;
    /// none for a row that does not open. A ring beside what is dragged
    /// fills while it rests.
    #[must_use]
    pub fn spring_loaded(mut self, make: impl Fn(&T, &K) -> Option<T::Command> + 'static) -> Self {
        self.source.springs = Some(Rc::new(make));
        self
    }

    /// Sends the command `make` gives for the steps the wheel turns with
    /// Ctrl held, more than zero away from the person to show the items
    /// larger, less than zero to show them smaller. The list does not
    /// scroll meanwhile.
    #[must_use]
    pub fn on_zoom(mut self, make: impl Fn(i32) -> T::Command + 'static) -> Self {
        self.source.on_zoom = Some(Rc::new(make));
        self
    }

    /// Leaves this room around the rows, inside what scrolls, so that the
    /// first row starts below the list's edge and scrolls up to it.
    #[must_use]
    pub fn inset(mut self, room: impl Into<Gap>) -> Self {
        self.look.inset = Some(room.into());
        self
    }

    /// Draws a line under each row, as between results that take several
    /// lines each.
    #[must_use]
    pub fn ruled(mut self) -> Self {
        self.look.ruled = true;
        self
    }
}
