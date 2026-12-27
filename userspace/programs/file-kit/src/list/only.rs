// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a list shows of its folder: hidden files or none, and in a chooser
//! only what the person may choose there.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use finding::class::Class;
use finding::order::is_in_name;
use finding::question::Question;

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
    /// What fits what was typed, folders like files.
    Fitting(Arc<Question>),
}

impl Only {
    /// What fits `typed`, or everything if that is nothing.
    #[must_use]
    pub fn fitting(typed: &str) -> Only {
        let question = Question::read(typed);
        if question.is_empty() { Only::All } else { Only::Fitting(Arc::new(question)) }
    }

    /// Whether `item` is one of them.
    #[must_use]
    pub fn shows(&self, item: &Item) -> bool {
        match self {
            Only::All => true,
            Only::Folders => item.is_folder(),
            Only::Endings(endings) => {
                item.is_folder() || endings.iter().any(|ending| ends(&item.name, ending))
            }
            Only::Fitting(question) => fits(item, question),
        }
    }
}

/// Whether `item` fits `question`, as far as is known of it.
fn fits(item: &Item, question: &Question) -> bool {
    let class = if item.is_folder() { Class::Folder } else { Class::of(&item.name) };
    let changed = item.facts.as_ref().map_or(0, |facts| facts.modified.0);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let fits = question.fits(i64::try_from(now).unwrap_or(i64::MAX));
    let size = item.size().unwrap_or(0);
    is_in_name(&item.name, question) && fits.holds((class, size, changed), || &item.name)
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
    use std::sync::Arc;

    use super::{Only, ends};
    use crate::kinds;
    use crate::list::{Item, What};

    fn file(name: &str) -> Item {
        Item {
            key: name.into(),
            name: name.into(),
            what: What::File,
            kind: kinds::of(name, What::File, None),
            hidden: false,
            facts: None,
            inside: None,
            trashed: None,
            opened: None,
            found: None,
            sort_key: Arc::from([]),
        }
    }

    #[test]
    fn what_is_typed_leaves_out_what_does_not_fit() {
        let shown = |typed: &str| {
            let only = Only::fitting(typed);
            let names = ["Tax 2026.ods", "taxi.jpg", "notes.txt"];
            names.into_iter().filter(|name| only.shows(&file(name))).collect::<Vec<_>>()
        };
        assert_eq!(shown(" "), ["Tax 2026.ods", "taxi.jpg", "notes.txt"]);
        assert_eq!(shown("tax"), ["Tax 2026.ods", "taxi.jpg"]);
        assert_eq!(shown("tax -taxi"), ["Tax 2026.ods"]);
        assert_eq!(shown("kind:picture"), ["taxi.jpg"]);
    }

    #[test]
    fn an_ending_is_what_follows_a_dot() {
        assert!(ends("duke.JPG", "jpg"));
        assert!(ends("notes.tar.gz", "tar.gz") && ends("notes.tar.gz", "gz"));
        assert!(!ends("jpg", "jpg") && !ends("ajpg", "jpg") && !ends("é", "a.b"));
    }
}
