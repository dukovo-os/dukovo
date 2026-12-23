// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small marks on a file's icon: that it is a link, that it cannot be
//! opened or changed, that others may use it, that it is a program from the
//! network which nobody allowed yet.
//!
//! An icon has at most two of them ([`MOST`]), the ones that matter most for
//! what somebody is about to do. Each has words, for its tip and for a
//! screen reader.

use dukui::{Text, t};

use crate::list::Item;

/// The most marks an icon has.
pub const MOST: usize = 2;

/// A mark on an icon. The first in this order matters most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    /// It is a link: an arrow.
    Link,
    /// The person may not open it: a barred circle.
    Closed,
    /// It is a program that came from the network, and nobody allowed it to
    /// run yet: an arrow down.
    Downloaded,
    /// The person may not change it: a lock.
    Locked,
    /// Others whom its access list names may use it: people.
    Shared,
}

impl Mark {
    /// Its picture, by its name in the system's set.
    #[must_use]
    pub fn icon(self) -> &'static str {
        match self {
            Mark::Link => "emblem-symbolic-link",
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
            Mark::Closed => t!("file-kit-mark-closed"),
            Mark::Downloaded => t!("file-kit-mark-downloaded"),
            Mark::Locked => t!("file-kit-mark-locked"),
            Mark::Shared => t!("file-kit-mark-shared"),
        }
    }
}

/// The marks of a row, the one that matters most first. A row whose facts
/// are not there yet has none.
pub fn of(item: &Item) -> impl Iterator<Item = Mark> + use<> {
    let marks = item.facts.as_ref().map(|facts| {
        [
            facts.leads.is_some().then_some(Mark::Link),
            (!facts.may.open).then_some(Mark::Closed),
            facts.downloaded.then_some(Mark::Downloaded),
            // What cannot be opened needs no lock beside it.
            (facts.may.open && !facts.may.change).then_some(Mark::Locked),
            facts.shared.then_some(Mark::Shared),
        ]
    });
    marks.into_iter().flatten().flatten().take(MOST)
}
