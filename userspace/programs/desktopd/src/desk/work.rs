// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desk does for the person's work on files: it follows docd(8),
//! which has the jobs, and sends the notifications that
//! [`files::work`](crate::files::work) and
//! [`files::room`](crate::files::room) make. It also starts what an app in a
//! sandbox asks docd for and cannot start itself: another app with a file, and
//! the chooser, which is Atlas's (ADR 1226).

use std::io;

use dukui::prelude::*;
use dukui::shell::ShellWindow;
use dukui::subscription::{Subscription, stream};
use file_kit::menus::Does;
use file_kit::places::Places;
use file_kit::work::{Docd, Failure, Jobs, JobsNews, Starts, words};
use file_kit::{asked, opening, wallpaper};
use file_work::apps::{Open, Opens, Recent, Start, With};
use file_work::ask::Saying;
use notifications::Request;
use window_protocols::shell::{How, Progress};

use super::{Desk, DeskCommand, Follows};
use crate::files::recent::RecentFiles;
use crate::files::work::Watch;
use crate::files::{ATLAS, room};
use crate::log;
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
    /// docd has something started.
    Starts(Starts),
    /// This app was, or was not, and why.
    Started(Box<Start>, Result<(), String>),
    /// The person opens these files with this app, or each with the one that
    /// opens its kind.
    Open(Vec<String>, Option<With>),
    /// docd handed them to the apps, or did not.
    Opened(Result<Opens, Failure>),
    /// The files that were used last, from docd.
    Used(Vec<Recent>),
    /// Those of them that are there.
    Recent(RecentFiles),
    /// Take this file off that list, or all there are.
    Forget(Option<String>),
    /// docd did, or did not, and why.
    Forgot(Result<(), Failure>),
    /// The desktop shows the picture at this path from now on.
    Wallpaper(String),
    /// Atlas does what this link says.
    Atlas(String),
}

impl WorkCommand {
    /// Atlas does `does` with what is at `paths`. None if it takes no link
    /// for that.
    #[must_use]
    pub fn atlas(does: &Does, paths: &[String]) -> Option<WorkCommand> {
        let link = asked::link(does, paths).filter(|_| !paths.is_empty())?;
        Some(WorkCommand::Atlas(link))
    }
}

/// The page of Atlas's launcher that is the chooser. The number docd gave the
/// question goes after it.
const CHOOSER: &str = "choose";

/// The launcher of an app that docd has started, as the taskbar knows it.
fn launcher_of(with: &With) -> String {
    match &with.launcher {
        Some(launcher) => format!("{}/{launcher}", with.app),
        None => with.app.clone(),
    }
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
    /// The work that `docd` does.
    pub(super) fn new(docd: Docd) -> Work {
        Work { docd, watch: Watch::default(), full: true }
    }

    pub(super) fn docd(&self) -> &Docd {
        &self.docd
    }

    pub(super) fn jobs(&self) -> &Jobs {
        self.watch.jobs()
    }

    pub(super) fn share(&self) -> Option<(Progress, u32)> {
        self.watch.share()
    }
}

impl Desk {
    /// Whether the person works in a window of the app with the ID `app`,
    /// whichever of its launchers the window is of.
    fn is_in_front(&self, app: &str) -> bool {
        let is_its = |window: &ShellWindow| {
            let launcher = window.launcher.as_deref().unwrap_or_default();
            launcher.split_once('/').map_or(launcher, |(app, _)| app) == app
        };
        self.list.windows.iter().any(|window| window.active() && is_its(window))
    }

    fn atlas_is_in_front(&self) -> bool {
        self.is_in_front(ATLAS)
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
            WorkCommand::Starts(Starts::Chooser(number)) => {
                let page = format!("{CHOOSER}/{number}");
                // The person pressed something in the app and nothing here,
                // and the window server starts no app for them without their
                // press. The window has the keyboard all the same: it goes
                // by the window of the app's that it is a dialog of.
                self.launch(ATLAS, Some(page), None, How::Quiet, cx);
            }
            WorkCommand::Starts(Starts::Recents) => self.read_recent(cx),
            WorkCommand::Used(used) => {
                let home = self.places.home.clone();
                cx.spawn_blocking(
                    move || RecentFiles::read(used, &home),
                    |recent| DeskCommand::Work(WorkCommand::Recent(recent)),
                )
                .latest("recent-files");
            }
            WorkCommand::Recent(recent) => self.lists.recent = recent,
            WorkCommand::Forget(path) => {
                let docd = self.work.docd.clone();
                let paths = path.into_iter().collect();
                cx.spawn(async move { docd.forget(paths).await }, |done| {
                    DeskCommand::Work(WorkCommand::Forgot(done))
                });
            }
            WorkCommand::Forgot(Ok(())) => {}
            WorkCommand::Starts(Starts::App(start, by)) => {
                // An app has what it opens come to the front, and so opens
                // files only while the person is at work in it.
                if let Some(by) = by.filter(|by| !self.is_in_front(by)) {
                    let app = &start.name;
                    log::say(&format!("{app} is not started for {by}, which is not in front"));
                    return;
                }
                let app = launcher_of(&start.with);
                self.history.starting(&app, &self.list.windows, self.now);
                let start = Box::new(start);
                let work = move || (opening::start(&start), start);
                cx.spawn_blocking(work, |(done, start)| {
                    DeskCommand::Work(WorkCommand::Started(start, done))
                });
            }
            WorkCommand::Started(start, done) => {
                if let Err(why) = done {
                    self.history.failed(&launcher_of(&start.with));
                    self.refused(t!("work-app-not-started", app = start.name, why = why));
                }
            }
            WorkCommand::Open(files, with) => {
                let docd = self.work.docd.clone();
                let open = Open { files, with, read_only: false, by: None };
                cx.spawn(async move { docd.open(open).await }, |opened| {
                    DeskCommand::Work(WorkCommand::Opened(opened))
                });
            }
            WorkCommand::Opened(Ok(Opens { starts, left })) => {
                for start in starts {
                    // The preview is Atlas's.
                    let shown = opening::previewed(&start)
                        .and_then(|files| WorkCommand::atlas(&Does::Preview, files));
                    let starts = || WorkCommand::Starts(Starts::App(start, None));
                    self.work_command(shown.unwrap_or_else(starts), cx);
                }
                // Atlas says why, and what there is to do.
                let left: Vec<String> = left.into_iter().map(|left| left.file).collect();
                if let Some(atlas) = WorkCommand::atlas(&Does::Open, &left) {
                    self.work_command(atlas, cx);
                }
            }
            WorkCommand::Opened(Err(why)) | WorkCommand::Forgot(Err(why)) => {
                if let Some(places) = self.file_places() {
                    self.refused(words::refused(&why, &places));
                }
            }
            // A link to Atlas could come from anywhere, so it takes none for
            // this.
            WorkCommand::Wallpaper(path) => {
                if let Some(places) = self.file_places() {
                    cx.spawn_blocking(move || wallpaper::set(&path, &places), DeskCommand::Done);
                }
            }
            // The window server has authd(8) start it, as it does every app:
            // a program that the desktop starts by itself is not known to be
            // the person's (ADR 1266).
            WorkCommand::Atlas(link) => {
                let runtime = self.places.runtime.as_deref();
                let kept = runtime.ok_or_else(|| io::ErrorKind::NotFound.into());
                match kept.and_then(|runtime| asked::keep(runtime, &link)) {
                    Ok(page) => self.launch(ATLAS, Some(page), None, How::Person, cx),
                    Err(why) => self.refused(t!("atlas-not-started", why = why.to_string())),
                }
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

    /// Asks docd for the files that were used last.
    pub(super) fn read_recent(&self, cx: &mut ModelCx<Desk>) {
        if self.follows != Follows::TheSystem {
            return;
        }
        let docd = self.work.docd.clone();
        // With no docd there is no list either, and it says when it is there.
        cx.spawn(async move { docd.recent().await.unwrap_or_default() }, |used| {
            DeskCommand::Work(WorkCommand::Used(used))
        })
        .latest("recent");
    }

    /// What the desk follows for the work: docd's jobs and what docd has it
    /// start, when a job has waited for long enough, and the room on the main
    /// disk.
    pub(super) fn work_subscriptions(&self) -> [Option<Subscription<DeskCommand>>; 4] {
        let is_system = self.follows == Follows::TheSystem;
        let docd = self.work.docd.clone();
        let jobs = is_system.then(|| {
            let docd = docd.clone();
            let jobs = stream("work", move || docd.jobs());
            jobs.map(|news| DeskCommand::Work(WorkCommand::Heard(news)))
        });
        let starts = is_system.then(|| {
            let starts = stream("starts", move || docd.starts());
            starts.map(|starts| DeskCommand::Work(WorkCommand::Starts(starts)))
        });
        let due = self.work.watch.due().filter(|_| !self.atlas_is_in_front());
        let due = due.map(|due| {
            at(self.clock.time_of(due, self.now), |_| DeskCommand::Work(WorkCommand::Due))
                .in_background()
        });
        let room = is_system
            .then(|| every(room::EVERY, |_| DeskCommand::Work(WorkCommand::Room)).in_background());
        [jobs, starts, due, room]
    }
}

/// Asks notifyd, through the notifications' model.
pub(super) fn ask(requests: impl IntoIterator<Item = Request>, cx: &mut ModelCx<Desk>) {
    for request in requests {
        cx.send(&Shared::<Notes>::of_app(), NotesCommand::Ask(request));
    }
}
