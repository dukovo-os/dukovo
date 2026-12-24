// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo run --watch`: the app is built, sent and started again each time
//! its files change (design 8.3 and 8.5, ADR 1247).
//!
//! The next version is built and sent while the last one runs, so that the
//! app is away only between its end and its start. One of which nothing but
//! words and pictures changed is told to read them, and runs on
//! ([`super::reread`]). Code that does not build leaves the app as it is, and
//! an app that ends waits for the next change: only Ctrl+C ends the watch, or
//! another run of the same app. What the app was refused and used is said once
//! at that end, of all its starts.
//!
//! One thread shows everything. Each other hands it what it hears: the watch
//! its news ([`app_watch`]), one for each start of the app what that writes,
//! one Ctrl+C, and one the test machine, which starts beside the first build.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use app_build::bundle::{Bundle, Kind};
use app_build::{Context, Result};
use app_watch::{Level, News, Problem, Wanted, Watch};
use serde_json::{Value, json};

use super::log::Log;
use super::reread::Files;
use super::{
    App, Options, STARTED_BY_ANOTHER, Seen, Shown, Turn, Where, advise, app_of, making,
    not_started, say_bad_end, seen_before, send, with,
};
use crate::machine::{self, Machine, Stream};
use crate::pack::Again;
use crate::played::Played;
use crate::say::{self, Held, Say, Tone, printable, shown_path};
use crate::{Env, key, pack, permissions, times, work};

/// The events that wait to be shown at the most. Whoever has one more waits,
/// as an app does that writes faster than it is read.
const EVENTS: usize = 64;
/// How long the app has to end when the watch does, which is longer than a
/// machine leaves it.
const END_TIME: Duration = Duration::from_secs(20);
/// How long the app has to be ended at the second Ctrl+C.
const LAST_TIME: Duration = Duration::from_secs(1);
/// The exit code after Ctrl+C: 128 and SIGINT's number, as a shell says it.
const INTERRUPTED: u8 = 130;
/// The problems of a build that are shown: a screen of them. Mending the
/// first often mends the rest.
const PROBLEMS_SHOWN: usize = 8;
/// The room for the names of the files that changed.
const FILES_WIDTH: usize = 17;
/// The longest line that is shown of a file's.
const TEXT_MOST: usize = 400;

/// What the thread that shows everything hears.
enum Event {
    News(News),
    /// The machine, or why there is none.
    Opened(Result<Box<dyn Machine>>),
    /// What was to be done with the machine is, or cannot be.
    Done,
    /// What the run that goes on wrote.
    Heard(Stream, Vec<u8>),
    /// That run ended.
    Ended(Result<i32>),
    /// Ctrl+C.
    Stop,
}

/// Runs the app in `folder` and follows its files, until Ctrl+C. Gives the
/// exit code if that is not 0.
pub fn run(
    env: &Env,
    place: &Where,
    folder: &Path,
    bundle: &Bundle,
    options: &Options<'_>,
    key: &key::Key,
) -> Result<Option<u8>> {
    let (events, heard) = sync_channel(EVENTS);
    // Signing in to a computer may ask for a passphrase, which must not be
    // typed over Cargo's lines.
    let machine = match place {
        Where::TestMachine(_) => None,
        _ => Some(Arc::from(place.open(env, &bundle.sdk)?)),
    };
    let project = work::ready(env)?.followed();
    let watch = Arc::new(Mutex::new(None));
    // From here on programs of their own process group run, which Ctrl+C
    // does not reach.
    let last = Arc::clone(&watch);
    hear_ctrl_c(events.clone(), move || end(&last));
    let starting = Held::new();
    if machine.is_none() {
        let (env, place, sdk) = (env.clone(), place.clone(), bundle.sdk.clone());
        let (events, starting) = (events.clone(), Arc::clone(&starting));
        std::thread::spawn(move || {
            let machine = starting.during(|| place.open(&env, &sdk));
            // With nobody to hear it, the watch is over.
            let _ = events.send(Event::Opened(machine));
        });
    }
    let mut again = Again::new(project.clone(), &bundle.sdk);
    let mut stage = |program: &Path| {
        // One run of the app at a time writes and sends the folder.
        let making = making(env, &Bundle::read(folder)?.id)?;
        let staged = again.stage(env, program)?;
        pack::sign(&staged.folder, key.secret(), times::now())?;
        let asked = permissions::asked(&permissions::read_bundle(folder)?);
        let bundle = staged.project.bundle.clone();
        Ok((app_of(staged, &bundle, asked)?, making))
    };
    let news = {
        let events = events.clone();
        move |news| drop(events.send(Event::News(news)))
    };
    let started = Watch::start(project, Wanted::ForDukovo, news)?;
    *watch.lock().unwrap_or_else(PoisonError::into_inner) = Some(started);
    let mut follower = Follower::new(env, options, folder, &mut stage, events, heard, machine);
    follower.starting = starting;
    let ended = follower.follow();
    follower.end_run();
    // First, or the watch would wait for its last news to be heard.
    drop(follower);
    end(&watch);
    ended
}

/// Ends the watch, and with it Cargo and the programs that were kept.
fn end(watch: &Mutex<Option<Watch>>) {
    // Locked until it has ended, for which whoever comes second waits.
    drop(watch.lock().unwrap_or_else(PoisonError::into_inner).take());
}

/// Has Ctrl+C from now on told to `events`. At the second one `dukovo` ends,
/// whatever it waits for, once what runs had [`LAST_TIME`] to be ended, and
/// `last` to end the rest.
fn hear_ctrl_c(events: SyncSender<Event>, last: impl FnOnce() + Send + 'static) {
    let mut pressed = machine::ctrl_c();
    std::thread::spawn(move || {
        for _ in 0..2 {
            pressed.blocking_recv();
            let events = events.clone();
            // On a thread of its own, since there may be no room for more
            // events while the next Ctrl+C has to be heard.
            std::thread::spawn(move || events.send(Event::Stop));
        }
        // The watch does not end while there is no room for its news.
        std::thread::spawn(last);
        std::thread::sleep(LAST_TIME);
        std::process::exit(INTERRUPTED.into());
    });
}

/// Files that were saved, and when the first of them was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Change {
    files: Vec<PathBuf>,
    /// None for the first version, which nobody saved.
    saved: Option<SystemTime>,
}

impl Change {
    fn of(files: Vec<PathBuf>, saved: SystemTime) -> Change {
        let saved = (!files.is_empty()).then_some(saved);
        Change { files, saved }
    }

    /// Both changes as one.
    fn with(mut self, other: Change) -> Change {
        self.files.extend(other.files);
        self.files.sort();
        self.files.dedup();
        self.saved = self.saved.into_iter().chain(other.saved).min();
        self
    }
}

/// The app that runs.
struct Run {
    app: Arc<App>,
    log: Log,
    turn: Turn,
    /// What it shows that the one before did not.
    change: Change,
    /// Ends it.
    stop: tokio::sync::mpsc::Sender<()>,
    /// Whether it was told to end.
    stopped: bool,
    /// Whether it was said that it runs.
    said: bool,
}

impl Run {
    /// Asks the app to end, once.
    fn stop(&mut self) {
        if !std::mem::replace(&mut self.stopped, true) {
            self.stop_at_once();
        }
    }

    /// Asks the app to end, and at the second time ends it.
    fn stop_at_once(&self) {
        // One that has ended by itself hears it no more.
        let _ = self.stop.try_send(());
    }
}

/// Makes and signs the bundle's folder with a program, and holds off other
/// runs of the app until the file is dropped.
type Stage<'a> = dyn FnMut(&Path) -> Result<(App, std::fs::File)> + 'a;

/// What the watch has come to.
struct Follower<'a> {
    env: &'a Env,
    options: &'a Options<'a>,
    /// The project's folder.
    folder: &'a Path,
    stage: &'a mut Stage<'a>,
    /// For the threads that hear a run.
    events: SyncSender<Event>,
    heard: Receiver<Event>,
    /// What was heard while the app was sent, and is not done yet. It has no
    /// bound, as it is what the watch tells of the few builds that end while
    /// one version is sent.
    held: VecDeque<Event>,
    /// None while it starts.
    machine: Option<Arc<dyn Machine>>,
    /// What it says as it starts, which waits until the first build ended.
    starting: Arc<Held>,
    /// The last program that was built.
    program: Option<PathBuf>,
    /// The files of the build that goes on.
    building: Option<Change>,
    /// What changed that is not on the machine yet.
    waiting: Change,
    /// What is on the machine and starts when the run that goes on has
    /// ended.
    next: Option<Change>,
    /// The app on the machine, and the words that run it.
    app: Option<(Arc<App>, Vec<String>)>,
    /// The files it has there.
    files: Option<Files>,
    run: Option<Run>,
    /// What the runs until now showed of the permissions, between two.
    seen: Option<Seen>,
    /// Whether one of them said how it ended.
    ended: bool,
    /// Whether the next version goes on where the last one stood: that one
    /// left its recording, as it was ended for the next.
    goes_on: bool,
    /// Why it cannot, if the last one said that.
    unkept: Option<String>,
    /// Whether a run said that its window is there. Of an app that never
    /// does, that it started is what can be told.
    shows: bool,
    /// Whether the last build failed.
    wrong: bool,
    /// The warnings of the last build, which are not said again.
    warned: Vec<Problem>,
    /// Whether the watch is over once no run goes on: Ctrl+C was pressed, or
    /// a later run took the app's place.
    over: bool,
}

impl<'a> Follower<'a> {
    fn new(
        env: &'a Env,
        options: &'a Options<'a>,
        folder: &'a Path,
        stage: &'a mut Stage<'a>,
        events: SyncSender<Event>,
        heard: Receiver<Event>,
        machine: Option<Arc<dyn Machine>>,
    ) -> Follower<'a> {
        Follower {
            env,
            options,
            folder,
            stage,
            events,
            heard,
            held: VecDeque::new(),
            machine,
            starting: Held::new(),
            program: None,
            building: None,
            waiting: Change::default(),
            next: None,
            app: None,
            files: None,
            run: None,
            seen: None,
            ended: false,
            goes_on: false,
            unkept: None,
            shows: false,
            wrong: false,
            warned: Vec::new(),
            over: false,
        }
    }

    /// Does what each event asks for, until the watch is over. Gives the
    /// exit code if that is not 0.
    fn follow(&mut self) -> Result<Option<u8>> {
        let heard = self.hear_all();
        // What the runs showed is told too when the machine is lost.
        let finished = self.finish();
        heard.and(finished)
    }

    fn hear_all(&mut self) -> Result<()> {
        while !(self.over && self.run.is_none()) {
            let next = self.held.pop_front().or_else(|| self.heard.recv().ok());
            let Some(event) = next else { break };
            self.hear(event)?;
        }
        Ok(())
    }

    /// Ends the run that goes on, if one does, and waits for its end.
    fn end_run(&mut self) {
        let has_ended = self.held.iter().any(|event| matches!(event, Event::Ended(_)));
        let Some(run) = self.run.as_mut().filter(|_| !has_ended) else { return };
        run.stop();
        let began = Instant::now();
        while let Some(left) = END_TIME.checked_sub(began.elapsed()) {
            match self.heard.recv_timeout(left) {
                Ok(Event::Ended(_)) | Err(_) => return,
                Ok(Event::Stop) => run.stop_at_once(),
                Ok(_) => {}
            }
        }
    }

    fn hear(&mut self, event: Event) -> Result<()> {
        match event {
            // What becomes of the code is no matter any more.
            Event::News(_) if self.over => {}
            Event::News(news) => self.news(news)?,
            Event::Opened(machine) => {
                self.starting.release();
                self.machine = Some(Arc::from(machine?));
                self.show()?;
            }
            Event::Heard(stream, bytes) => self.hear_run(stream, &bytes),
            Event::Ended(code) => self.run_ended(code)?,
            Event::Stop => self.stop(),
            // [`Self::meanwhile`] takes it.
            Event::Done => {}
        }
        Ok(())
    }

    /// Shows what the run that goes on wrote.
    fn hear_run(&mut self, stream: Stream, bytes: &[u8]) {
        // Line by line, so that what the app writes from its start on comes
        // after the line that says that it runs.
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            if let Some(run) = &mut self.run {
                run.log.hear(stream, line);
                if let Some(test) = run.log.take_test() {
                    test.write(self.env.say, self.folder);
                }
            }
            self.say_running();
        }
    }

    /// Ends the watch: asks the app to end, and at the second time ends it.
    fn stop(&mut self) {
        let again = std::mem::replace(&mut self.over, true);
        self.next = None;
        match &mut self.run {
            Some(run) if again => run.stop_at_once(),
            Some(run) => run.stop(),
            None => {}
        }
    }

    fn news(&mut self, news: News) -> Result<()> {
        let say = self.env.say;
        match news {
            News::Polled => {
                let text = "at the files each second, as their folder tells of no change";
                say.news(Tone::Faint, "looking", text, &[]);
            }
            News::Moved(what) => say.done("moved", &what),
            News::Said(line) => {
                if self.program.is_none() || !is_usual(&line) {
                    say::pass_on(&line);
                }
            }
            News::Building { files, saved } => self.building = Some(Change::of(files, saved)),
            News::Assets { files, saved } => {
                self.wait_for(Change::of(files, saved));
                // The build that goes on brings them with it.
                if self.building.is_none() {
                    self.show()?;
                }
            }
            News::Built { programs, took, warnings, .. } => {
                let change = self.building.take().unwrap_or_default();
                // What it says from here on tells what is waited for.
                let is_first = self.program.is_none();
                if is_first && self.machine.is_none() && !self.starting.release() {
                    say.news(Tone::Faint, "waiting", "for the test machine", &[]);
                }
                say.object(&json!({ "kind": "built", "seconds": took.as_secs_f32() }));
                // The line of one moves with what is written above it.
                let is_new = |new: &&Problem| {
                    let mut known = self.warned.iter();
                    !known.any(|known| known.message == new.message && known.file == new.file)
                };
                let new: Vec<_> = warnings.iter().filter(is_new).collect();
                self.say_problems(&new);
                self.warned = warnings;
                self.wrong = false;
                self.program = programs.into_iter().next();
                self.wait_for(change);
                self.show()?;
            }
            News::Failed { problems, .. } => {
                let change = self.building.take().unwrap_or_default();
                self.wrong = true;
                self.say_failed(&change, "does not build");
                say.lines("");
                // The compiler's warnings wait until the code builds. Cargo's
                // own, which are of no file, may say why it does not.
                let counts =
                    |problem: &&Problem| problem.level == Level::Error || problem.file.is_none();
                self.say_problems(&problems.iter().filter(counts).collect::<Vec<_>>());
            }
            News::Unchanged => {
                self.building = None;
                if std::mem::take(&mut self.wrong) {
                    say.lines(&format!("{}  as it was built before", time(say)));
                }
                say.object(&json!({ "kind": "unchanged" }));
                if self.waiting != Change::default() {
                    self.show()?;
                }
            }
        }
        Ok(())
    }

    /// Adds `change` to what is not on the machine yet.
    fn wait_for(&mut self, change: Change) {
        self.waiting = std::mem::take(&mut self.waiting).with(change);
    }

    /// Sends the app as it is now to the machine, and has it start there
    /// once the one that runs has ended, or has that read what is new.
    fn show(&mut self) -> Result<()> {
        let (Some(machine), Some(program)) = (&self.machine, &self.program) else { return Ok(()) };
        if self.over {
            return Ok(());
        }
        let change = std::mem::take(&mut self.waiting);
        let (app, making) = match (self.stage)(program) {
            Ok(staged) => staged,
            Err(why) => {
                self.say_failed(&change, "cannot be run");
                self.env.say.lines("");
                self.env.say.error(&why);
                return Ok(());
            }
        };
        let machine = Arc::clone(machine);
        let files = Files::of(&app.folder)?;
        let before = self.files.take();
        let words = self.send(machine.as_ref(), &app)?;
        drop(making);
        self.app = Some((Arc::new(app), words));
        let runs_on = before.is_some_and(|before| before.need_no_start(&files));
        self.files = Some(files);
        if runs_on && self.reread(machine.as_ref())? {
            self.say_there(&change, "shown", None);
            return Ok(());
        }
        // Ctrl+C may have been pressed meanwhile.
        if self.over {
            return Ok(());
        }
        match &mut self.run {
            Some(run) => {
                run.stop();
                self.next = Some(self.next.take().unwrap_or_default().with(change));
                Ok(())
            }
            None => self.start(change),
        }
    }

    /// Sends `app` to `machine` and gives the words that run it there.
    fn send(&mut self, machine: &dyn Machine, app: &App) -> Result<Vec<String>> {
        let (options, first) = (self.options, self.app.is_none());
        self.meanwhile(|| send(machine, app, options, first))
    }

    /// Has the app that runs on `machine` read its words and pictures, which
    /// are there. Whether it does: not one that does not say so, that has
    /// ended, or that makes room for another.
    fn reread(&mut self, machine: &dyn Machine) -> Result<bool> {
        let runs = self.run.as_ref().filter(|run| run.said && !run.stopped);
        let Some(process) = runs.and_then(|run| run.log.hears()) else { return Ok(false) };
        if self.held.iter().any(|event| matches!(event, Event::Ended(_))) {
            return Ok(false);
        }
        let words = ["kill".to_owned(), "-USR1".to_owned(), process.to_string()];
        let (_stop, mut stops) = tokio::sync::mpsc::channel(1);
        // What it says is that the app has ended, which is seen by its code.
        let told = self.meanwhile(|| machine.run(&words, &mut |_, _| {}, &mut stops))?;
        Ok(told == 0)
    }

    /// Does `work` with the machine. The app that runs is heard meanwhile:
    /// both go over one connection, which stands still while nobody takes
    /// what came of the app.
    fn meanwhile<T: Send>(&mut self, work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
        let events = self.events.clone();
        std::thread::scope(|scope| {
            let working = scope.spawn(move || {
                let done = catch_unwind(AssertUnwindSafe(work));
                // It is heard below, which without it would never end.
                let _ = events.send(Event::Done);
                done
            });
            while let Ok(event) = self.heard.recv() {
                match event {
                    Event::Done => break,
                    Event::Heard(stream, bytes) => self.hear_run(stream, &bytes),
                    Event::Stop => self.stop(),
                    event => self.held.push_back(event),
                }
            }
            working.join().flatten().unwrap_or_else(|why| resume_unwind(why))
        })
    }

    /// Starts the app that is on the machine.
    fn start(&mut self, change: Change) -> Result<()> {
        let (Some(machine), Some((app, words))) = (&self.machine, &self.app) else {
            return Ok(());
        };
        let app = Arc::clone(app);
        let turn = Turn::take(&app.keep(), machine.name())?;
        let mut seen = self.seen.take().unwrap_or_else(|| seen_before(self.env, &app));
        let program = app.program.as_deref().unwrap_or(Path::new(""));
        seen.again(program, app.asked.as_deref().unwrap_or_default());
        let command = app.kind == Kind::Command;
        let asks = self.options.asks(app.kind, self.goes_on);
        let (name, asked) = (machine.name().to_string(), !asks.is_empty());
        let words = with(asks, words.clone());
        let shown = Shown { machine: name, command, told: true, asked };
        let log = Log::new(self.env.say, shown, seen);
        let (stop, mut stops) = tokio::sync::mpsc::channel(2);
        let (machine, words, events) = (Arc::clone(machine), words, self.events.clone());
        std::thread::Builder::new()
            .name("run".into())
            .spawn(move || {
                // With nobody to hear it, the watch is over.
                let mut hear = |stream, bytes: &[u8]| {
                    let _ = events.send(Event::Heard(stream, bytes.to_vec()));
                };
                let code = machine.run(&words, &mut hear, &mut stops);
                // Before the end is told, after which `dukovo` may exit.
                drop(machine);
                let _ = events.send(Event::Ended(code));
            })
            .context(|| "starting a thread for the app".to_string())?;
        self.run = Some(Run { app, log, turn, change, stop, stopped: false, said: false });
        Ok(())
    }

    /// The run that went on ended, with `code`.
    fn run_ended(&mut self, code: Result<i32>) -> Result<()> {
        let Some(run) = self.run.take() else { return Ok(()) };
        let outcome = run.log.finish();
        self.ended |= outcome.end.is_some();
        self.seen = Some(outcome.seen.clone());
        // One that was ended before it heard has left what it was to begin
        // with. One that ended by itself is not gone back to, as its
        // recording may be what ends it.
        self.goes_on = run.stopped && (outcome.heard || self.goes_on);
        self.unkept.clone_from(&outcome.unkept);
        let code = code?;
        let Some(machine) = self.machine.as_ref().filter(|_| !self.over) else { return Ok(()) };
        let (say, app) = (self.env.say, &*run.app);
        let end = outcome.end.as_ref();
        let code = end.map_or(code, |end| end.code);
        let why = end.and_then(|end| end.why.as_deref());
        if why.is_none() && run.turn.was_taken() {
            say.news(Tone::Notice, "ended", STARTED_BY_ANOTHER, &[]);
            self.over = true;
            return Ok(());
        }
        // A command says by its code what it found, which is no bad end.
        let is_bad = code != 0 && !(app.kind == Kind::Command && end.is_some());
        // One that was told to end for the next version ends by a signal,
        // and still says why if it fell over that.
        if !run.stopped && !outcome.started && code != 0 {
            say.error(&not_started(machine.name()));
        } else if why.is_some() || (!run.stopped && is_bad) {
            say_bad_end(self.env, machine.name(), app, &outcome, code)?;
        } else if !run.stopped {
            say.news(Tone::Faint, "ended", &format!("with code {code}"), &[("code", json!(code))]);
        }
        match self.next.take() {
            Some(change) => self.start(change)?,
            None => say.news(Tone::Faint, "waiting", "for a change, to start it again", &[]),
        }
        Ok(())
    }

    /// Says what all the runs showed of the permissions. Without one, all
    /// there was is Ctrl+C.
    fn finish(&self) -> Result<Option<u8>> {
        let (Some((app, _)), Some(seen)) = (&self.app, &self.seen) else {
            return Ok(Some(INTERRUPTED));
        };
        advise(self.env, app, self.ended, &seen.end())?;
        Ok(None)
    }

    /// Says once of each run that it is there: an app with a window when
    /// that shows itself, any other when it starts.
    fn say_running(&mut self) {
        let (Some(run), Some((app, _)), Some(machine)) = (&mut self.run, &self.app, &self.machine)
        else {
            return;
        };
        self.shows |= run.log.has_shown();
        let has_window = app.kind == Kind::App && self.shows;
        let is_there = if has_window { run.log.has_shown() } else { run.log.has_started() };
        let is_first = run.change.saved.is_none();
        // That it runs is said of the first without waiting for its window.
        if run.said || !(is_there || (is_first && run.log.has_started())) {
            return;
        }
        run.said = true;
        let say = self.env.say;
        if is_first {
            let folder = shown_path(self.folder, std::env::home_dir().as_deref());
            let text = format!("{} on {}, following {folder}", app.name, machine.name());
            let fields = [
                ("id", json!(app.id)),
                ("machine", json!(machine.name())),
                ("folder", json!(self.folder)),
            ];
            say.news(Tone::Good, "running", &text, &fields);
            return;
        }
        let word = if has_window { "shown" } else { "started" };
        let change = run.change.clone();
        let played = run.log.played().cloned().map(|played| match (played, self.unkept.take()) {
            (Played::Not { .. }, Some(error)) => Played::Not { error },
            (played, _) => played,
        });
        self.say_there(&change, word, played.as_ref());
    }

    /// Says that the app with `change` is there, which `word` says how, and
    /// how much of what it `played` was kept.
    fn say_there(&self, change: &Change, word: &str, played: Option<&Played>) {
        let say = self.env.say;
        let time = time(say);
        let since = change.saved.and_then(|saved| saved.elapsed().ok()).unwrap_or_default();
        let files = said_files(&change.files, self.folder);
        if let Some((what, why)) = played.and_then(Played::misfit) {
            say.lines(&format!("{time}  {files}  {}", say.tone(Tone::Notice, &format!("{what}:"))));
            say.lines(&format!("          {}", say.tone(Tone::Notice, &why)));
        } else {
            let kept = if played.is_some() { ", everything kept" } else { "" };
            let done = say.tone(Tone::Good, word);
            say.lines(&format!("{time}  {files}  {done} in {:.1} s{kept}", since.as_secs_f32()));
        }
        say.object(&json!({
            "kind": word, "files": change.files, "seconds": since.as_secs_f32(),
            "played": played.map(Played::object),
        }));
    }

    /// Says that the app with `change` `cannot` be shown.
    fn say_failed(&self, change: &Change, cannot: &str) {
        // One that was told to end makes room for the version before this.
        let stays = self.run.as_ref().is_some_and(|run| !run.stopped);
        let rest = if stays { ", the app stays as it is" } else { "" };
        let say = self.env.say;
        let files = match said_files(&change.files, self.folder) {
            // The first build has no files.
            files if files.trim().is_empty() => "the app".to_string(),
            files => files,
        };
        say.lines(&format!("{}  {files}  {}{rest}", time(say), say.tone(Tone::Bad, cannot)));
        say.object(&json!({ "kind": "failed", "text": cannot, "files": change.files }));
    }

    /// Says the first of `problems`, and how many more there are.
    fn say_problems(&self, problems: &[&Problem]) {
        problems.iter().take(PROBLEMS_SHOWN).for_each(|problem| self.say_problem(problem));
        if let Some(more @ 1..) = problems.len().checked_sub(PROBLEMS_SHOWN) {
            self.env.say.lines(&format!("and {more} more"));
        }
    }

    /// Says a problem: what is wrong, and below it the line it is in with
    /// the place marked.
    fn say_problem(&self, problem: &Problem) {
        let say = self.env.say;
        say.object(&object_of(problem));
        let (word, tone) = match problem.level {
            Level::Error => ("error", Tone::Bad),
            Level::Warning => ("warning", Tone::Notice),
        };
        let mut message = problem.message.lines().map(|line| printable(line, TEXT_MOST));
        let first = message.next().unwrap_or_default();
        say.lines(&format!("{}: {first}", say.tone(tone, word)));
        message.for_each(|line| say.lines(&format!("  {line}")));
        let Some(file) = &problem.file else {
            // What Cargo says has its reasons in the lines after the first.
            let rest = problem.rendered.lines().skip(1).filter(|line| !line.trim().is_empty());
            rest.take(PROBLEMS_SHOWN)
                .for_each(|line| say.lines(&format!("  {}", printable(line, TEXT_MOST))));
            return;
        };
        let place = format!("{}:{}", below(file, self.folder), problem.line);
        let (text, marks) = marked_text(problem);
        say.lines(&format!("  {}    {text}", say.tone(Tone::Place, &place)));
        if !marks.is_empty() {
            let left = " ".repeat(2 + place.chars().count() + 4);
            say.lines(&format!("{left}{}", say.tone(tone, &marks)));
        }
    }
}

/// The time of day, for a line that begins with it.
fn time(say: Say) -> String {
    say.tone(Tone::Faint, &times::clock(times::now()))
}

/// Whether Cargo says `line` at each build: that it compiles one of the
/// person's own packages, which it names with its folder, and that it is
/// done. Any other tells why a build takes longer than the last.
fn is_usual(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("Finished ") || (line.starts_with("Compiling ") && line.ends_with(')'))
}

/// The line of code of `problem` without the space before it, and the marks
/// below the part it is about. A tab is one place wide in both.
fn marked_text(problem: &Problem) -> (String, String) {
    let text = printable(problem.text.trim_end(), TEXT_MOST);
    let space = text.chars().take_while(|letter| *letter == ' ').count();
    let end = text.chars().count();
    let at = |mark: u32| usize::try_from(mark).unwrap_or(end).clamp(space, end) - space;
    let (from, to) = (at(problem.marked.0), at(problem.marked.1));
    // One that ends where it begins is between two characters.
    let marks = if text.is_empty() { 0 } else { (to - from).max(1) };
    (text.chars().skip(space).collect(), " ".repeat(from) + &"^".repeat(marks))
}

/// A problem for a program.
fn object_of(problem: &Problem) -> Value {
    json!({
        "kind": match problem.level {
            Level::Error => "problem",
            Level::Warning => "warning",
        },
        "code": problem.code,
        "text": problem.message,
        "file": problem.file,
        "line": problem.line,
        "column": problem.column,
        "rendered": problem.rendered,
    })
}

/// The files that changed, as one column of a line: the first, and how many
/// more there are.
fn said_files(files: &[PathBuf], folder: &Path) -> String {
    let first = files.first().map_or_default(|file| below(file, folder));
    let text = match files.len() {
        0 | 1 => first,
        many => format!("{first} and {} more", many - 1),
    };
    format!("{text:<FILES_WIDTH$}")
}

/// The path of `file` from `folder`, or the whole of it.
fn below(file: &Path, folder: &Path) -> String {
    let path = file.strip_prefix(folder).unwrap_or(file).display().to_string();
    printable(&if cfg!(windows) { path.replace('\\', "/") } else { path }, TEXT_MOST)
}

#[cfg(test)]
mod tests;
