// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window asks docd to do, and what becomes of it. What docd leaves
//! because the person may not goes once more as an administrator, who is
//! asked on the trusted prompt. Whatever happens, the disk is read again, so
//! the window shows what is so.

use dukui::prelude::*;
use file_kit::work::{Failure, Step, Told, words};
use file_work::ask::{End, Saying};
use file_work::plan::{Act, Item};
use file_work::said::Why;

use super::{Properties, PropertiesCommand, Subject};

/// What follows work that was done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum After {
    /// The disk is read again.
    Reread,
    /// The file has this path now.
    Renamed(String),
}

/// Work that docd has been asked for and has not ended.
#[derive(Debug)]
struct Pending {
    /// The number that its news is told apart by.
    number: u64,
    /// Its number in docd's list, once it has one.
    job: Option<u64>,
    /// It went again, as an administrator.
    again: bool,
    /// What is done once it ended well.
    after: After,
}

/// The work under way that was asked from the window.
#[derive(Debug, Default)]
pub(super) struct Work {
    /// How much work has been asked for, which numbers it.
    made: u64,
    /// What has not ended yet.
    pending: Vec<Pending>,
}

impl Work {
    /// Whether a new name is being given.
    pub(super) fn renames(&self) -> bool {
        self.pending.iter().any(|pending| matches!(pending.after, After::Renamed(_)))
    }
}

impl Properties {
    /// Asks docd to do `act` with `items`.
    pub(super) fn ask(
        &mut self,
        act: Act,
        items: Vec<Item>,
        after: After,
        cx: &mut Cx<Properties>,
    ) {
        let told = self.docd.act(act, items);
        self.follow_work(told, after, false, cx);
    }

    /// Asks docd for `work` and hears how it goes.
    fn follow_work(
        &mut self,
        told: Told<Step>,
        after: After,
        again: bool,
        cx: &mut Cx<Properties>,
    ) {
        self.trouble = None;
        self.work.made += 1;
        let number = self.work.made;
        self.work.pending.push(Pending { number, job: None, again, after });
        cx.stream(told, move |step| PropertiesCommand::Work(number, step));
    }

    /// docd told something of the work with the number `number`.
    pub(super) fn worked(&mut self, number: u64, step: Step, cx: &mut Cx<Properties>) {
        let Some(at) = self.work.pending.iter().position(|pending| pending.number == number) else {
            return;
        };
        match step {
            Step::Job(job) => {
                if let Some(pending) = self.work.pending.get_mut(at) {
                    pending.job = Some(job);
                }
                return;
            }
            // Nothing here takes a name that is there: the field says so
            // before it is asked for.
            Step::GoesOn | Step::Names { .. } | Step::Locked { .. } => return,
            Step::Ended(_) | Step::Refused(_) | Step::Lost => {}
        }
        let pending = self.work.pending.remove(at);
        match step {
            Step::Ended(end) => self.ended(pending, &end, cx),
            Step::Refused(failure) => self.refused(&failure),
            Step::Lost => self.trouble = Some(words::lost()),
            Step::Job(_) | Step::GoesOn | Step::Names { .. } | Step::Locked { .. } => {}
        }
        self.read_again(cx);
    }

    /// Takes the end of work: as administrator once more, if that is needed.
    fn ended(&mut self, pending: Pending, end: &End, cx: &mut Cx<Properties>) {
        let denied = end.left.iter().any(|left| left.why == Why::Denied);
        if let Some(job) = pending.job.filter(|_| denied && !pending.again) {
            let told = self.docd.again(job, true);
            self.follow_work(told, pending.after, true, cx);
            return;
        }
        if let Some(left) = end.left.first() {
            self.trouble = Some(t!("atlas-properties-not-done", why = words::why(&left.why)));
            return;
        }
        if let After::Renamed(path) = pending.after
            && let Subject::Files(paths) = &mut self.subject
        {
            *paths = vec![path];
            self.typed = None;
            self.follow();
        }
    }

    /// Says why docd did not do something, unless the person closed the
    /// prompt themselves.
    pub(super) fn refused(&mut self, failure: &Failure) {
        if !failure.is_canceled() {
            let why = words::refused(failure, self.common.get().places());
            self.trouble = Some(why);
        }
    }

    /// Stops the job `job` of docd's.
    pub(super) fn stop_job(&self, job: u64, cx: &mut Cx<Properties>) {
        let docd = self.docd.clone();
        cx.spawn(async move { docd.say(job, Saying::Stop).await }, PropertiesCommand::Told);
    }

    /// Empties the Trash of the drive.
    pub(super) fn empty_now(&mut self, cx: &mut Cx<Properties>) {
        // Without a drive docd would empty the Trash of every one.
        if let Some(path) = self.paths().into_iter().next() {
            let told = self.docd.empty_trash(Some(path));
            self.follow_work(told, After::Reread, false, cx);
        }
    }
}
