// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a list shows of its folder: hidden files or none, and in a chooser
//! only what the person may choose there.

use std::sync::Arc;

use super::Item;

/// What a list shows, hidden files apart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Only {
    /// Everything.
    #[default]
    All,
    /// Folders, and links to them.
    Folders,
    /// The same, and files whose names have one of these endings, which are
    /// without their dots. Capitals make no difference.
    Endings(Arc<[String]>),
}

impl Only {
    /// Whether `item` is one of them.
    #[must_use]
    pub fn shows(&self, item: &Item) -> bool {
        match self {
            Only::All => true,
            Only::Folders => item.is_folder(),
            Only::Endings(endings) => {
                item.is_folder() || endings.iter().any(|ending| ends(&item.name, ending))
            }
        }
    }
}

/// Whether the ending of the name `name` is `ending`, which is without its
/// dot. Capitals make no difference.
#[must_use]
pub fn ends(name: &str, ending: &str) -> bool {
    let at = name.len().checked_sub(ending.len());
    let parts = at.and_then(|at| name.split_at_checked(at));
    parts.is_some_and(|(before, end)| before.ends_with('.') && end.eq_ignore_ascii_case(ending))
}

/// All that a list goes by when it leaves something out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shows {
    /// Whether hidden files are shown.
    pub hidden: bool,
    /// Which of the others.
    pub only: Only,
}

impl Shows {
    /// Whether `item` is shown.
    pub fn item(&self, item: &Item) -> bool {
        (self.hidden || !item.hidden) && self.only.shows(item)
    }
}

#[cfg(test)]
mod tests {
    use super::ends;

    #[test]
    fn an_ending_is_what_follows_a_dot() {
        assert!(ends("duke.JPG", "jpg"));
        assert!(ends("notes.tar.gz", "tar.gz") && ends("notes.tar.gz", "gz"));
        assert!(!ends("jpg", "jpg") && !ends("ajpg", "jpg") && !ends("é", "a.b"));
    }
}
