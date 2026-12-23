// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the thread that reads a folder tells the window.

use std::sync::Arc;

use super::{Inside, Item, Phase};
use crate::names::Name;

/// One row that changed.
#[derive(Clone, Debug)]
pub(super) enum Change {
    /// It is there, as it is now.
    Here(Arc<Item>),
    /// It is there no longer.
    Gone(Name),
}

/// Something the thread found.
#[derive(Debug)]
pub(super) enum Told {
    /// These rows changed, and no others.
    Rows(Vec<Change>),
    /// These are all the rows there are.
    Whole(Vec<Arc<Item>>),
    /// What folders hold, as far as it was counted.
    Inside(Vec<(Name, Inside)>),
    /// The folder is so now.
    Phase(Phase),
    /// How many facts are there, of how many, while the order waits for
    /// them.
    Facts(usize, usize),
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
