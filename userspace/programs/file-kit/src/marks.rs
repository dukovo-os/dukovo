// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small marks on a file's icon: that it is a link, that it cannot be
//! opened or changed, that others may use it, that it is a program from
//! elsewhere which nobody allowed yet.
//!
//! An icon has at most two of them ([`MOST`]), the ones that matter most for
//! what somebody is about to do. Each has words, for its tip and for a
//! screen reader.

use dukui::{Text, t};

use crate::kinds::Kind;
use crate::list::{Item, What};

/// The most marks an icon has.
pub const MOST: usize = 2;

/// A mark on an icon. The first in this order matters most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    /// It is a link: an arrow.
    Link,
    /// It is a link that leads nowhere: a warning.
    Broken,
    /// The person may not open it: a barred circle.
    Closed,
    /// It is a program that came from elsewhere, and nobody allowed it to
    /// run yet: an arrow down.
    Downloaded,
    /// The person may not change it: a lock.
    Locked,
    /// Others may use it, whom its access list names or who are at other
    /// computers of the network: people.
    Shared,
}

impl Mark {
    /// Its picture, by its name in the system's set.
    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Mark::Link => "emblem-symbolic-link",
            Mark::Broken => "dialog-warning",
            Mark::Closed => "dialog-blocked",
            Mark::Downloaded => "document-save",
            Mark::Locked => "emblem-locked",
            Mark::Shared => "emblem-shared",
        }
    }

    /// Its words: "Cannot be changed".
    #[must_use]
    pub fn words(self) -> Text {
        match self {
            Mark::Link => t!("file-kit-mark-link"),
            Mark::Broken => t!("file-kit-mark-broken"),
            Mark::Closed => t!("file-kit-mark-closed"),
            Mark::Downloaded => t!("file-kit-mark-downloaded"),
            Mark::Locked => t!("file-kit-mark-locked"),
            Mark::Shared => t!("file-kit-mark-shared"),
        }
    }
}

/// The marks of a row, the one that matters most first. All but that of a
/// link are there once the row was on the screen. `is_served` says whether it
/// is shared on the network, which nothing about the row itself says.
pub fn of(item: &Item, is_served: bool) -> impl Iterator<Item = Mark> + use<> {
    let link = (item.what == What::Link).then_some(Mark::Link);
    let broken = (item.kind == Kind::BrokenLink).then_some(Mark::Broken);
    let others = item.access().map(|access| {
        let may = access.may;
        [
            (!may.open).then_some(Mark::Closed),
            access.downloaded.then_some(Mark::Downloaded),
            // What cannot be opened needs no lock beside it.
            (may.open && !may.change).then_some(Mark::Locked),
            (access.shared || is_served).then_some(Mark::Shared),
        ]
    });
    link.into_iter().chain(broken).chain(others.into_iter().flatten().flatten()).take(MOST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::{Access, May};
    use crate::scratch::{facts, item};

    fn marks(what: What, access: Option<Access>) -> Vec<Mark> {
        let mut facts = facts(0, 0);
        facts.access = access;
        of(&item("a", what).with_facts(facts), false).collect()
    }

    #[test]
    fn an_icon_has_the_two_marks_that_matter_most() {
        let may = |open, change| May { open, change };
        let all = Access { may: may(false, false), shared: true, downloaded: true };
        assert_eq!(marks(What::Link, Some(all)), [Mark::Link, Mark::Closed]);
        assert_eq!(marks(What::File, Some(all)), [Mark::Closed, Mark::Downloaded]);
        let locked = Access { may: may(true, false), shared: true, downloaded: false };
        assert_eq!(marks(What::File, Some(locked)), [Mark::Locked, Mark::Shared]);
        let own = Access { may: may(true, true), ..Access::default() };
        assert_eq!(marks(What::Folder, Some(own)), []);
        let mut facts = facts(0, 0);
        facts.access = Some(own);
        let served = item("a", What::Folder).with_facts(facts);
        assert_eq!(of(&served, true).collect::<Vec<_>>(), [Mark::Shared]);
        assert_eq!(marks(What::Folder, None), [], "it was not on the screen yet");
        assert_eq!(marks(What::Link, None), [Mark::Link]);
    }
}
