// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work that a window asked docd for and that has not ended: what it is,
//! which rows it is about, and what the window does once it ends.
//!
//! What docd says of each job, how far it is and what is in its way, comes
//! to all windows in the list of jobs ([`Common`](crate::common::Common)).
//! Here is only what this window knows beside that.

use file_kit::names::Name;
use file_kit::places::Where;
use file_work::ask::Doing;
use file_work::plan::{Act, Item as Planned};
use file_work::split;

use crate::halves::Halves;

/// Work that was asked for.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    /// What it does, in the words of its end.
    pub doing: Doing,
    /// The place whose rows it is about.
    pub place: Where,
    /// Those rows.
    pub rows: Vec<Name>,
    /// What follows once it is done.
    pub then: Then,
    /// The number docd gave it, once it is in the list of jobs.
    pub job: Option<u64>,
}

/// What follows work that is done.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Then {
    /// Nothing: what it made is chosen, and the bar at the bottom offers to
    /// undo it.
    #[default]
    Rest,
    /// The person gives a name to what it made.
    Name,
    /// The files with these paths go into the folder it made, which the
    /// person then gives a name.
    Fill(Vec<String>),
}

impl Asked {
    /// Work that does `act` with `items`, asked for in `place`.
    #[must_use]
    pub fn new(act: &Act, items: &[Planned], place: Where) -> Asked {
        let first = items.first();
        let above = |path: &str| split(path).map(|(above, _)| above.to_owned());
        let to = first.and_then(|item| item.to.as_deref());
        let named = to.filter(|_| *act != Act::Rename).or(first.map(|item| item.path.as_str()));
        let doing = Doing {
            id: 0,
            act: act.clone(),
            count: items.len() as u64,
            first: named.and_then(split).map(|(_, name)| name.to_owned()).unwrap_or_default(),
            from: first.and_then(|item| above(&item.path)),
            to: to.and_then(|to| if *act == Act::Rename { Some(to.to_owned()) } else { above(to) }),
        };
        Asked { doing, place, rows: Vec::new(), then: Then::Rest, job: None }
    }

    /// Undoing what was done last, asked for in `place`.
    #[must_use]
    pub fn undoing(place: Where) -> Asked {
        Asked::new(&Act::Undo, &[], place)
    }

    /// Doing `doing` again, asked for in `place`.
    #[must_use]
    pub fn again(doing: Doing, place: Where) -> Asked {
        Asked { doing, ..Asked::undoing(place) }
    }

    /// Whether the window with the work opens for it when it takes a while.
    /// Files that go say so in their rows, and there is nothing to choose.
    #[must_use]
    pub fn shows_in_window(&self) -> bool {
        !matches!(self.doing.act, Act::Delete | Act::Empty | Act::Trash)
    }

    /// Whether its rows stay where they are, dimmed, until it is done with
    /// them: what is deleted for good is there as long as it is on the
    /// drive.
    fn deletes(&self) -> bool {
        matches!(self.doing.act, Act::Delete | Act::Empty)
    }
}

/// The work that goes on.
#[derive(Debug, Default)]
pub struct Working {
    /// The next one's number.
    next: u64,
    all: Vec<(u64, Asked)>,
}

impl Working {
    /// Takes `asked` in, and gives the number docd's answers come with.
    pub fn add(&mut self, asked: Asked) -> u64 {
        self.next += 1;
        self.all.push((self.next, asked));
        self.next
    }

    /// The work with the number `number` is in docd's list as `job`.
    pub fn began(&mut self, number: u64, job: u64) -> Option<&Asked> {
        let (_, asked) = self.all.iter_mut().find(|(other, _)| *other == number)?;
        asked.job = Some(job);
        Some(asked)
    }

    /// The work with the number `number` ended, whichever way.
    pub fn ended(&mut self, number: u64) -> Option<Asked> {
        let at = self.all.iter().position(|(other, _)| *other == number)?;
        Some(self.all.remove(at).1)
    }

    /// Dims the rows of `halves` that are being deleted for good.
    pub fn mark(&self, halves: &mut Halves) {
        for (_, asked) in self.all.iter().filter(|(_, asked)| asked.deletes()) {
            for pane in halves.iter_mut().filter(|pane| *pane.place() == asked.place) {
                if let Some(rows) = pane.rows_mut() {
                    rows.begin_deleting(asked.job, asked.rows.iter().cloned());
                }
            }
        }
    }
}

impl Asked {
    /// Has the rows of `halves` that it did not delete stand as the others
    /// do.
    pub fn unmark(&self, halves: &mut Halves) {
        if self.deletes() {
            for pane in halves.iter_mut().filter(|pane| *pane.place() == self.place) {
                if let Some(rows) = pane.rows_mut() {
                    rows.end_deleting_of(&self.rows);
                }
            }
        }
    }
}
