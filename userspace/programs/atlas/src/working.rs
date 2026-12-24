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
use file_kit::work::Jobs;
use file_work::ask::{Doing, End, State};
use file_work::plan::{Act, Item as Planned};
use file_work::said::Why;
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
    /// Whether an administrator is asked for it: no more can be done for
    /// what is refused then.
    pub administrator: bool,
    /// Whether the window with the work opened for it.
    shown: bool,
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
        Asked {
            doing,
            place,
            rows: Vec::new(),
            then: Then::Rest,
            job: None,
            administrator: false,
            shown: false,
        }
    }

    /// The same, which is about these rows of the place.
    #[must_use]
    pub fn of_rows(self, rows: Vec<Name>) -> Asked {
        Asked { rows, ..self }
    }

    /// The same, with `then` after it.
    #[must_use]
    pub fn followed_by(self, then: Then) -> Asked {
        Asked { then, ..self }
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
    fn shows_in_window(&self) -> bool {
        !matches!(self.doing.act, Act::Delete | Act::Empty | Act::Trash)
    }

    /// The same once more, as an administrator.
    #[must_use]
    pub fn as_administrator(self) -> Asked {
        Asked { job: None, administrator: true, ..self }
    }

    /// Whether something was left out of it, as `end` says, that an
    /// administrator could do.
    #[must_use]
    pub fn needs_administrator(&self, end: &End) -> bool {
        !self.administrator && end.left.iter().any(|left| left.why == Why::Denied)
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
    pub fn began(&mut self, number: u64, job: u64) {
        if let Some((_, asked)) = self.all.iter_mut().find(|(other, _)| *other == number) {
            asked.job = Some(job);
        }
    }

    /// Whether the window with the work is to open, as `jobs` stand: it does
    /// once for each that takes a while, and not over the trusted prompt or
    /// for one that ended in this moment.
    pub fn opens_window(&mut self, jobs: &Jobs) -> bool {
        let goes_on = |asked: &Asked| {
            let row = asked.job.and_then(|job| jobs.get(job));
            row.is_some_and(|row| !matches!(row.state, State::Asking | State::Ended(_)))
        };
        let due = |asked: &&mut Asked| !asked.shown && asked.shows_in_window() && goes_on(asked);
        let due = self.all.iter_mut().map(|(_, asked)| asked).filter(due);
        due.map(|asked| asked.shown = true).count() > 0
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

#[cfg(test)]
mod tests {
    use file_kit::places::Where;
    use file_kit::work::{Jobs, JobsNews};
    use file_work::ask::{Doing, End, Row, State};
    use file_work::plan::Act;
    use file_work::said::{Checked, Ended, How, Left, Why};

    use super::{Asked, Working};

    fn asked(act: &Act) -> Asked {
        Asked::new(act, &[], Where::Folder("/users/dana".into()))
    }

    fn jobs(act: Act, state: State) -> Jobs {
        let doing = Doing { id: 7, act, count: 1, first: "a".into(), from: None, to: None };
        let mut jobs = Jobs::default();
        jobs.hear(JobsNews::All(vec![Row {
            doing,
            back: false,
            administrator: false,
            check: false,
            began: Default::default(),
            state,
            progress: None,
            left: 0,
        }]));
        jobs
    }

    /// The end of a job that left one file out because of `why`.
    fn end(why: Why) -> End {
        let ended = Ended {
            how: How::Done,
            done: 0,
            of: 1,
            bytes: 0,
            stayed: 0,
            left: 1,
            not_kept: Vec::new(),
            checked: Checked::No,
        };
        let left = vec![Left { path: "/system/a".into(), to: None, why }];
        End { act: None, ended, left, made: Vec::new() }
    }

    #[test]
    fn the_window_with_the_work_opens_once_for_a_copy_that_takes_a_while() {
        let mut working = Working::default();
        let number = working.add(asked(&Act::Copy));
        let runs = jobs(Act::Copy, State::Running);
        assert!(!working.opens_window(&runs), "it is no job yet");
        working.began(number, 7);
        assert!(!working.opens_window(&jobs(Act::Copy, State::Asking)), "the prompt is open");
        assert!(!working.opens_window(&jobs(Act::Copy, State::Ended(Box::new(end(Why::Denied))))));
        assert!(working.opens_window(&runs));
        assert!(!working.opens_window(&runs), "the person may have closed it");
    }

    #[test]
    fn files_that_go_say_so_in_their_rows_and_open_no_window() {
        let mut working = Working::default();
        let number = working.add(asked(&Act::Delete));
        working.began(number, 7);
        assert!(!working.opens_window(&jobs(Act::Delete, State::Running)));
    }

    #[test]
    fn an_administrator_is_asked_once_for_what_was_denied() {
        let copy = asked(&Act::Copy);
        assert!(copy.needs_administrator(&end(Why::Denied)));
        assert!(!copy.needs_administrator(&end(Why::Unreadable)));
        assert!(!copy.as_administrator().needs_administrator(&end(Why::Denied)));
    }
}
