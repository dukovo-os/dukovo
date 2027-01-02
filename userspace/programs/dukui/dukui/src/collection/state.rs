// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How an item of a collection stands apart from the rest (`.row_state`,
//! section 13.1 of the design): drawn fainter, as a file that was cut is,
//! or busy, as a folder that is being deleted is until it is gone.

use std::rc::Rc;

use crate::command::{Commands, Route};
use crate::element::{Act, Node};
use crate::text::Text;

use super::busy::{FAINT, chip};

/// Says how an item is shown beside the rest, which `.row_state`'s method
/// gives for each: as it is, fainter, or busy with words of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct RowState<C> {
    faint: bool,
    busy: Option<Busy<C>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Busy<C> {
    words: Text,
    button: Option<(Text, C)>,
}

impl<C> RowState<C> {
    /// Nothing sets the item apart.
    #[must_use]
    pub fn plain() -> RowState<C> {
        RowState { faint: false, busy: None }
    }

    /// The item is drawn fainter, as one that was cut, or that is hidden
    /// and shown all the same.
    #[must_use]
    pub fn faint() -> RowState<C> {
        RowState { faint: true, busy: None }
    }

    /// Something is being done to the item: it is drawn fainter, and `words`
    /// say what, with a turning ring before them, over the end of a row or
    /// the foot of a cell. The reader hears them after the item's name.
    /// Until it is as the rest again, the person can select the item, and
    /// neither open, rename nor start dragging it.
    #[must_use]
    pub fn busy(words: impl Into<Text>) -> RowState<C> {
        RowState { faint: true, busy: Some(Busy { words: words.into(), button: None }) }
    }

    /// Puts a button named `label` after the words of an item that is busy,
    /// as Stop is, which sends `command`. Tab goes from the collection to
    /// the buttons of the items in view.
    #[must_use]
    pub fn button(mut self, label: impl Into<Text>, command: C) -> RowState<C> {
        if let Some(busy) = &mut self.busy {
            busy.button = Some((label.into(), command));
        } else {
            crate::log::bug(format_args!(
                "a `RowState` that is not busy was given a button, which nothing would show"
            ));
        }
        self
    }
}

impl<C: Commands> RowState<C> {
    /// The state with the type of its command hidden; none for an item that
    /// nothing sets apart.
    pub(super) fn erased(self) -> Option<RowLook> {
        if self == RowState::plain() {
            return None;
        }
        let busy = self.busy.map(|busy| BusyLook {
            words: busy.words,
            button: busy
                .button
                .map(|(label, command)| (label, Act::new(Rc::new(command), Route::Own))),
        });
        Some(RowLook { busy, ended: false })
    }
}

/// How the row or the cell of an item draws what the app described.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Apart {
    /// As it is.
    #[default]
    No,
    /// Fainter.
    Faint,
    /// Fainter, with a chip over it that says what is being done.
    Busy,
    /// Fainter, and taking nothing the person does: its item is gone, and
    /// its place kept while the rows hold still.
    Ended,
}

impl Apart {
    pub(super) fn opacity(self) -> f32 {
        if self == Apart::No { 1.0 } else { FAINT }
    }
}

/// How an item that is not as the rest is shown: fainter, and busy where it
/// has words.
#[derive(Clone)]
pub(crate) struct RowLook {
    pub(crate) busy: Option<BusyLook>,
    /// Whether the app no longer has the item.
    ended: bool,
}

impl RowLook {
    /// The row of an item that the app no longer has.
    pub(crate) fn ended() -> RowLook {
        RowLook { busy: None, ended: true }
    }

    pub(crate) fn apart(&self) -> Apart {
        match (&self.busy, self.ended) {
            (_, true) => Apart::Ended,
            (Some(_), false) => Apart::Busy,
            (None, false) => Apart::Faint,
        }
    }

    /// The chip over an item that is busy.
    pub(crate) fn chip(&self) -> Option<Rc<Node>> {
        self.busy.as_ref().map(chip)
    }
}

/// What a busy item says, and its button.
#[derive(Clone)]
pub(crate) struct BusyLook {
    pub(crate) words: Text,
    pub(crate) button: Option<(Text, Act)>,
}
