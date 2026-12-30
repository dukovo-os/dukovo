// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desk does for the person's work on files: it follows docd(8),
//! which has the jobs, and sends the notifications that
//! [`files::work`](crate::files::work) and
//! [`files::room`](crate::files::room) make. It also starts what an app in a
//! sandbox asks docd for and cannot start itself: another app with a file, and
//! the chooser, which is Atlas's (ADR 1226).

use std::collections::BTreeMap;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dukui::prelude::*;
use dukui::shell::{ShellRequest, ShellWindow};
use dukui::subscription::{Subscription, stream};
use file_kit::menus::Does;
use file_kit::opening;
use file_kit::places::Places;
use file_kit::wallpaper;
use file_kit::work::{Docd, Failure, Jobs, JobsNews, Starts, words};
use file_work::apps::{Asker, Open, Opens, Recent, Start, Which, With};
use file_work::ask::Saying;
use file_work::links::ACTIVATION_TOKEN;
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
    /// The person said which of the apps opens the link that the desktop
    /// asks about, by its place, or closed the card.
    OpensWith(Option<usize>),
    /// bundled keeps that, or does not, and why.
    Kept(Box<Start>, Result<(), String>),
    /// The window server said how it opens: by this activation token, or, where
    /// it is empty, as any program that is started.
    Opens(Box<Waits>, String),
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
    /// Atlas starts with these words of its command line.
    Atlas(Vec<String>),
    /// It did, or did not, and why.
    AtlasStarted(Result<(), Text>),
}

/// What the desktop starts once the window server said how it opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Waits {
    /// An app that docd named, or the folder of a file.
    Starts(Starts),
    /// Atlas, with these words of its command line.
    Atlas(Vec<String>),
}

impl WorkCommand {
    /// Atlas does `does` with what is at `paths`. None if it takes no link
    /// for that.
    #[must_use]
    pub fn atlas(does: &Does, paths: &[String]) -> Option<WorkCommand> {
        let link = file_kit::asked::link(does, paths).filter(|_| !paths.is_empty())?;
        Some(WorkCommand::Atlas(vec![link]))
    }
}

/// Atlas, as the system starts it.
const PROGRAM: &str = "/system/commands/atlas";

/// The page of Atlas's launcher that is the chooser. The number docd gave the
/// question goes after it.
const CHOOSER: &str = "choose";

/// How many starts wait for the window server's word at the most. It gives
/// it at once, so there are more only if it hangs.
const WAITING_MOST: usize = 64;

/// How long a card asks before another link has it ask anew: nobody answers
/// one after that.
const ASKS_FOR: Duration = Duration::from_mins(10);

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
    /// What programs and the person have started or shown, by the numbers under
    /// which the window server is asked how it opens.
    waiting: BTreeMap<u32, Waits>,
    /// The last of those numbers.
    asked: u32,
    /// The link whose app the person is asked for, and since when.
    which: Option<(Arc<Which>, Instant)>,
}

impl Work {
    /// The work that `docd` does.
    pub(super) fn new(docd: Docd) -> Work {
        Work {
            docd,
            watch: Watch::default(),
            full: true,
            waiting: BTreeMap::new(),
            asked: 0,
            which: None,
        }
    }

    pub(super) fn docd(&self) -> &Docd {
        &self.docd
    }

    /// The link whose app the person is asked for.
    pub(super) fn which(&self) -> Option<&Arc<Which>> {
        self.which.as_ref().map(|(which, _)| which)
    }

    pub(super) fn jobs(&self) -> &Jobs {
        self.watch.jobs()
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

    /// Whether the person works in a window of the confined app with the ID
    /// `app`.
    fn is_in_front(&self, app: &str) -> bool {
        let is_its = |window: &ShellWindow| {
            let launcher = window.launcher.as_deref().and_then(|id| id.split_once('/'));
            launcher.map_or(&*window.program, |(bundle, _)| bundle) == app
        };
        self.list.windows.iter().any(|window| window.active() && is_its(window))
    }

    /// Whether the program `by` may have `what` opened. A confined app has
    /// anything only while the person is in it, press or no press: what one
    /// could keep of an old press opens nothing over what they went to.
    fn may_open(&self, what: &str, by: &Asker) -> bool {
        let Some(app) = by.app.as_ref().filter(|app| !self.is_in_front(app)) else { return true };
        log::say(&format!("{app} has {what} opened while the person works elsewhere: it is not"));
        false
    }

    /// Asks the window server how `starts` opens, which starts `launcher` for
    /// the program `by`, if that may have it opened.
    fn open_for(&mut self, launcher: String, by: &Asker, starts: Starts, cx: &mut ModelCx<Desk>) {
        if !self.may_open(&launcher, by) {
            return;
        }
        let token = self.waits(Waits::Starts(starts));
        let (app, press) = (by.app.clone(), by.press.clone());
        cx.ask_shell(ShellRequest::OpenFor { token, launcher, app, press });
    }

    /// Asks the window server how `what` opens, which starts `launcher` as the
    /// person had it opened in the desktop.
    fn open_here(&mut self, launcher: String, what: Waits, cx: &mut ModelCx<Desk>) {
        let token = self.waits(what);
        cx.ask_shell(ShellRequest::OpenHere { token, launcher });
    }

    /// The number under which `what` waits for the window server's word.
    fn waits(&mut self, what: Waits) -> u32 {
        self.work.asked = self.work.asked.wrapping_add(1);
        if self.work.waiting.len() == WAITING_MOST {
            self.work.waiting.pop_first();
        }
        self.work.waiting.insert(self.work.asked, what);
        self.work.asked
    }

    /// Asks the person which app opens the link of `which`. One card is up at
    /// a time, and says one thing for as long as it is: a link that comes
    /// meanwhile is not opened.
    fn ask_which(&mut self, which: Which) {
        let asks = self.work.which.as_ref().is_some_and(|(_, since)| self.now < *since + ASKS_FOR);
        if asks || !self.may_open(&format!("a link of {}", which.kind), &which.asked) {
            return;
        }
        self.work.which = Some((Arc::new(which), self.now));
    }

    /// The person said that the app at `place` opens the link that they were
    /// asked about, and others of its kind from then on: bundled keeps it.
    fn opens_with(&mut self, place: Option<usize>, cx: &mut ModelCx<Desk>) {
        let Some((which, _)) = self.work.which.take() else { return };
        let Which { kind, link, apps, asked } = Arc::unwrap_or_clone(which);
        let Some((with, name)) = place.and_then(|place| apps.into_iter().nth(place)) else {
            return;
        };
        let launcher = launcher_of(&with);
        let start = Start { with, name, terminal: false, files: vec![link], asked: Some(asked) };
        let (socket, start) = (self.places.bundled.clone(), Box::new(start));
        let keep = move || {
            let kept = launchers::openers::ask::choose(&socket, &[kind], Some(&launcher));
            (start, kept.map_err(|why| why.to_string()))
        };
        cx.spawn_blocking(keep, |(start, kept)| DeskCommand::Work(WorkCommand::Kept(start, kept)));
    }

    /// Starts the app that the person chose for a link. docd hears first
    /// where the link goes, or the app could not ask who sent it.
    fn start_chosen(&mut self, start: Start, cx: &mut ModelCx<Desk>) {
        let sent = start.asked.as_ref().and_then(|by| by.sent.clone());
        let Some(sent) = sent else {
            let launcher = launcher_of(&start.with);
            return self.open_here(launcher, Waits::Starts(Starts::App(start)), cx);
        };
        let (docd, to) = (self.work.docd.clone(), Some(start.with.clone()));
        // The number has done its work, so that this comes here once.
        let start = Start { asked: start.asked.map(|by| Asker { sent: None, ..by }), ..start };
        cx.spawn(async move { docd.pressed(sent, to).await }, move |said| {
            if let Err(why) = said {
                log::say(&format!("docd does not hear where a link goes: {why:?}"));
            }
            DeskCommand::Work(WorkCommand::Kept(Box::new(start), Ok(())))
        });
    }

    /// The window server said how what it was asked about under `token` opens:
    /// by the token `activation`, in front if the person `pressed` something
    /// that led to it. It is empty where nothing they did in the desktop did.
    /// docd has to know that before the app is there to ask
    /// who sent its link.
    pub(super) fn opens_for(
        &mut self,
        token: u32,
        pressed: bool,
        activation: String,
        cx: &mut ModelCx<Desk>,
    ) {
        let Some(starts) = self.work.waiting.remove(&token) else { return };
        let sent = match &starts {
            Waits::Starts(Starts::App(start)) => {
                start.asked.as_ref().and_then(|by| by.sent.clone())
            }
            _ => None,
        };
        let opens = WorkCommand::Opens(Box::new(starts), activation);
        let Some(sent) = sent.filter(|_| pressed) else { return self.work_command(opens, cx) };
        let docd = self.work.docd.clone();
        cx.spawn(async move { docd.pressed(sent, None).await }, move |said| {
            if let Err(why) = said {
                log::say(&format!("docd does not hear that the person sent a link: {why:?}"));
            }
            DeskCommand::Work(opens)
        });
    }

    /// Starts Atlas with `arguments`, by the activation token `token` if the
    /// window server gave one.
    fn start_atlas(arguments: Vec<String>, token: Option<String>, cx: &mut ModelCx<Desk>) {
        let start = move || {
            let mut atlas = Command::new(PROGRAM);
            atlas.args(arguments);
            if let Some(token) = token {
                atlas.env(ACTIVATION_TOKEN, token);
            }
            let started = opening::leave(atlas);
            started.map_err(|why| t!("atlas-not-started", why = why.to_string()))
        };
        cx.spawn_blocking(start, |done| DeskCommand::Work(WorkCommand::AtlasStarted(done)));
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
            WorkCommand::Starts(Starts::App(start)) => {
                let (launcher, by) = (launcher_of(&start.with), start.asked.clone());
                self.open_for(launcher, &by.unwrap_or_default(), Starts::App(start), cx);
            }
            WorkCommand::Starts(Starts::Which(which)) => self.ask_which(which),
            WorkCommand::OpensWith(place) => self.opens_with(place, cx),
            WorkCommand::Kept(start, Ok(())) => self.start_chosen(*start, cx),
            WorkCommand::Kept(start, Err(why)) => {
                self.refused(t!("work-app-not-chosen", app = start.name, why = why));
            }
            WorkCommand::Starts(Starts::Show { path, by }) => {
                self.open_for(ATLAS.to_owned(), &by.clone(), Starts::Show { path, by }, cx);
            }
            WorkCommand::Opens(what, token) => {
                let token = Some(token).filter(|token| !token.is_empty());
                match *what {
                    Waits::Starts(Starts::App(start)) => self.start(start, token, cx),
                    Waits::Starts(Starts::Show { path, .. }) => {
                        if let Some(link) = file_kit::asked::link(&Does::OpenItsFolder, &[path]) {
                            Desk::start_atlas(vec![link], token, cx);
                        }
                    }
                    Waits::Starts(Starts::Which(_) | Starts::Chooser(_) | Starts::Recents) => {}
                    Waits::Atlas(arguments) => Desk::start_atlas(arguments, token, cx),
                }
            }
            WorkCommand::Started(start, done) => {
                if let Err(why) = done {
                    self.history.failed(&launcher_of(&start.with));
                    self.refused(t!("work-app-not-started", app = start.name, why = why));
                }
            }
            WorkCommand::Open(files, with) => {
                let docd = self.work.docd.clone();
                let open = Open { files, with, read_only: false };
                cx.spawn(async move { docd.open(open).await }, |opened| {
                    DeskCommand::Work(WorkCommand::Opened(opened))
                });
            }
            WorkCommand::Opened(Ok(Opens { starts, left })) => {
                // The person pressed that here, in a panel of the desktop's.
                for start in starts {
                    let launcher = launcher_of(&start.with);
                    self.open_here(launcher, Waits::Starts(Starts::App(start)), cx);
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
            // A task of its launcher takes no files, which may be many.
            WorkCommand::Atlas(arguments) => {
                self.open_here(ATLAS.to_owned(), Waits::Atlas(arguments), cx);
            }
            WorkCommand::AtlasStarted(done) => {
                if let Err(why) = done {
                    self.refused(why);
                }
            }
        }
    }

    /// Starts an app that docd named, by the activation token `token` if the
    /// window server gave one.
    fn start(&mut self, start: Start, token: Option<String>, cx: &mut ModelCx<Desk>) {
        let app = launcher_of(&start.with);
        self.history.starting(&app, &self.list.windows, self.now);
        let start = Box::new(start);
        let work = move || {
            let done = match &token {
                Some(token) => opening::start_for(&start, token),
                None => opening::start(&start),
            };
            (done, start)
        };
        cx.spawn_blocking(work, |(done, start)| {
            DeskCommand::Work(WorkCommand::Started(start, done))
        });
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
