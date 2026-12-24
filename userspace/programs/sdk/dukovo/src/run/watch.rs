// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo run --watch`: the app is built, sent and started again each time
//! its files change (design 8.3 and 8.5, ADR 1247).
//!
//! The next version is built and sent while the last one runs, so that the
//! app is away only between its end and its start. Code that does not build
//! leaves the app as it is, and an app that ends waits for the next change:
//! only Ctrl+C ends the watch, or another run of the same app. What the app
//! was refused and used is said once at that end, of all its starts.
//!
//! One thread shows everything. Each other hands it what it hears: the watch
//! its news ([`app_watch`]), one for each start of the app what that writes,
//! one Ctrl+C, and one the test machine, which starts beside the first build.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant, SystemTime};

use app_build::bundle::{Bundle, Kind};
use app_build::{Context, Result};
use app_watch::{Level, News, Problem, Wanted, Watch};
use serde_json::{Value, json};

use super::log::Log;
use super::{
    App, Options, STARTED_BY_ANOTHER, Seen, Shown, Turn, Where, advise, app_of, making,
    not_started, say_bad_end, seen_before, send,
};
use crate::machine::{self, Machine, Stream};
use crate::pack::Again;
use crate::say::{self, Say, Tone, printable, shown_path};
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
    /// The machine, or why there is none, and what was said on the way.
    Opened(Result<Box<dyn Machine>>, Vec<String>),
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
    // From here on programs of their own process group run, which Ctrl+C
    // does not reach.
    hear_ctrl_c(events.clone());
    if machine.is_none() {
        let (env, place, sdk) = (env.clone(), place.clone(), bundle.sdk.clone());
        let events = events.clone();
        std::thread::spawn(move || {
            let (machine, said) = say::hold(|| place.open(&env, &sdk));
            // With nobody to hear it, the watch is over.
            let _ = events.send(Event::Opened(machine, said));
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
    let watch = Watch::start(project, Wanted::ForDukovo, news)?;
    let mut follower = Follower::new(env, options, folder, &mut stage, events, machine);
    let ended = follower.follow(&heard);
    follower.end_run(&heard);
    // First, or the watch would wait for its last news to be heard.
    drop(heard);
    drop(watch);
    ended
}

/// Has Ctrl+C from now on told to `events`. At the second one `dukovo` ends,
/// whatever it waits for, once what runs had [`LAST_TIME`] to be ended.
fn hear_ctrl_c(events: SyncSender<Event>) {
    std::thread::spawn(move || {
        let mut pressed = machine::ctrl_c();
        for _ in 0..2 {
            pressed.blocking_recv();
            let events = events.clone();
            // On a thread of its own, since there may be no room for more
            // events while the next Ctrl+C has to be heard.
            std::thread::spawn(move || events.send(Event::Stop));
        }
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
    /// None while it starts.
    machine: Option<Arc<dyn Machine>>,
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
    run: Option<Run>,
    /// What the runs until now showed of the permissions, between two.
    seen: Option<Seen>,
    /// Whether one of them said how it ended.
    ended: bool,
    /// Whether the last build failed.
    wrong: bool,
    /// The warnings of the last build, which are not said again.
    warned: Vec<Problem>,
    /// Whether Ctrl+C was pressed.
    over: bool,
}

impl<'a> Follower<'a> {
    fn new(
        env: &'a Env,
        options: &'a Options<'a>,
        folder: &'a Path,
        stage: &'a mut Stage<'a>,
        events: SyncSender<Event>,
        machine: Option<Arc<dyn Machine>>,
    ) -> Follower<'a> {
        Follower {
            env,
            options,
            folder,
            stage,
            events,
            machine,
            program: None,
            building: None,
            waiting: Change::default(),
            next: None,
            app: None,
            run: None,
            seen: None,
            ended: false,
            wrong: false,
            warned: Vec::new(),
            over: false,
        }
    }

    /// Does what each event asks for, until the watch is over.
    fn follow(&mut self, heard: &Receiver<Event>) -> Result<Option<u8>> {
        for event in heard {
            if let ControlFlow::Break(code) = self.hear(event)? {
                return Ok(code);
            }
        }
        Ok(None)
    }

    /// Ends the run that goes on, if one does, and waits for its end.
    fn end_run(&mut self, heard: &Receiver<Event>) {
        let Some(run) = &mut self.run else { return };
        run.stop();
        let began = Instant::now();
        while let Some(left) = END_TIME.checked_sub(began.elapsed())
            && !matches!(heard.recv_timeout(left), Ok(Event::Ended(_)) | Err(_))
        {}
    }

    fn hear(&mut self, event: Event) -> Result<ControlFlow<Option<u8>>> {
        match event {
            Event::News(news) => self.news(news)?,
            Event::Opened(machine, said) => {
                say::release(&said);
                self.machine = Some(Arc::from(machine?));
                self.show()?;
            }
            Event::Heard(stream, bytes) => {
                // Line by line, so that what the app writes from its start on
                // comes after the line that says that it runs.
                for line in bytes.split_inclusive(|byte| *byte == b'\n') {
                    if let Some(run) = &mut self.run {
                        run.log.hear(stream, line);
                    }
                    self.say_running();
                }
            }
            Event::Ended(code) => return self.run_ended(code),
            Event::Stop => {
                let again = std::mem::replace(&mut self.over, true);
                self.next = None;
                match &mut self.run {
                    Some(run) if again => run.stop_at_once(),
                    Some(run) => run.stop(),
                    None if self.app.is_none() => {
                        return Ok(ControlFlow::Break(Some(INTERRUPTED)));
                    }
                    None => return self.finish(),
                }
            }
        }
        Ok(ControlFlow::Continue(()))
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
                if self.program.is_none() && self.machine.is_none() {
                    say.news(Tone::Faint, "waiting", "for the test machine", &[]);
                }
                say.object(&json!({ "kind": "built", "seconds": took.as_secs_f32() }));
                let new = warnings.iter().filter(|warning| {
                    !self.warned.iter().any(|known| known.message == warning.message)
                });
                new.take(PROBLEMS_SHOWN).for_each(|warning| self.say_problem(warning));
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
                self.say_problems(&problems);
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
    /// once the one that runs has ended.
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
        let words = send(machine.as_ref(), &app, self.options, self.app.is_none())?;
        drop(making);
        self.app = Some((Arc::new(app), words));
        match &mut self.run {
            Some(run) => {
                run.stop();
                self.next = Some(self.next.take().unwrap_or_default().with(change));
                Ok(())
            }
            None => self.start(change),
        }
    }

    /// Starts the app that is on the machine.
    fn start(&mut self, change: Change) -> Result<()> {
        let (Some(machine), Some((app, words))) = (&self.machine, &self.app) else {
            return Ok(());
        };
        let app = Arc::clone(app);
        let turn = Turn::take(&app.keep(), machine.name())?;
        let mut seen = self.seen.take().unwrap_or_else(|| seen_before(self.env, &app));
        seen.again(app.program.as_deref().unwrap_or(Path::new("")));
        let command = app.kind == Kind::Command;
        let shown = Shown { machine: machine.name().to_string(), command, told: true };
        let log = Log::new(self.env.say, shown, seen);
        let (stop, mut stops) = tokio::sync::mpsc::channel(2);
        let (machine, words, events) = (Arc::clone(machine), words.clone(), self.events.clone());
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
    fn run_ended(&mut self, code: Result<i32>) -> Result<ControlFlow<Option<u8>>> {
        let Some(run) = self.run.take() else { return Ok(ControlFlow::Continue(())) };
        let outcome = run.log.finish();
        self.ended |= outcome.end.is_some();
        self.seen = Some(outcome.seen.clone());
        let code = code?;
        if self.over {
            return self.finish();
        }
        let Some(machine) = &self.machine else { return Ok(ControlFlow::Continue(())) };
        let (say, app) = (self.env.say, &*run.app);
        let end = outcome.end.as_ref();
        let code = end.map_or(code, |end| end.code);
        let why = end.and_then(|end| end.why.as_deref());
        if why.is_none() && run.turn.was_taken() {
            say.news(Tone::Notice, "ended", STARTED_BY_ANOTHER, &[]);
            return self.finish();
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
        Ok(ControlFlow::Continue(()))
    }

    /// Says what all the runs showed of the permissions.
    fn finish(&mut self) -> Result<ControlFlow<Option<u8>>> {
        if let (Some((app, _)), Some(seen)) = (&self.app, &self.seen) {
            advise(self.env, app, self.ended, &seen.end())?;
        }
        Ok(ControlFlow::Break(None))
    }

    /// Says once of each run that it is there: an app with a window when
    /// that shows itself, any other when it starts.
    fn say_running(&mut self) {
        let (Some(run), Some((app, _)), Some(machine)) = (&mut self.run, &self.app, &self.machine)
        else {
            return;
        };
        let has_window = app.kind == Kind::App;
        let is_there = if has_window { run.log.has_shown() } else { run.log.has_started() };
        let is_first = run.change.saved.is_none();
        // That it runs is said of the first without waiting for its window.
        if run.said || !(is_there || (is_first && run.log.has_started())) {
            return;
        }
        run.said = true;
        let say = self.env.say;
        let time = time(say);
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
        let since = run.change.saved.and_then(|saved| saved.elapsed().ok()).unwrap_or_default();
        let word = if has_window { "shown" } else { "started" };
        let files = said_files(&run.change.files, self.folder);
        let done = say.tone(Tone::Good, word);
        say.lines(&format!("{time}  {files}  {done} in {:.1} s", since.as_secs_f32()));
        say.object(&json!({
            "kind": word, "files": run.change.files, "seconds": since.as_secs_f32(),
        }));
    }

    /// Says that the app with `change` `cannot` be shown.
    fn say_failed(&self, change: &Change, cannot: &str) {
        let rest = if self.run.is_some() { ", the app stays as it is" } else { "" };
        let say = self.env.say;
        let files = match said_files(&change.files, self.folder) {
            // The first build has no files.
            files if files.trim().is_empty() => "the app".to_string(),
            files => files,
        };
        say.lines(&format!("{}  {files}  {}{rest}", time(say), say.tone(Tone::Bad, cannot)));
        say.object(&json!({ "kind": "failed", "text": cannot, "files": change.files }));
    }

    fn say_problems(&self, problems: &[Problem]) {
        self.env.say.lines("");
        let errors = problems.iter().filter(|problem| problem.level == Level::Error);
        let count = errors.clone().count();
        errors.take(PROBLEMS_SHOWN).for_each(|problem| self.say_problem(problem));
        if let Some(more @ 1..) = count.checked_sub(PROBLEMS_SHOWN) {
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
