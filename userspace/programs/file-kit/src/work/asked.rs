// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work that a window asked docd for and that has not ended: what it is,
//! which rows it is about, and what the window does once it ends.
//!
//! What docd says of each job, how far it is and what is in its way, comes
//! to every window in the list of [`jobs`](super::Docd::jobs).
//! Here is only what this window knows beside that.

use dukui::prelude::*;
use file_work::ask::{Doing, End};
use file_work::plan::{Act, Item as Planned};
use file_work::said::Why;

use crate::content::Draft;
use crate::names::Name;
use crate::places::{Places, Where};
use crate::work::{Jobs, words};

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
    /// The file that it makes another of, which goes once this is done.
    pub draft: Option<Draft>,
    /// Whether it puts versions from before back, for which what is there
    /// now makes room with no question.
    pub makes_room: bool,
    /// Whether it moves files that were cut and are on the clipboard until
    /// docd has taken it.
    pub cut: bool,
    /// What the window did before, of which this is the rest: both are said
    /// once this is done.
    pub before: Option<Text>,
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
    /// These files, whose items say nothing of where they go, go into the
    /// folder it made, which the person then gives a name.
    Fill(Vec<Planned>),
}

impl Asked {
    /// Work that does `act` with `items`, asked for in `place`.
    #[must_use]
    pub fn new(act: &Act, items: &[Planned], place: Where) -> Asked {
        let doing = Doing::of(act, items);
        Asked {
            doing,
            place,
            rows: Vec::new(),
            then: Then::Rest,
            job: None,
            administrator: false,
            draft: None,
            makes_room: false,
            cut: false,
            before: None,
        }
    }

    /// Work that puts `versions` from before back to where they were, asked
    /// for in `place`. docd copies them.
    #[must_use]
    pub fn returning(versions: &[Planned], place: Where) -> Asked {
        Asked { makes_room: true, ..Asked::new(&Act::PutBack, versions, place) }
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

    /// The same, which makes a file of `draft`.
    #[must_use]
    pub fn drafted(self, draft: Draft) -> Asked {
        Asked { draft: Some(draft), ..self }
    }

    /// The same, which moves what was `cut`, if it was.
    #[must_use]
    pub fn of_cut(self, cut: bool) -> Asked {
        Asked { cut, ..self }
    }

    /// The same, which is the rest of what the window did `before`, as that
    /// says.
    #[must_use]
    pub fn after(self, before: Text) -> Asked {
        Asked { before: Some(before), ..self }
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

    /// The same once more, as an administrator.
    #[must_use]
    pub fn by_administrator(self) -> Asked {
        Asked { job: None, administrator: true, ..self }
    }

    /// Whether something was left out of it, as `end` says, that an
    /// administrator could do.
    #[must_use]
    pub fn needs_administrator(&self, end: &End) -> bool {
        !self.administrator && end.left.iter().any(|left| left.why == Why::Denied)
    }

    /// What the window says at its bottom of work that ended as `end` says.
    /// None where the person sees all of it.
    #[must_use]
    pub fn said(&self, end: &End, places: &Places) -> Option<Text> {
        let done = words::ended_here(&self.doing, end, places)?;
        Some(match &self.before {
            Some(before) => t!("file-kit-ended-after", before = before.clone(), done = done),
            None => done,
        })
    }

    /// Whether its rows stay where they are, dimmed, until it is done with
    /// them: what is deleted for good is there as long as it is on the
    /// drive.
    #[must_use]
    pub fn deletes(&self) -> bool {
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

    /// The number of the work that was asked for last, or 0.
    #[must_use]
    pub fn last(&self) -> u64 {
        self.next
    }

    /// The work with the number `number` is in docd's list as `job`.
    pub fn began(&mut self, number: u64, job: u64) {
        if let Some((_, asked)) = self.all.iter_mut().find(|(other, _)| *other == number) {
            asked.job = Some(job);
        }
    }

    /// Whether files are to leave the clipboard, now that docd has taken the
    /// work with the number `number`. It says so once.
    pub fn takes_cut(&mut self, number: u64) -> bool {
        let work = self.all.iter_mut().find(|(other, _)| *other == number);
        work.is_some_and(|(_, asked)| std::mem::take(&mut asked.cut))
    }

    /// Something else was put on the clipboard: it stays there, whatever docd
    /// takes from now on.
    pub fn clipboard_changed(&mut self) {
        self.all.iter_mut().for_each(|(_, asked)| asked.cut = false);
    }

    /// Whether docd has yet to take work that moves what was cut.
    #[must_use]
    pub fn moves_cut(&self) -> bool {
        self.all().any(|asked| asked.cut)
    }

    /// The job that the window with the work opens for, if it does, now that
    /// the work with the number `number` takes a while. For files that go,
    /// their rows say so, and there is nothing to choose. The list of `jobs`
    /// comes by itself, and may already say that this one is over.
    pub fn opens_window_for(&self, number: u64, jobs: &Jobs) -> Option<u64> {
        let (_, asked) = self.all.iter().find(|(other, _)| *other == number)?;
        let goes = matches!(asked.doing.act, Act::Delete | Act::Empty | Act::Trash);
        asked.job.filter(|job| !goes && !jobs.is_off(*job))
    }

    /// Whether what is there under the names that the work with the number
    /// `number` needs makes room with no question.
    #[must_use]
    pub fn makes_room(&self, number: u64) -> bool {
        self.all.iter().any(|(other, asked)| *other == number && asked.makes_room)
    }

    /// The work with the number `number` ended, whichever way.
    pub fn ended(&mut self, number: u64) -> Option<Asked> {
        let at = self.all.iter().position(|(other, _)| *other == number)?;
        Some(self.all.remove(at).1)
    }

    /// All of it.
    pub fn all(&self) -> impl Iterator<Item = &Asked> {
        self.all.iter().map(|(_, asked)| asked)
    }

    /// The work that deletes for good and goes on.
    pub fn deleting(&self) -> impl Iterator<Item = &Asked> {
        self.all().filter(|asked| asked.deletes())
    }
}

#[cfg(test)]
mod tests {
    use file_work::ask::{Doing, End, Row, State};
    use file_work::plan::{Act, Moment};
    use file_work::said::{Checked, Ended, How, Left, Why};

    use super::{Asked, Working};
    use crate::places::Where;
    use crate::work::{Jobs, JobsNews};

    fn asked(act: &Act) -> Asked {
        Asked::new(act, &[], Where::Folder("/users/dana".into()))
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
        let left = vec![Left { path: "/system/a".into(), to: None, why, entry: None }];
        End { act: None, ended, left, made: Vec::new(), went: Vec::new() }
    }

    #[test]
    fn a_copy_has_a_window_and_files_that_go_say_so_in_their_rows() {
        let jobs = Jobs::default();
        let mut working = Working::default();
        let copy = working.add(asked(&Act::Copy));
        working.began(copy, 7);
        assert_eq!(working.opens_window_for(copy, &jobs), Some(7));
        for (act, job) in [(Act::Trash, 8), (Act::Delete, 9), (Act::Empty, 10)] {
            let number = working.add(asked(&act));
            working.began(number, job);
            assert_eq!(working.opens_window_for(number, &jobs), None, "{act:?}");
        }
        assert!(working.ended(copy).is_some());
        assert_eq!(working.opens_window_for(copy, &jobs), None, "it ended in this moment");
    }

    #[test]
    fn no_window_opens_for_a_copy_that_is_off_the_list() {
        let mut jobs = Jobs::default();
        let mut working = Working::default();
        let copy = working.add(asked(&Act::Copy));
        working.began(copy, 7);
        let row = Row {
            doing: Doing { id: 7, ..asked(&Act::Copy).doing },
            back: false,
            administrator: false,
            check: false,
            began: Moment(0, 0),
            state: State::Running,
            progress: None,
            left: 0,
        };
        jobs.hear(JobsNews::Row(Box::new(row)));
        assert_eq!(working.opens_window_for(copy, &jobs), Some(7));
        jobs.hear(JobsNews::Off(7));
        assert_eq!(working.opens_window_for(copy, &jobs), None);
    }

    #[test]
    fn what_was_cut_is_docd_s_from_when_it_takes_the_work() {
        let mut working = Working::default();
        let copy = working.add(asked(&Act::Copy));
        assert!(!working.moves_cut() && !working.takes_cut(copy));
        let moves = working.add(asked(&Act::Move).of_cut(true));
        assert!(working.moves_cut());
        assert!(working.takes_cut(moves) && !working.takes_cut(moves), "it leaves once");
        assert!(!working.moves_cut());
        let moves = working.add(asked(&Act::Move).of_cut(true));
        working.clipboard_changed();
        assert!(!working.takes_cut(moves), "what was cut since stays");
    }

    #[test]
    fn an_administrator_is_asked_once_for_what_was_denied() {
        let copy = asked(&Act::Copy);
        assert!(copy.needs_administrator(&end(Why::Denied)));
        assert!(!copy.needs_administrator(&end(Why::Unreadable)));
        assert!(!copy.by_administrator().needs_administrator(&end(Why::Denied)));
    }
}
