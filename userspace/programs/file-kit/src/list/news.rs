// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the thread that reads a folder tells the window.

use std::collections::HashSet;
use std::sync::Arc;

use super::{Inside, Item, May, Phase};
use crate::drives::Room;
use crate::names::Name;
use crate::search::Progress;

/// One row that changed.
#[derive(Clone, Debug)]
pub(super) enum Change {
    /// It is there, as it is now.
    Here(Arc<Item>),
    /// It is there no longer.
    Gone(Name),
}

/// What is known of the folder itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct About {
    /// What the person may do in it.
    pub(super) may: May,
    /// The room on the drive it is on, if that says.
    pub(super) room: Option<Room>,
    /// Whether that is another computer's, or a phone's.
    pub(super) is_far: bool,
}

/// Something the thread found.
#[derive(Debug)]
pub(super) enum Told {
    /// These rows changed, and no others.
    Rows {
        /// The window's turn when the first of them was looked at
        /// ([`Line::turn`](super::line::Line::turn)).
        turn: u64,
        /// The rows.
        changes: Vec<Change>,
    },
    /// There are no rows but these: a thread that took the place of another
    /// does not know what that one told.
    Only(HashSet<Name>),
    /// What folders hold, as far as it was counted.
    Inside(Vec<(Name, Inside)>),
    /// The folder is so now.
    Phase(Phase),
    /// The folder itself is so now.
    About(About),
    /// How many facts are there, of how many, while the order waits for
    /// them.
    Facts(usize, usize),
    /// How far a search is.
    Search(Progress),
}

/// Something that was found about a folder, for [`Folder::hear`]. It costs
/// nothing to copy.
///
/// [`Folder::hear`]: super::Folder::hear
#[derive(Clone, Debug)]
pub struct News(pub(super) Arc<Told>);

impl PartialEq for News {
    /// Whether they are one piece of news, told once.
    fn eq(&self, other: &News) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<Told> for News {
    fn from(told: Told) -> News {
        News(Arc::new(told))
    }
}
