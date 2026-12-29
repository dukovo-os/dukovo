// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What jobs say, and how they end.

use std::collections::{BTreeSet, HashSet};

use file_work::ask::{Answer, End, Refusal, Went};
use file_work::lines::ROWS_BYTES;
use file_work::plan::{Act, Plan, Step, Word};
use file_work::said::{Checked, Ended, How, Left, Report, Why};
use file_work::split;

use super::{Does, RENEW_WITHIN, Service};
use crate::desk::Conn;
use crate::history::Done;
use crate::jobs::{For, Halted, Job, Order, Stage};
use crate::records::{Loaded, Note};
use crate::sharing::Touched;
use crate::versions::{Follow, Moved};

impl Service {
    pub(super) fn report(&mut self, number: u64, report: Report) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        if job.stage != Stage::Alive {
            return;
        }
        let halts = matches!(
            report,
            Report::Before(_)
                | Report::Held { .. }
                | Report::Clashes { more: false, .. }
                | Report::Locked { .. }
        );
        if halts && self.is_moving(number) {
            return self.halts(number, &report);
        }
        let Some(job) = self.jobs.get_mut(number) else { return };
        match report {
            Report::On(disks) => job.disks = Some(disks.into_iter().collect()),
            Report::Kept(path) => {
                if self.is_moving(number) {
                    self.does_not_move(number, file_work::apps::Refused::NotAllowed);
                    self.drop_job(number);
                } else if let Some(job) = self.drop_job(number) {
                    self.answer_last(job.asker, Answer::Refused(Refusal::Kept(path)));
                }
                return;
            }
            Report::Before(limits) => job.halted = Some(Halted::Before(Box::new(limits))),
            Report::Progress(progress) => job.progress = Some(progress),
            Report::Named { path, to, sum } => {
                if job.order.is_some() {
                    job.named.push((path.clone(), to.clone(), sum));
                }
                if job.noted.is_some() {
                    let note = Note::Named { path, to, sum };
                    self.does.push(Does::Note { job: number, note });
                }
                return;
            }
            Report::Clashes { rows, more } => {
                job.clashes.extend(rows);
                if !more {
                    job.halted = Some(Halted::Clashes);
                }
            }
            Report::Held { why, path, by_itself } => {
                job.halted = Some(Halted::Held { why, path, by_itself });
            }
            Report::Locked { path, wrong } => {
                if let Some(password) = job.password.clone().filter(|_| !wrong) {
                    let word = Word::Password(password);
                    self.does.push(Does::Tell { job: number, word });
                    return;
                }
                job.halted = Some(Halted::Locked { path, wrong });
            }
            Report::Going => {
                job.halted = None;
                job.clashes = Vec::new();
            }
            Report::Steps(steps) => {
                if job.noted.is_some() {
                    let note = Note::Did(steps.clone());
                    self.does.push(Does::Note { job: number, note });
                }
                job.steps.extend(steps);
                return;
            }
            Report::Rest(steps) => return job.rest.extend(steps),
            Report::Left(left) => return job.left.extend(left),
            Report::Folder { rows, .. } => {
                let more = rows.more;
                return self.looked(number, Answer::Folder(rows), more);
            }
            Report::NoFolder { why, .. } => {
                return self.looked(number, Answer::NoFolder(why), false);
            }
            Report::Ended(ended) => return self.ended(number, ended),
        }
        if halts {
            // It heard no word to hold still since it halted.
            job.holds = false;
            self.show(number);
        }
        self.changed.insert(number);
    }

    /// Passes on what is in a folder to whoever waits the longest: a job
    /// answers in turn.
    fn looked(&mut self, number: u64, answer: Answer, more: bool) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        let For::Look { conn, waits, .. } = &mut job.is_for else { return };
        let conn = *conn;
        let Some(&(id, _)) = waits.front() else { return };
        if !more {
            waits.pop_front();
        }
        let Some(id) = id else { return };
        self.answer(conn, id, answer);
        if !more {
            self.close(conn, id);
        }
    }

    fn ended(&mut self, number: u64, ended: Ended) {
        let ending = self.ending.is_some();
        let Some(job) = self.jobs.get_mut(number) else { return };
        if let For::Look { conn, waits, .. } = &mut job.is_for {
            // Its time was over as somebody asked: the prompt opens again.
            let (conn, waits) = (*conn, std::mem::take(waits));
            self.jobs.remove(number);
            for (id, folder) in waits {
                if let Some(id) = id {
                    self.look(conn, id, folder);
                }
            }
            return;
        }
        let is_done = ended.how == How::Done;
        if job.noted.is_some() && (is_done || !ending) {
            self.does.push(Does::Forget { job: number });
        }
        job.order = None;
        job.clashes = Vec::new();
        job.halted = None;
        job.stopping = false;
        let touched = Touched::of(&job.doing.act, &job.steps);
        self.does.extend(touched.map(Does::Shared));
        // An act keeps the number of the job that did it first. What an undo
        // did is done again, and not undone.
        let act = match &job.is_for {
            For::Undo(_) => None,
            For::Redo(done) => Some(done.doing.id),
            _ => Some(number),
        };
        let act = act.filter(|_| !job.steps.is_empty());
        let (went, made) = match &job.asker {
            Some(_) => made(&job.steps, &job.items),
            None => (Vec::new(), Vec::new()),
        };
        let follows = job.went();
        let moved: Vec<Moved> = job.steps.iter().filter_map(Moved::by).collect();
        let moving = self.apps.moves.remove(&number);
        let mut bytes = 0;
        let fits = |left: &&Left| {
            bytes += Left::size(left);
            bytes <= ROWS_BYTES / 2
        };
        let left = job.left.iter().take(End::SHOWN).take_while(fits).cloned().collect();
        let end = End { act, ended, left, made, went };
        let bare = End { left: Vec::new(), made: Vec::new(), went: Vec::new(), ..end.clone() };
        let stays = bare.ended.left > 0 && job.is_seen() && moving.is_none();
        if let Some(progress) = &mut job.progress {
            progress.now = None;
        }
        job.stage = Stage::Ended(Box::new(bare));
        let asker = job.asker.take();
        self.changed.insert(number);
        self.remember(number, is_done);
        self.make_room(number);
        if stays {
            self.show_to(number, asker);
        }
        self.does.extend(follows.map(Does::Follow));
        if let Some(moving) = moving {
            self.moved(moving, asker, moved, end);
        } else {
            if !moved.is_empty() {
                self.does.push(Does::Follow(Follow::Did(moved)));
            }
            self.answer_last(asker, Answer::Ended(Box::new(end)));
        }
        if !stays {
            self.tell_rows();
            self.take_off(number);
        }
    }

    /// Has undo and redo know what the job `number` did.
    fn remember(&mut self, number: u64, is_done: bool) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        let steps = std::mem::take(&mut job.steps);
        let rest = if is_done { Vec::new() } else { std::mem::take(&mut job.rest) };
        // What was put back may have other numbers than the acts before and
        // after it know.
        let places: BTreeSet<String> = if job.is_back() {
            steps.iter().map(|step| step.paths().0.to_owned()).collect()
        } else {
            BTreeSet::new()
        };
        self.history.worked_in(&places, self.now.wall);
        let files = self.history.at(&places);
        match &job.is_for {
            For::Undo(done) => {
                if !steps.is_empty() {
                    self.history.undid(done.with(steps, false));
                }
                if !rest.is_empty() {
                    self.history.redid(done.with(rest, true));
                }
            }
            For::Redo(done) => {
                if !steps.is_empty() {
                    self.history.redid(done.with(steps, false));
                }
                if !rest.is_empty() {
                    self.history.undid(done.with(rest, true));
                }
            }
            For::New if !steps.is_empty() => {
                self.history.did(Done::new(job.doing.clone(), job.administrator, steps));
            }
            _ => return,
        }
        self.back_changed = true;
        if !files.is_empty() {
            self.renews = Some(self.now.tick + RENEW_WITHIN);
            self.does.push(Does::Renew(files.into_iter().collect()));
        }
    }

    /// Has the jobs go on for which a drive was full, if the job `number`
    /// deleted something there.
    fn make_room(&mut self, number: u64) {
        let Some(job) = self.jobs.get(number) else { return };
        if !matches!(job.doing.act, Act::Delete | Act::Empty) || job.is_back() {
            return;
        }
        let is_full = |other: &&Job| {
            matches!(other.halted, Some(Halted::Held { why: Why::Full, .. }))
                && !other.stopping
                && other.shares_with(job)
        };
        let full = self.jobs.iter().filter(is_full).map(|other| other.doing.id);
        self.does.extend(full.map(|job| Does::Tell { job, word: Word::Go }));
    }

    /// Has a job that is over in the list, and whoever asked for it know
    /// its number.
    fn show_to(&mut self, number: u64, asker: Option<(Conn, u32)>) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        if std::mem::replace(&mut job.shown, true) {
            return;
        }
        if let Some((conn, id)) = asker {
            self.answer(conn, id, Answer::Job(number));
        }
    }

    /// Takes that the process of a job is gone. One that did not say how it
    /// ended was cut off.
    pub(super) fn over(&mut self, number: u64) {
        let Some(job) = self.jobs.get_mut(number) else { return };
        if job.stage != Stage::Alive {
            return;
        }
        if !job.is_seen() {
            let nothing = Ended {
                how: How::Stopped,
                done: 0,
                of: 0,
                bytes: 0,
                stayed: 0,
                left: 0,
                not_kept: Vec::new(),
                checked: Checked::No,
            };
            return self.ended(number, nothing);
        }
        if self.is_moving(number) {
            let why = Why::Other("the work was cut off".into());
            self.does_not_move(number, file_work::apps::Refused::Failed(why));
        }
        let Some(job) = self.jobs.get_mut(number) else { return };
        job.stage = Stage::CutOff;
        job.goes_on = false;
        job.halted = None;
        job.clashes = Vec::new();
        (job.stopping, job.holds, job.disks) = (false, false, None);
        self.changed.insert(number);
        if job.noted.is_none() {
            let tick = self.now.tick;
            self.does.extend(super::write_down(job, tick));
        }
        self.show(number);
    }

    /// Has a job that was cut off go on, or takes away what it left half
    /// copied.
    pub(super) fn loaded(&mut self, number: u64, loaded: Option<Loaded>) {
        let leaves = self.leaves.remove(&number);
        let Some(job) = self.jobs.get_mut(number).filter(|job| job.stage == Stage::CutOff) else {
            return;
        };
        let Some(Loaded { order, steps }) = loaded.or_else(|| known(job)) else {
            // Nobody knows any more what it was to do.
            let asker = job.asker.take();
            let end = super::asked::nothing_done(job);
            self.does.push(Does::Forget { job: number });
            self.take_off(number);
            return self.answer_last(asker, Answer::Ended(Box::new(end)));
        };
        job.steps = steps;
        job.ledger.clone_from(&order.plan.ledger);
        job.through_none = order.plan.through_none;
        if leaves && job.is_back() {
            job.rest.clone_from(&order.steps);
        }
        if !leaves {
            job.stage = Stage::New;
            (job.goes_on, job.paused) = (true, false);
            job.began.1 = self.now.tick;
            job.order = Some(order.into());
            self.changed.insert(number);
            return;
        }
        let progress = job.progress.clone().unwrap_or_default();
        let mut end = super::asked::nothing_done(job).ended;
        (end.done, end.of, end.bytes) = (progress.done, progress.of, progress.bytes);
        let is_roots = job.administrator;
        self.ended(number, end);
        if !is_roots {
            let plan = Plan { going_on: false, clearing: true, ..order.plan };
            self.add(Order { plan, ..order }, For::Clear, None);
        }
    }
}

/// What the job was to do and did, as far as docd knows without a record: all
/// of it, if that could not be written.
fn known(job: &Job) -> Option<Loaded> {
    let mut order = Order::clone(job.order.as_deref()?);
    order.plan.going_on = true;
    for (path, to, sum) in &job.named {
        order.named(path, to, *sum);
    }
    Some(Loaded { order, steps: job.steps.clone() })
}

/// Where the first of `items` are now that `steps` moved, and the paths of the
/// first other things that they made or moved, but not what is in one of them.
fn made(steps: &[Step], items: &BTreeSet<String>) -> (Vec<Went>, Vec<String>) {
    /// From where to where a step moved something.
    fn went(step: &Step) -> Option<(&String, &String)> {
        match step {
            Step::Moved { from, to, .. }
            | Step::Found { from, to, .. }
            | Step::Trashed { from, at: to, .. }
            | Step::Back { at: from, path: to, .. } => Some((from, to)),
            _ => None,
        }
    }
    fn path(step: &Step) -> Option<&String> {
        match step {
            Step::Made { path, .. } | Step::New { path, .. } | Step::Back { path, .. } => {
                Some(path)
            }
            Step::Moved { to, .. } => Some(to),
            _ => None,
        }
    }
    let all: HashSet<&str> = steps.iter().filter_map(path).map(String::as_str).collect();
    let is_in_another = |path: &str| {
        let mut above = split(path);
        while let Some((folder, _)) = above {
            if all.contains(folder) {
                return true;
            }
            above = split(folder);
        }
        false
    };
    let mut bytes = 0;
    let mut fits = |more: usize| {
        bytes += more;
        bytes <= ROWS_BYTES / 2
    };
    let of_item = |step: &&Step| went(step).is_some_and(|(from, _)| items.contains(from));
    let (moved, others): (Vec<&Step>, Vec<&Step>) = steps.iter().partition(of_item);
    let moved = moved.into_iter().filter_map(went).take(End::SHOWN);
    let moved = moved.take_while(|(from, to)| fits(from.len() + to.len()));
    let moved = moved.map(|(from, to)| Went { from: from.clone(), to: to.clone() }).collect();
    let made = others.into_iter().filter_map(path).filter(|path| !is_in_another(path));
    let made = made.take(End::SHOWN).take_while(|path| fits(path.len())).cloned().collect();
    (moved, made)
}
