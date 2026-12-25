// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desk does for the person's work on files: it follows docd(8),
//! which has the jobs, and sends the notifications that
//! [`files::work`](crate::files::work) and
//! [`files::room`](crate::files::room) make.

use dukui::prelude::*;
use dukui::shell::ShellWindow;
use dukui::subscription::{Subscription, stream};
use file_kit::places::Places;
use file_kit::work::{Docd, JobsNews, words};
use file_work::ask::Saying;
use notifications::Request;
use window_protocols::shell::Progress;

use super::{Desk, DeskCommand, Follows};
use crate::files::work::Watch;
use crate::files::{ATLAS, room};
use crate::notes::{Notes, NotesCommand};

/// What reaches the desk of the work on files.
#[derive(Clone, Debug, PartialEq)]
pub enum WorkCommand {
    /// docd said something of its jobs.
    Heard(JobsNews),
    /// A job waited for the person for long enough.
    Due,
    /// Go on with the job of this number, which was cut off.
    GoOn(u64),
    /// Leave the job of this number as it was cut off.
    LeaveIt(u64),
    /// The room on the main disk is to be looked at.
    Room,
    /// It was, and notifyd is asked for this.
    Looked(Option<Request>),
}

/// The work on files as the desk knows it.
#[derive(Debug)]
pub(super) struct Work {
    docd: Docd,
    watch: Watch,
    /// Whether a notice that the main disk is almost full may still show:
    /// one from before the desk was there does.
    full: bool,
}

impl Work {
    /// That of the person with the number `uid`.
    pub(super) fn new(uid: u32) -> Work {
        Work { docd: Docd::of(uid), watch: Watch::default(), full: true }
    }

    pub(super) fn share(&self) -> Option<(Progress, u32)> {
        self.watch.share()
    }
}

impl Desk {
    /// Whether the person works in a window of Atlas.
    fn atlas_is_in_front(&self) -> bool {
        let is_atlas = |window: &ShellWindow| window.launcher.as_deref() == Some(ATLAS);
        self.list.windows.iter().any(|window| window.active() && is_atlas(window))
    }

    /// None if the home folder's path is no text, as docd does not work
    /// there either.
    fn file_places(&self) -> Option<Places> {
        self.places.home.to_str().map(Places::new)
    }

    /// Tells the person of the work what no window does.
    pub(super) fn look_at_work(&mut self, cx: &mut ModelCx<Desk>) {
        let in_front = self.atlas_is_in_front();
        if let Some(places) = self.file_places() {
            ask(self.work.watch.look(in_front, self.now, &places), cx);
        }
    }

    pub(super) fn work_command(&mut self, command: WorkCommand, cx: &mut ModelCx<Desk>) {
        match command {
            WorkCommand::Heard(news) => {
                let in_front = self.atlas_is_in_front();
                if let Some(places) = self.file_places() {
                    ask(self.work.watch.hears(news, in_front, self.now, &places), cx);
                }
            }
            WorkCommand::Due => self.look_at_work(cx),
            WorkCommand::GoOn(job) => self.say_of_work(job, Saying::Go, cx),
            WorkCommand::LeaveIt(job) => self.say_of_work(job, Saying::Seen, cx),
            WorkCommand::Room => {
                let (home, stands) = (self.places.home.clone(), self.work.full);
                let look = async move { room::look(&home, stands).await };
                cx.spawn(look, |asks| DeskCommand::Work(WorkCommand::Looked(asks))).latest("room");
            }
            WorkCommand::Looked(asks) => {
                if let Some(request) = &asks {
                    self.work.full = matches!(request, Request::Send(_));
                }
                ask(asks, cx);
            }
        }
    }

    fn say_of_work(&self, job: u64, saying: Saying, cx: &mut ModelCx<Desk>) {
        let Some(places) = self.file_places() else { return };
        let docd = self.work.docd.clone();
        let say = async move {
            docd.say(job, saying).await.map_err(|failure| words::refused(&failure, &places))
        };
        cx.spawn(say, DeskCommand::Done);
    }

    /// What the desk follows for the work: docd, when a job has waited for
    /// long enough, and the room on the main disk.
    pub(super) fn work_subscriptions(&self) -> [Option<Subscription<DeskCommand>>; 3] {
        let is_system = self.follows == Follows::TheSystem;
        let docd = self.work.docd.clone();
        let jobs = is_system.then(|| {
            let jobs = stream("work", move || docd.jobs());
            jobs.map(|news| DeskCommand::Work(WorkCommand::Heard(news)))
        });
        let due = self.work.watch.due().filter(|_| !self.atlas_is_in_front());
        let due = due.map(|due| {
            at(self.clock.time_of(due, self.now), |_| DeskCommand::Work(WorkCommand::Due))
                .in_background()
        });
        let room = is_system
            .then(|| every(room::EVERY, |_| DeskCommand::Work(WorkCommand::Room)).in_background());
        [jobs, due, room]
    }
}

/// Asks notifyd, through the notifications' model.
fn ask(requests: impl IntoIterator<Item = Request>, cx: &mut ModelCx<Desk>) {
    for request in requests {
        cx.send(&Shared::<Notes>::of_app(), NotesCommand::Ask(request));
    }
}
