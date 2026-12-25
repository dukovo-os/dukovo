// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What became of a file or folder that is no longer where it was: whether
//! it is in the Trash.

use file_work::ask::Trashed;
use file_work::is_in;
use file_work::plan::{Item, Moment};

use super::Docd;
use crate::list::local_time;

/// Something in the Trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thrown {
    /// Its path there.
    pub at: String,
    /// When it was put there, if the Trash says so.
    pub when: Option<Moment>,
}

impl Thrown {
    /// It as the item of a plan that puts it back.
    #[must_use]
    pub fn planned(&self) -> Item {
        Item::new(self.at.clone())
    }
}

impl Docd {
    /// What is in the Trash that was at `path`, or that this was in. When
    /// there are several, the last one that was put there.
    pub async fn thrown(&self, path: &str) -> Option<Thrown> {
        let of_path = |trashed: &Trashed| {
            trashed.from.as_deref().is_some_and(|from| from == path || is_in(path, from))
        };
        let trashed = self.trashed().await.ok()?.into_iter().filter(of_path);
        let last = trashed.max_by(|a, b| a.when.cmp(&b.when))?;
        Some(Thrown { at: last.at, when: last.when.as_deref().and_then(local_time) })
    }
}
