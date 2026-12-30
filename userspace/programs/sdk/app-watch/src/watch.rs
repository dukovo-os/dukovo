// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The watch: a thread that looks at the files when something changed and
//! says the news, and one that runs Cargo.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use app_build::{Context, Error, Result};

use crate::files::{self, Change, Files, Followed, QUIET};
use crate::inputs::Packages;
use crate::job::Stop;
use crate::kept::{Held, Kept};
use crate::kind::Kinds;
use crate::notices::{self, Notices};
use crate::problem::Problem;
use crate::steps::{self, Commands, Compiled, Outcome, Sdk};
use crate::turn::{Build, Next, Turn};
use crate::{News, Project, Wanted};

/// Files that change all the time are looked at this long after the first
/// notice.
const QUIET_MOST: Duration = Duration::from_secs(2);
/// How often a folder that gives no notices is looked at, and one that
/// cannot be read.
const POLL: Duration = Duration::from_secs(1);
/// The most files outside of the followed folders that are followed since a
/// program was built from them: a few that the code includes, and those
/// behind links.
const OUTSIDE_MOST: usize = 1000;

/// Follows a project, and builds it when its files change. The build and the
/// threads end when it is dropped.
pub struct Watch {
    events: Sender<Event>,
    held: Held,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for Watch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Watch").finish_non_exhaustive()
    }
}

impl Watch {
    /// Follows `project` from now on and builds `what`, now and at each
    /// change. `news` is called on a thread of the watch's, one call after
    /// the other; nothing is looked at while it runs, so it hands on what
    /// takes long.
    ///
    /// # Errors
    ///
    /// If the project cannot be read, or its builds' folder not written.
    pub fn start(
        project: Project,
        what: Wanted,
        news: impl FnMut(News) + Send + 'static,
    ) -> Result<Watch> {
        let folder = project.folder.clone();
        let polled = notices::is_elsewhere(&folder);
        Watch::with(Arc::new(Sdk::new(project, what)), &folder, polled, news)
    }

    /// A watch of the app whose `bundle.toml` is in `folder`, that `commands`
    /// build. It looks at the files each second if it is `polled`.
    fn with(
        commands: Arc<dyn Commands>,
        folder: &Path,
        polled: bool,
        news: impl FnMut(News) + Send + 'static,
    ) -> Result<Watch> {
        let app = commands.package();
        let packages = Packages::alone(app);
        let files = Files::new(packages.followed(app))?;
        let held = Held::default();
        let kept = Kept::new(&app.target.join("dukovo").join("watch"), held.clone())?;
        let (events, heard) = mpsc::channel();
        let noticed = Arc::new(AtomicBool::new(false));
        let notices = if polled {
            None
        } else {
            let (events, noticed) = (events.clone(), Arc::clone(&noticed));
            let notice = move || {
                // One that is not heard yet says it for all.
                if !noticed.swap(true, Ordering::SeqCst) {
                    // With nobody to hear it, the watch is over.
                    let _ = events.send(Event::Notice);
                }
            };
            Notices::new(std::slice::from_ref(&app.target), notice).ok()
        };
        let (orders, taken) = mpsc::channel();
        let builder = {
            let (commands, events) = (Arc::clone(&commands), events.clone());
            spawn("build", move || build(commands.as_ref(), kept, &taken, &events))?
        };
        let follow = Follow {
            kinds: Kinds::new(folder, packages),
            commands,
            files,
            notices,
            noticed,
            turn: Turn::default(),
            orders,
            running: None,
            count: 0,
            is_settled: false,
            outside: Vec::new(),
            was_built: false,
            is_lost: false,
            look: None,
            news: Box::new(news),
        };
        let thread = spawn("watch", move || {
            follow.run(&heard);
            // It ends when nobody has an order for it any more.
            let _ = builder.join();
        })?;
        Ok(Watch { events, held, thread: Some(thread) })
    }

    /// Keeps `program`, which came with [`News::Built`], until this is said
    /// of another. Those that nobody holds go once two builds came after
    /// them.
    pub fn hold(&self, program: &Path) {
        self.held.hold(program);
    }

    /// Builds again though nothing changed, and says [`News::Built`] of the
    /// programs even if they are the same.
    pub fn build_again(&self) {
        // It ended only if the news of it panicked.
        let _ = self.events.send(Event::Again);
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.events.send(Event::Over);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .context(|| format!("starting the {name} thread"))
}

/// What the watch's own thread hears. What comes of a build has the build's
/// number, since the end of one that was stopped may come late.
enum Event {
    /// Something in the followed folders changed.
    Notice,
    /// A build is asked for.
    Again,
    Said(u64, String),
    Moved(u64, String),
    Settled(u64, Outcome<Packages>),
    Compiled(u64, Outcome<Compiled>),
    Over,
}

/// A step of a build for the thread that runs Cargo.
struct Order {
    number: u64,
    stop: Stop,
    step: Step,
}

enum Step {
    Settle,
    Compile(Packages, Followed),
}

/// Takes each of `orders` in turn, until nobody gives one any more.
fn build(commands: &dyn Commands, kept: Kept, orders: &Receiver<Order>, events: &Sender<Event>) {
    let kept = Mutex::new(kept);
    for Order { number, stop, step } in orders {
        // With nobody to hear it, the watch is over.
        let tell = |event| drop(events.send(event));
        let said = |line: &str| {
            if is_progress(line) {
                tell(Event::Said(number, line.to_string()));
            }
        };
        let moved = |what: &str| tell(Event::Moved(number, what.to_string()));
        match step {
            Step::Settle => {
                let settled = steps::settle(commands, &stop, said, &moved);
                settled.into_iter().for_each(|outcome| tell(Event::Settled(number, outcome)));
            }
            Step::Compile(packages, followed) => {
                let compiled =
                    steps::compile(commands, &packages, &followed, Some(&kept), &stop, said);
                compiled.into_iter().for_each(|outcome| tell(Event::Compiled(number, outcome)));
            }
        }
    }
}

/// Whether Cargo says in `line` what it does: with a word that ends in the
/// twelfth column. Its errors and warnings are told as problems.
#[must_use]
pub fn is_progress(line: &str) -> bool {
    line.split_at_checked(12).is_some_and(|(word, rest)| {
        word.trim_start().chars().all(char::is_alphabetic) && rest.starts_with(' ')
    })
}

/// The build that runs.
struct Running {
    stop: Stop,
    saved: SystemTime,
    began: Instant,
    /// When Cargo began to read the files, or soon will.
    reads: SystemTime,
    asked: bool,
    /// Whether it is at its first step.
    settles: bool,
}

/// The state of the watch's own thread.
struct Follow {
    commands: Arc<dyn Commands>,
    files: Files,
    kinds: Kinds,
    turn: Turn,
    /// None where the folder is looked at each second.
    notices: Option<Notices>,
    /// Whether a notice was sent that is not heard yet.
    noticed: Arc<AtomicBool>,
    orders: Sender<Order>,
    running: Option<Running>,
    /// The number of the last build.
    count: u64,
    /// Whether the first step of a build has nothing to do: it was taken, and
    /// nothing that it reads changed since it began.
    is_settled: bool,
    /// The files that the last program was built from, or that are named as
    /// why there is none, and that no look meets in the followed folders.
    outside: Vec<PathBuf>,
    /// Whether there is a program.
    was_built: bool,
    /// Whether the files could not be read at the last look.
    is_lost: bool,
    /// When the files are looked at, and when the first notice came.
    look: Option<(Instant, Instant)>,
    news: Box<dyn FnMut(News) + Send>,
}

impl Follow {
    fn run(mut self, heard: &Receiver<Event>) {
        if self.notices.is_none() {
            self.poll();
        }
        self.follow();
        let first = self.turn.ask(SystemTime::now());
        self.act(first);
        loop {
            let event = match self.look {
                None => heard.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some((at, _)) => match at.checked_duration_since(Instant::now()) {
                    None => Err(RecvTimeoutError::Timeout),
                    Some(left) => heard.recv_timeout(left),
                },
            };
            match event {
                Err(RecvTimeoutError::Timeout) => self.look(),
                Err(RecvTimeoutError::Disconnected) | Ok(Event::Over) => break,
                Ok(event) => self.hear(event),
            }
        }
        self.stop_build();
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::Over => {}
            Event::Notice => {
                self.noticed.store(false, Ordering::SeqCst);
                self.look_soon();
            }
            Event::Again => {
                let next = self.turn.ask(SystemTime::now());
                self.act(next);
            }
            Event::Said(number, _)
            | Event::Moved(number, _)
            | Event::Settled(number, _)
            | Event::Compiled(number, _)
                if number != self.count || self.running.is_none() => {}
            Event::Said(_, line) => self.tell(News::Said(line)),
            Event::Moved(_, what) => self.tell(News::Moved(what)),
            Event::Settled(_, Ok(packages)) => self.settled(packages),
            Event::Compiled(_, Ok(compiled)) => self.compiled(compiled),
            Event::Settled(_, Err(problems)) | Event::Compiled(_, Err(problems)) => {
                self.failed(problems);
            }
        }
    }

    fn tell(&mut self, news: News) {
        (self.news)(news);
    }

    /// Looks at the files once they are quiet.
    fn look_soon(&mut self) {
        let now = Instant::now();
        let first = self.look.map_or(now, |(_, first)| first);
        // While the folder is polled, `first` is of no notice.
        let first = if self.notices.is_none() { now } else { first };
        self.look = Some(((now + QUIET).min(first + QUIET_MOST), first));
    }

    /// Looks at the files each second from now on.
    fn poll(&mut self) {
        self.notices = None;
        self.look_later();
        self.tell(News::Polled);
    }

    fn look_later(&mut self) {
        let at = Instant::now() + POLL;
        self.look = Some((at, at));
    }

    /// Has the folders that the last look went through give notices.
    fn follow(&mut self) {
        let Some(notices) = &mut self.notices else { return };
        match notices.follow(self.files.folders()) {
            Ok(false) => {}
            // What changed in a new one until now gave none.
            Ok(true) => self.look_soon(),
            Err(_) => self.poll(),
        }
    }

    /// Looks at the files, and does what their changes ask for. A look that
    /// was due comes again soon where it finds a file half saved: the notice
    /// that it is due for may be of the file before.
    fn look(&mut self) {
        let due = self.look.take().map(|(_, first)| first);
        let waits_since = due.filter(|first| first.elapsed() < QUIET_MOST);
        if self.notices.is_none() {
            self.look_later();
            // A look reads each file that a clock may not tell apart, and a
            // folder that is polled is far away.
            if !self.is_lost && self.files.differ().is_ok_and(|differ| !differ) {
                return;
            }
        }
        match self.files.found() {
            Ok(found) => {
                if let Some(first) = waits_since.filter(|_| found.is_being_saved) {
                    self.look = Some((Instant::now() + QUIET, first));
                    return;
                }
                let changes = self.files.keep(found);
                self.follow();
                if self.files.lacks_a_folder() && self.look.is_none() {
                    self.look_later();
                }
                let was_building = self.turn.is_building();
                self.changed(&changes);
                if std::mem::take(&mut self.is_lost) {
                    self.is_back(was_building);
                }
            }
            Err(why) => self.lost(&why),
        }
    }

    /// The files can be read again. A build that they are not as, or that
    /// `was_building` as they were away and may have missed them, is made
    /// once more.
    fn is_back(&mut self, was_building: bool) {
        if !self.turn.is_building() && self.turn.is_built() {
            self.tell(News::Unchanged);
        } else if was_building || !self.turn.is_building() {
            let next = self.turn.ask(SystemTime::now());
            self.act(next);
        }
    }

    /// The files cannot be read, as while a branch is checked out.
    fn lost(&mut self, why: &Error) {
        self.look_later();
        if !std::mem::replace(&mut self.is_lost, true) {
            // Windows gives no notice of a folder that comes back in the
            // place of a followed one, so each is asked for anew then. To
            // follow none cannot fail.
            if let Some(notices) = &mut self.notices {
                let _ = notices.follow(&BTreeSet::new());
            }
            let problems = vec![Problem::of_error(why)];
            self.tell(News::Failed { problems, saved: SystemTime::now() });
        }
    }

    fn changed(&mut self, changes: &[Change]) {
        if changes.iter().any(|change| self.kinds.is_bundle(&change.path)) {
            self.kinds.read_bundle();
        }
        let settles = self.running.as_ref().is_some_and(|running| running.settles);
        let lock = self.commands.package().workspace.join("Cargo.lock");
        let (mut code, mut assets) = (Vec::new(), Vec::new());
        for change in changes {
            if settles && change.path == lock {
                // This is Cargo's own answer to what changed, and what the
                // build that runs goes on with.
                self.turn.settled(change);
                continue;
            }
            let kind = self.kinds.of(&change.path);
            code.extend(kind.code.then(|| change.clone()));
            assets.extend(kind.asset.then_some(change));
        }
        if code.iter().any(|change| Kinds::settles(&change.path)) {
            self.is_settled = false;
        }
        let next = self.turn.changed(&code);
        self.act(next);
        if let Some(saved) = assets.iter().map(|change| change.saved).min() {
            let files = assets.iter().map(|change| change.path.clone()).collect();
            self.tell(News::Assets { files, saved });
        }
    }

    fn act(&mut self, next: Next) {
        match next {
            Next::Wait => {}
            Next::AsBuilt => {
                self.stop_build();
                self.kinds.as_built();
                self.tell(News::Unchanged);
            }
            Next::Build(Build { files, saved, asked }) => {
                self.count += 1;
                let (stop, began) = (Stop::default(), Instant::now());
                let settles = !std::mem::replace(&mut self.is_settled, true);
                let reads = self.now_in_files();
                self.running = Some(Running { stop, saved, began, reads, asked, settles });
                self.tell(News::Building { files, saved });
                if settles {
                    self.order(Step::Settle);
                } else {
                    self.compile();
                }
            }
        }
    }

    fn stop_build(&mut self) {
        if let Some(running) = self.running.take() {
            self.is_settled &= !running.settles;
            running.stop.stop();
        }
    }

    fn order(&self, step: Step) {
        let Some(running) = &self.running else { return };
        let order = Order { number: self.count, stop: running.stop.clone(), step };
        // The thread that takes it lives as long as this one.
        let _ = self.orders.send(order);
    }

    fn compile(&self) {
        let packages = self.kinds.packages.clone();
        self.order(Step::Compile(packages, self.files.followed().clone()));
    }

    /// The crates are settled, and the build goes on with them.
    fn settled(&mut self, packages: Packages) {
        self.kinds.packages = packages;
        // The build reads those that are followed anew from here on. What
        // names the crates was read before, so that it may be older there.
        let settled = self.running.as_ref().map(|running| running.reads);
        let since = |path: &Path| settled.filter(|_| Kinds::settles(path));
        let changes = self.files.follow(self.followed(), since);
        let reads = self.now_in_files();
        if let Some(running) = &mut self.running {
            running.reads = reads;
        }
        self.compile();
        self.take_in(changes);
        if let Some(running) = &mut self.running {
            running.settles = false;
        }
    }

    /// What is followed: the packages, and what lies outside of them.
    fn followed(&self) -> Followed {
        let mut followed = self.kinds.packages.followed(self.commands.package());
        followed.files.extend(self.outside.iter().cloned());
        followed
    }

    /// Does what `changes` ask for, that came of following other files.
    fn take_in(&mut self, changes: Result<Vec<Change>>) {
        match changes {
            Ok(changes) => {
                self.follow();
                self.changed(&changes);
            }
            Err(why) => self.lost(&why),
        }
    }

    /// Those of `inputs`, which a program was built from, that no look meets
    /// in the followed folders: a file beside the package that the code
    /// includes, one that Git ignores, and what is behind a link. What builds
    /// write and the SDK's own are none of them.
    fn outside_of(&self, inputs: &BTreeSet<PathBuf>) -> Vec<PathBuf> {
        let passed_over = [self.commands.kit(), &self.commands.package().target];
        inputs
            .iter()
            .filter(|path| !passed_over.iter().any(|folder| path.starts_with(folder)))
            .filter(|path| !self.files.met(path))
            .take(OUTSIDE_MOST)
            .cloned()
            .collect()
    }

    fn compiled(&mut self, compiled: Compiled) {
        let Some(running) = self.running.take() else { return };
        self.outside = self.outside_of(&compiled.inputs);
        self.kinds.built_from(compiled.inputs);
        // Before the news of it, after which one of them may be saved.
        let changes = self.follow_outside(running.reads);
        let is_same = compiled.same && self.was_built && !running.asked;
        self.was_built = true;
        self.tell(if is_same {
            News::Unchanged
        } else {
            News::Built {
                programs: compiled.programs,
                saved: running.saved,
                took: running.began.elapsed(),
                warnings: compiled.warnings,
            }
        });
        let next = self.turn.ended(true);
        self.act(next);
        self.take_in(changes);
    }

    /// Follows what [`Self::outside`] holds by now. Gives what changed of the
    /// files, with those followed anew that were saved after a build began to
    /// read them, at `reads`: it may have them as they were before.
    fn follow_outside(&mut self, reads: SystemTime) -> Result<Vec<Change>> {
        let followed = self.followed();
        if followed == *self.files.followed() {
            return Ok(Vec::new());
        }
        self.files.follow(followed, |_| Some(reads))
    }

    /// The time by the clock of the project's files.
    fn now_in_files(&self) -> SystemTime {
        files::now_in(&self.commands.package().target)
    }

    fn failed(&mut self, problems: Vec<Problem>) {
        let Some(running) = self.running.take() else { return };
        self.is_settled &= !running.settles;
        self.kinds.not_built();
        // What is in the folders is followed there, if it is gone too.
        let own = self.followed();
        let named = problems.iter().flat_map(Problem::files).filter(|file| !own.holds(file));
        let named = self.outside_of(&named.collect());
        self.outside.extend(named);
        // Before the news of it, after which one of them may be saved.
        let changes = self.follow_outside(running.reads);
        self.take_in(changes);
        if self.notices.is_some() && self.look.take().is_some() {
            // Files are being saved, which may be what mends it: this look is
            // not due, and waits for none of them.
            self.look();
        }
        if !self.turn.is_building() {
            return;
        }
        // What is wrong with files that are others by now helps nobody.
        if !self.turn.is_behind() {
            self.tell(News::Failed { problems, saved: running.saved });
        }
        let next = self.turn.ended(false);
        self.act(next);
    }
}

#[cfg(test)]
mod tests;
