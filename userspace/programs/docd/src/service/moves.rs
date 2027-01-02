// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file that a program has moved, renamed or put back out of the Trash
//! (ADR 1250).
//!
//! A thread sees first whether that can be, and has nobody change the file
//! from then on ([`Hands::begin_move`](crate::hands::Hands::begin_move)). A
//! job does it, as it does whatever moves files, so that it is in the
//! history and can be undone, and a file goes to another drive only once its
//! copy is whole. A question that the job has is no question for the person:
//! it is why the program is refused.
//!
//! Then the app's numbers have the new place, the earlier versions follow,
//! and the program hears of it.

use file_work::apps::{self, Refused};
use file_work::ask::{Answer, End};
use file_work::names::{Names, stem_and_ending};
use file_work::plan::{Act, Item, Word};
use file_work::said::{Report, Why};
use file_work::{is_plain, join, split};

use super::apps::{Asker, Not};
use super::{Does, Service};
use crate::desk::Open;
use crate::handing::{Given, theirs};
use crate::hands::{Entry, Found};
use crate::jobs::For;
use crate::tasks::{Moves, Task};
use crate::versions::{Follow, Moved};
use crate::who::Who;

/// A file that is on its way.
#[derive(Debug)]
pub(super) struct Moving {
    /// The program that asked for it.
    who: Who,
    /// What an app has the file by; none for a program outside a sandbox.
    found: Option<Found>,
    /// What it has the folder by that the file goes to, if it is another one.
    into: Option<Found>,
    /// Where it is and where it goes.
    moves: Moves,
    /// Why it does not go there after all.
    why: Option<Why>,
}

impl Service {
    /// Has a file moved to `folder`, renamed to `name`, or both.
    pub(super) fn moves(
        &mut self,
        asker: Asker,
        who: &Who,
        file: &str,
        name: Option<String>,
        folder: Option<String>,
    ) -> Result<(), Not> {
        let is_app = who.app().is_some();
        let found = is_app.then(|| self.apps.found(who, file)).transpose()?;
        let from = match &found {
            Some(found) => theirs_to_move(found)?,
            None => plain(file)?,
        };
        let into = match (&folder, is_app) {
            (Some(folder), true) => Some(self.apps.found(who, folder)?),
            _ => None,
        };
        if into.as_ref().is_some_and(|into| !into.entry.folder || !into.entry.change) {
            return Err(Refused::NotYours.into());
        }
        let (here, old) = split(&from).ok_or(Refused::NotAllowed)?;
        let there = match (&into, folder) {
            (Some(into), _) => into.place(),
            (None, Some(folder)) => plain(&folder)?,
            (None, None) => here.to_owned(),
        };
        let name = name.unwrap_or_else(|| old.to_owned());
        if name != old {
            let is_sound = Names::Any.check(&name).is_ok() && !name.contains(char::is_control);
            if !is_sound {
                return Err(Refused::Failed(Why::Name).into());
            }
            // By its ending a file is opened with a program, and one that
            // begins with a full stop is not seen: neither is an app's to
            // change.
            let is_other_kind = stem_and_ending(&name).1 != stem_and_ending(old).1;
            if is_app && (name.starts_with('.') || is_other_kind) {
                return Err(Refused::NotAllowed.into());
            }
        }
        let to = join(&there, &name);
        let moves = Moves { from: from.clone(), to: to.clone(), back: false };
        let moving = Moving { who: who.clone(), found, into, moves: moves.clone(), why: None };
        if from == to {
            // It is where it is to be.
            let given = self.is_at(&moving).ok_or(Refused::NotYours)?;
            return self.task(asker, Task::Moved(Vec::new(), Some(given)));
        }
        self.task(asker, Task::Move(moves))?;
        self.apps.to_move.insert(asker, moving);
        Ok(())
    }

    /// Has a file put back that is in the Trash.
    pub(super) fn puts_back(&mut self, asker: Asker, who: &Who, file: &str) -> Result<(), Not> {
        let found = who.app().map(|_| self.apps.found(who, file)).transpose()?;
        let to = match &found {
            Some(found) => theirs_to_move(found)?,
            None => plain(file)?,
        };
        let moves = Moves { from: String::new(), to: to.clone(), back: true };
        self.task(asker, Task::PutBack(to))?;
        let moving = Moving { who: who.clone(), found, into: None, moves, why: None };
        self.apps.to_move.insert(asker, moving);
        Ok(())
    }

    /// Goes on once a thread saw whether a file can be moved.
    pub(super) fn may_move(&mut self, asker: Asker, moves: Result<Moves, Refused>) {
        self.close(asker.0, asker.1);
        let Some(moving) = self.apps.to_move.remove(&asker) else {
            // Nobody waits for it any more.
            if let Ok(moves) = moves {
                self.apps.common.hands.is_moved(&moves.from, None);
            }
            return;
        };
        let moves = match moves {
            Ok(moves) => moves,
            Err(why) => return self.tell_app(asker, apps::Answer::Refused(why)),
        };
        let folder = |path| split(path).map(|(folder, _)| folder);
        let (act, item) = match &moves {
            // To where docd saw that it may go, whatever its note says later.
            Moves { from, to, back: true } => (Act::PutBack, Item::going(from, to)),
            Moves { from, to, .. } if folder(from) == folder(to) => {
                (Act::Rename, Item::going(from, to))
            }
            Moves { from, to, .. } => (Act::Move, Item::going(from, to)),
        };
        let mut order = self.items(act, vec![item]);
        order.plan.through_none = moving.who.app().is_some();
        match self.has_room().and_then(|()| self.work(asker, order, For::New)) {
            Ok(number) => {
                self.apps.moves.insert(number, Moving { moves, ..moving });
            }
            Err(_) => {
                self.apps.common.hands.is_moved(&moves.from, None);
                self.tell_app(asker, apps::Answer::Refused(Refused::TooMany));
            }
        }
    }

    /// Whether the job `number` moves a file for a program.
    pub(super) fn is_moving(&self, number: u64) -> bool {
        self.apps.moves.contains_key(&number)
    }

    /// Whether the request `asker` waits for a file to be moved.
    pub(super) fn waits_for_move(&self, asker: Asker) -> bool {
        let mut jobs = self.apps.moves.keys().filter_map(|number| self.jobs.get(*number));
        jobs.any(|job| job.asker == Some(asker))
    }

    /// Takes that the job `number`, which moves a file for a program, has a
    /// question: it is stopped.
    pub(super) fn halts(&mut self, number: u64, report: &Report) {
        let why = match report {
            Report::Clashes { .. } => Why::Taken,
            Report::Held { why, .. } => why.clone(),
            Report::Before(limits) if limits.too_large_of > 0 => Why::TooLarge,
            Report::Before(limits) if limits.renamed_of > 0 => Why::Name,
            _ => Why::Full,
        };
        if let Some(moving) = self.apps.moves.get_mut(&number) {
            moving.why.get_or_insert(why);
        }
        if let Some(job) = self.jobs.get_mut(number)
            && !std::mem::replace(&mut job.stopping, true)
        {
            self.does.push(Does::Tell { job: number, word: Word::Stop });
        }
    }

    /// Refuses the program for which the job `number` was to move a file.
    /// The job may go on later, and is known then for what it is.
    pub(super) fn does_not_move(&mut self, number: u64, why: Refused) {
        let Some(moving) = self.apps.moves.get(&number) else { return };
        self.apps.common.hands.is_moved(&moving.moves.from, None);
        let asker = self.jobs.get_mut(number).and_then(|job| job.asker.take());
        self.answer_last(asker, Answer::App(apps::Answer::Refused(why)));
    }

    /// Takes that there is no job `number` any more.
    pub(super) fn is_no_move(&mut self, number: u64) {
        if let Some(moving) = self.apps.moves.remove(&number) {
            self.apps.common.hands.is_moved(&moving.moves.from, None);
        }
    }

    /// Takes that the job ended that was to move a file, and `moved` this.
    pub(super) fn moved(
        &mut self,
        moving: Moving,
        asker: Option<Asker>,
        moved: Vec<Moved>,
        end: End,
    ) {
        let Moves { from, to, back } = &moving.moves;
        let common = &self.apps.common;
        let is_there = moved.iter().any(|moved| moved.to == *to);
        if is_there && !back {
            if let Some(app) = moving.who.app() {
                common.hands.follow(&app.key, from, to);
            }
            common.recents.follow(from, to);
        }
        // Whoever waits to change it finds it at its new place from now on.
        common.hands.is_moved(from, (is_there && !back).then_some(to));
        let Some(asker) = asker else {
            return self.does.push(Does::Follow(Follow::Did(moved)));
        };
        self.close(asker.0, asker.1);
        let answer = if is_there {
            let given = if *back { Some(None) } else { self.is_at(&moving).map(Some) };
            match given {
                // The request waits for a thread again.
                Some(given) if self.open(asker.0, asker.1, Open::Looks).is_ok() => {
                    let (conn, id) = asker;
                    return self.does.push(Does::Task {
                        conn,
                        id,
                        task: Task::Moved(moved, given),
                    });
                }
                Some(_) => Refused::TooMany,
                // It was taken back meanwhile.
                None => Refused::NotYours,
            }
        } else {
            let left = end.left.into_iter().next().map(|left| left.why);
            let stopped = || Why::Other("the work was stopped".into());
            Refused::Failed(moving.why.or(left).unwrap_or_else(stopped))
        };
        if !moved.is_empty() {
            self.does.push(Does::Follow(Follow::Did(moved)));
        }
        self.tell_app(asker, apps::Answer::Refused(answer));
    }

    /// What the program has of a file that is where it was to go.
    fn is_at(&self, moving: &Moving) -> Option<Given> {
        let (now, to) = (self.now.wall, &moving.moves.to);
        let Some((app, found)) = moving.who.app().zip(moving.found.as_ref()) else {
            let entry = Entry {
                place: to.clone(),
                folder: false,
                change: true,
                along: Vec::new(),
                used: now,
                copy: false,
                in_place: false,
                goes: false,
            };
            return theirs(vec![(entry, String::new())]).pop();
        };
        // By the folder that it is in, if the app has it by that.
        let number = match &moving.into {
            Some(into) if found.entry.folder => into.number,
            _ => found.number,
        };
        let entry = self.apps.common.hands.use_again(app, number, now)?;
        let beneath = to.strip_prefix(&entry.place)?.trim_start_matches('/').to_owned();
        Some(Given::of(Some(number), entry, beneath, true))
    }
}

/// The place of a file that an app may move: not one that it may only read,
/// that docd copied for it, or that is the very folder it was handed.
fn theirs_to_move(found: &Found) -> Result<String, Refused> {
    let entry = &found.entry;
    let is_itself = entry.folder && found.beneath.is_empty();
    match entry.change {
        true if !entry.copy && !is_itself => Ok(found.place()),
        true => Err(Refused::NotAllowed),
        false => Err(Refused::NotYours),
    }
}

fn plain(path: &str) -> Result<String, Not> {
    if is_plain(path) { Ok(path.to_owned()) } else { Err(file_work::ask::Refusal::Words.into()) }
}
