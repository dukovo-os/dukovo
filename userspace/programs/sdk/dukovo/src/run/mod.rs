// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo run`: the app on a Dukovo, from its folder (design 6, ADR 1244).
//!
//! The app is built and its bundle folder made and signed with the
//! developer key, the folder is sent to the machine, and `bundle develop`
//! runs it there, writing news that [`log`] shows. The test machine is
//! started while Cargo builds. [`package`] does the same with a `.dkv` file
//! of somebody else.
//!
//! When a run stops short, the last line it wrote says which step it was:
//! `built`, `started` (the machine), `running` (the app). What `bundle
//! develop` says on its standard error comes through as it is, and a bad
//! end leaves a report in `target/dukovo/`. With `--watch` all of it happens
//! again at each change of the code ([`watch`]).

mod advice;
pub mod frames;
mod log;
mod package;
mod recorded;
mod report;
mod reread;
mod watch;

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use app_build::bundle::{Bundle, Kind};
use app_build::cargo::Profile;
use app_build::{Context, Error, Result};
use dkv::develop::{FromFolder, id_of};
use serde_json::json;

use crate::Env;
use crate::advice::Advice;
use crate::check;
use crate::cli::{Command, Given, Group, flag};
use crate::key;
use crate::machine::{self, Machine, Wanted};
use crate::offers;
use crate::pack::{self, For, Staged};
use crate::packages::{self, Part};
use crate::permissions::{self, Asked};
use crate::played::{self, Played};
use crate::say::{Held, Tone};
use crate::times;
use crate::trace::{self, Kept, Watched};
use crate::work;

use self::advice::Seen;
use self::log::{Log, Outcome, Shown};

/// The folder of apps below the person's home on the machine. An app keeps
/// its folder, so that the next run sends only what changed.
const THERE: &str = ".cache/dukovo";
/// The word that has `bundle develop` run an app apart from the developer's
/// own build of it.
const PACKAGE: &str = "--package";
/// The recording an app begins with, in its bundle's folder.
const RECORDING: &str = "dukovo-replay.jsonl";
/// The files one run can hand to the app: more is a mistake in a script.
const OPEN_MOST: usize = 32;
/// What ended a run that a later one took the place of.
const STARTED_BY_ANOTHER: &str = "another `dukovo run` of this app started it again";
/// The options that only a test machine can do.
const TEST_MACHINE_ONLY: [&str; 5] = ["release-id", "headless", "name", "memory", "cpus"];

/// `dukovo run`.
pub const RUN: Command = Command {
    name: "run",
    group: Some(Group::Write),
    operands: "[FILE.dkv]",
    brief: "run it on a Dukovo (--watch follows the code)",
    help: "Builds the app, runs it from its folder on the test machine and shows what it\n\
           writes. What follows -- is given to the app. Ctrl+C stops it. With FILE.dkv,\n\
           runs that package instead, signed with your key. One that you did not sign\n\
           yourself runs apart from your own build, with no data and nothing allowed.\n\
           \n\
           With --text, an app that works in a terminal, as bundle.toml says with\n\
           terminal = true in [app], runs in this one: its input and output are yours,\n\
           and it is given --text before what follows --.",
    flags: &[
        flag("watch", None, "follow the code: build, send and start it again at each change"),
        flag("text", None, "run it in this terminal, and give it --text"),
        flag("on", Some("MACHINE"), "a computer `machine add` kept, or another test machine"),
        flag("here", None, "run it on this computer, which is a Dukovo"),
        flag("fresh", None, "empty the app's data first"),
        flag("open", Some("FILE"), "open the file with the app; may be given again"),
        flag("release-id", None, "run under its own ID, without .dev (test machine only)"),
        flag("headless", None, "show no window of the test machine"),
        flag("name", Some("NAME"), "a test machine of that name"),
        flag("memory", Some("MB"), "the test machine's memory"),
        flag("cpus", Some("N"), "the test machine's processors"),
    ],
    words: &[],
    run: Some(run),
};

/// Where an app is run.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Where {
    /// On this computer, which is a Dukovo.
    Here,
    /// On a computer `dukovo machine add` kept.
    Computer(Wanted),
    /// On a test machine.
    TestMachine(Wanted),
}

impl Where {
    /// The place the options name, for an app of the SDK `sdk`, on a
    /// computer that runs `system`.
    fn of(env: &Env, given: &Given, sdk: &str, system: &str) -> Result<Where> {
        let (here, on) = (given.has("here"), given.value("on"));
        // Said by `dukovo replay`, which opens a window without it.
        let machine = given.has("machine");
        if let (true, Some(_)) = (here || machine, on) {
            let other = if here { "here" } else { "machine" };
            return Err(Error::new(format!(
                "--{other} and --on name two places; give one of them"
            )));
        }
        if machine && system == "radix" {
            return Err(Error::new("there is no test machine on Dukovo")
                .hint("Without --machine the app runs on this computer."));
        }
        let wanted = |name: Option<&str>| -> Result<Wanted> {
            Ok(Wanted {
                name: name.map(String::from),
                sdk: sdk.to_string(),
                headless: given.has("headless"),
                memory: machine::memory_asked(given)?,
                cpus: machine::cpus_asked(given)?,
            })
        };
        let place = match on {
            _ if here || (system == "radix" && on.is_none()) => Where::Here,
            Some(name) if machine::is_computer(&env.home, name)? => {
                Where::Computer(wanted(Some(name))?)
            }
            Some(name) if machine::has_test_machine(&env.home, sdk, name) => {
                if given.value("name").is_some_and(|other| other != name) {
                    return Err(Error::new("--on and --name name two test machines"));
                }
                Where::TestMachine(wanted(Some(name))?)
            }
            Some(name) => {
                return Err(Error::new(format!("there is no machine `{name}`")).hint(
                    "`dukovo machine list` shows them, and `dukovo machine add USER@HOST` keeps \
                     a computer.",
                ));
            }
            None => {
                let name = given.value("name");
                if let Some(name) = name
                    && machine::is_computer(&env.home, name)?
                {
                    return Err(Error::new(format!("{name} is a computer, not a test machine"))
                        .hint(format!("`dukovo run --on {name}` runs the app there.")));
                }
                Where::TestMachine(wanted(name)?)
            }
        };
        if !matches!(place, Where::TestMachine(_))
            && let Some(flag) = TEST_MACHINE_ONLY.iter().find(|flag| given.has(flag))
        {
            return Err(Error::new(format!("--{flag} works on the test machine only")));
        }
        Ok(place)
    }

    /// What it is called in a question, before it is open.
    fn name(&self) -> String {
        match self {
            Where::Here => "this computer".to_string(),
            Where::Computer(wanted) => wanted.name.clone().unwrap_or_default(),
            Where::TestMachine(wanted) => match &wanted.name {
                None => "the test machine".to_string(),
                Some(name) => format!("the test machine {name}"),
            },
        }
    }

    /// The parts of the SDK that running there takes.
    fn parts(&self, kind: Kind) -> Vec<Part> {
        let mut parts = Vec::new();
        if kind != Kind::Files {
            parts.push(Part::Rust);
        }
        if matches!(self, Where::TestMachine(_)) {
            parts.push(Part::Machine);
        }
        parts
    }

    /// The machine there, started and signed in to.
    fn open(&self, env: &Env, sdk: &str) -> Result<Box<dyn Machine>> {
        match self {
            Where::Here => machine::here(sdk),
            Where::Computer(wanted) | Where::TestMachine(wanted) => machine::open(env, wanted),
        }
    }
}

/// An app that is ready to be run from its bundle folder.
#[derive(Debug)]
struct App {
    /// The bundle's folder, which is signed.
    folder: PathBuf,
    id: String,
    name: String,
    version: String,
    sdk: String,
    kind: Kind,
    /// The program that was built here, with the lines of its code.
    program: Option<PathBuf>,
    /// Cargo's target folder of the app, or one that stands for it: advice
    /// and reports are kept in its `dukovo` folder.
    target: PathBuf,
    /// What it asks for. None where its `bundle.toml` is not at hand, and
    /// then there is no advice to give.
    asked: Option<Vec<Asked>>,
    /// Whether it is a build of the developer's, or a package that they did
    /// not sign.
    what: FromFolder,
}

impl App {
    /// The folder of what `dukovo` keeps about the app.
    fn keep(&self) -> PathBuf {
        self.target.join("dukovo")
    }

    /// Its folder on a machine. A package has another than the developer's
    /// own build, which would else start as what is there.
    fn there(&self) -> String {
        format!("{THERE}/{}", apart(&self.id, self.what))
    }
}

/// What tells the app `id` apart, which is `what`, in the names of folders:
/// its ID for the developer's own build, and for a package the ID it runs
/// under.
fn apart(id: &str, what: FromFolder) -> String {
    match what {
        FromFolder::Build => id.to_string(),
        FromFolder::Package => id_of(id, what),
    }
}

/// The recording that an app begins with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Begins {
    /// Its file, on this computer.
    pub recording: PathBuf,
    /// The step it is played up to, if not to its end.
    pub to: Option<usize>,
}

/// What the line asks of `bundle develop`.
#[derive(Debug, Default)]
struct Options<'a> {
    fresh: bool,
    release_id: bool,
    /// The files to open with the app, on this computer.
    open: Vec<PathBuf>,
    /// The words for the app.
    words: &'a [String],
    /// Whether its next version goes on where it stands.
    watched: bool,
    /// The recording it begins with.
    begins: Option<&'a Begins>,
    /// What of it is traced.
    trace: Option<Watched>,
    /// Whether it runs in this terminal, and is given --text.
    text: bool,
    /// Whether this terminal asks for no color, with `NO_COLOR`.
    no_color: bool,
}

impl<'a> Options<'a> {
    fn of(env: &Env, given: &'a Given) -> Result<Options<'a>> {
        let open: Vec<PathBuf> =
            given.values("open").iter().map(|file| env.here.join(file)).collect();
        if open.len() > OPEN_MOST {
            return Err(Error::new(format!("--open is given at most {OPEN_MOST} times")));
        }
        Ok(Options {
            fresh: given.has("fresh"),
            release_id: given.has("release-id"),
            open,
            words: &given.rest,
            watched: given.has("watch"),
            begins: None,
            trace: None,
            text: given.has("text"),
            no_color: std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()),
        })
    }

    /// What is asked of an app of the kind `kind` through its environment
    /// (`dukui`'s `app::past`), which `goes_on` where another stood, or not,
    /// and which says when it shows.
    fn asks(&self, kind: Kind, goes_on: bool) -> Vec<String> {
        let mut asks = Vec::new();
        if self.watched && kind == Kind::App {
            asks.push(format!("DUKUI_RECORD={}", if goes_on { "next" } else { "1" }));
        }
        if let Some(begins) = self.begins {
            // As the app sees its own folder.
            asks.push(format!("DUKUI_REPLAY={RECORDING}"));
            asks.extend(begins.to.map(|step| format!("DUKUI_REPLAY_TO={step}")));
        }
        if kind == Kind::App {
            asks.push("DUKUI_TELL=1".into());
        }
        asks
    }
}

fn run(env: &Env, given: &Given) -> Result<()> {
    if let Some(code) = drive(env, given)? {
        // Everything the run held, the machine among it, is let go by now.
        std::process::exit(i32::from(code));
    }
    Ok(())
}

/// Runs what the line names, and gives the exit code the command has when
/// that is not 0.
fn drive(env: &Env, given: &Given) -> Result<Option<u8>> {
    if given.has("text") {
        if given.has("watch") {
            return Err(Error::new("--text takes the terminal, so it does not go with --watch"));
        }
        if !given.operands.is_empty() {
            return Err(Error::new("--text runs the project here, and is given no file"));
        }
    }
    match given.operands.as_slice() {
        [] => project(env, given, None),
        [_] if given.has("watch") => {
            Err(Error::new("--watch follows the code of a project, and is given no file"))
        }
        [file] if Path::new(file).extension().is_some_and(|e| e == dkv::EXTENSION) => {
            package::run(env, given, &env.here.join(file))
        }
        [word] => Err(Error::new(format!("`{word}` is not a .{} file", dkv::EXTENSION))
            .hint(format!("`dukovo run -- {word}` gives the word to the app."))),
        [_, more, ..] => Err(Error::new(format!("`{more}` is one word too many"))),
    }
}

/// Starts the app of the project at hand on a Dukovo with a recording.
pub fn replay(env: &Env, given: &Given, begins: &Begins) -> Result<()> {
    if let Some(code) = project(env, given, Some(begins))? {
        std::process::exit(i32::from(code));
    }
    Ok(())
}

/// A run that was traced, and what tells its lines.
#[derive(Debug)]
pub struct Traced {
    /// What came of it.
    pub kept: Kept,
    /// The program, with the lines of its code.
    pub program: Option<PathBuf>,
    /// The folder of the project.
    pub project: PathBuf,
}

/// Runs the app of the project at hand until it ends, traced as `watched`
/// says. One that ends badly has said so, and its trace is as good as any.
///
/// # Errors
///
/// If it does not build or start.
pub fn trace(env: &Env, given: &Given, watched: Watched) -> Result<Traced> {
    let ready = Ready::at_hand(env, given)?;
    let options = Options { trace: Some(watched), ..Options::of(env, given)? };
    let (app, ran) = ready.run(env, &options)?;
    let kept = ran.trace.ok_or_else(|| Error::new("nothing of the app was traced"))?;
    Ok(Traced { kept, program: app.program, project: ready.folder })
}

/// Runs the app of the project at hand, which may begin with a recording.
fn project(env: &Env, given: &Given, begins: Option<&Begins>) -> Result<Option<u8>> {
    let ready = Ready::at_hand(env, given)?;
    let options = Options { begins, ..Options::of(env, given)? };
    if given.has("watch") {
        let Ready { folder, bundle, place, key } = &ready;
        return watch::run(env, place, folder, bundle, &options, key);
    }
    Ok(ready.run(env, &options)?.1.code)
}

/// A project that can be run, with all that running it takes.
struct Ready {
    folder: PathBuf,
    bundle: Bundle,
    place: Where,
    key: dkv::minisign::SecretKey,
}

impl Ready {
    /// The project at hand, to be run where the line says.
    fn at_hand(env: &Env, given: &Given) -> Result<Ready> {
        let folder = work::app_folder(env)?;
        let bundle = Bundle::read(&folder)?;
        if bundle.kind == Kind::Files {
            return Err(Error::new("a bundle of files has nothing to run")
                .hint("`dukovo pack` puts the files in a .dkv file."));
        }
        if given.has("text") && !bundle.terminal {
            return Err(not_for_a_terminal(bundle.kind));
        }
        let place = Where::of(env, given, &bundle.sdk, std::env::consts::OS)?;
        // A mistake in the project is said before anything is fetched or
        // started.
        let read = check::of_project(&folder)?;
        pack::stop_before_build(env, &read, For::Run, pack::writes_the_folder(env))?;
        // Both are needed before the two threads of a build start, which then
        // ask nothing and make nothing twice.
        let key = key::signing(env)?;
        packages::need(env, &bundle.sdk, &place.parts(bundle.kind))?;
        Ok(Ready { folder, bundle, place, key })
    }

    /// Builds it and runs it once.
    fn run(&self, env: &Env, options: &Options<'_>) -> Result<(App, Ran)> {
        let Ready { folder, bundle, place, key } = self;
        let making = making(env, &bundle.id)?;
        let profile = options.trace.map_or(Profile::Run, |watched| watched.profile);
        let (machine, staged) = build_and_open(env, place, &bundle.sdk, profile)?;
        // A trace is of the app alone, with nothing at work beside it.
        let _behind = match options.trace {
            None => offers::behind(env, &staged, ". AI clients see it from the next run on")?,
            Some(_) => None,
        };
        if let Some(begins) = options.begins {
            // Before it is signed: a folder holds only what was. The next run
            // makes the folder anew without it.
            let recording = std::fs::read(&begins.recording)
                .context(|| format!("reading {}", begins.recording.display()))?;
            let there = staged.folder.join(RECORDING);
            std::fs::write(&there, recording).context(|| format!("writing {}", there.display()))?;
        }
        pack::sign(&staged.folder, key, times::now())?;
        // Of an app that is traced the machine does not say what it used.
        let asked = match options.trace {
            Some(_) => None,
            None => Some(permissions::asked(&permissions::read_bundle(folder)?)),
        };
        let app = app_of(staged, bundle, asked)?;
        let ran = develop(env, machine.as_ref(), &app, options, making)?;
        Ok((app, ran))
    }
}

/// Holds off every other run of the app `id` on this computer until what it
/// gives is dropped: each makes, signs and sends the same folder, and two at
/// once would send a part of either.
fn making(env: &Env, id: &str) -> Result<File> {
    let folder = env.home.data().join("run");
    std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    let path = folder.join(format!("{id}.lock"));
    let locking = || format!("locking {}", path.display());
    let file = File::create(&path).context(locking)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let text = "for another `dukovo run` of this app to send it";
            env.say.news(Tone::Faint, "waiting", text, &[]);
            file.lock().context(locking)?;
        }
        Err(TryLockError::Error(why)) => return Err(why).context(locking),
    }
    Ok(file)
}

/// The app `staged` is, with what it asks for.
fn app_of(staged: Staged, bundle: &Bundle, asked: Option<Vec<Asked>>) -> Result<App> {
    let target = staged.builds.parent().unwrap_or(&staged.builds).to_path_buf();
    Ok(App {
        folder: staged.folder,
        id: bundle.id.clone(),
        name: bundle.name.clone(),
        version: staged.project.version()?.to_string(),
        sdk: bundle.sdk.clone(),
        kind: bundle.kind,
        program: staged.program,
        target,
        asked,
        what: FromFolder::Build,
    })
}

/// Builds the app as `profile` and opens the machine. A test machine starts while Cargo
/// builds, and what it says waits until the build has ended.
fn build_and_open(
    env: &Env,
    place: &Where,
    sdk: &str,
    profile: Profile,
) -> Result<(Box<dyn Machine>, Staged)> {
    let build = || pack::stage_app(env, profile, For::Run);
    if *place == Where::Here {
        // A computer that is no Dukovo is said before the build, not after.
        let machine = place.open(env, sdk)?;
        return Ok((machine, build()?));
    }
    if !matches!(place, Where::TestMachine(_)) {
        // Signing in to a computer may ask for a passphrase, which must not
        // be typed over Cargo's lines.
        let staged = build()?;
        return Ok((place.open(env, sdk)?, staged));
    }
    let held = Held::new();
    std::thread::scope(|scope| {
        let starting = scope.spawn(|| held.during(|| place.open(env, sdk)));
        let staged = build();
        // What it says from here on tells what is waited for.
        if !held.release() && staged.is_ok() && !starting.is_finished() {
            env.say.news(Tone::Faint, "waiting", "for the test machine", &[]);
        }
        let machine = starting.join().unwrap_or_else(|why| std::panic::resume_unwind(why));
        let staged = staged?;
        Ok((machine?, staged))
    })
}

/// What came of a run.
#[derive(Debug)]
struct Ran {
    /// The exit code the command has when that is not 0.
    code: Option<u8>,
    /// The trace, for a run that was to have one.
    trace: Option<Kept>,
}

/// Sends the app to `machine`, which ends its [`making`], runs it there until
/// it ends, and says what the run showed.
fn develop(
    env: &Env,
    machine: &dyn Machine,
    app: &App,
    options: &Options<'_>,
    making: File,
) -> Result<Ran> {
    if options.text {
        let mut words = send(machine, app, options, true)?;
        if options.no_color {
            words = with(vec!["NO_COLOR=1".into()], words);
        }
        drop(making);
        let code = machine.terminal(&words)?;
        let code = (code != 0).then(|| exit_code(true, code));
        return Ok(Ran { code, trace: None });
    }
    let asks = options.asks(app.kind, false);
    let words = with(asks, send(machine, app, options, true)?);
    let begin = |watched: Watched| Kept::begin(&app.keep().join(trace::FILE), watched.data);
    let trace = options.trace.map(begin).transpose()?;
    drop(making);

    let turn = Turn::take(&app.keep(), machine.name())?;
    let command = app.kind == Kind::Command;
    let name = machine.name().to_string();
    let asked = options.begins.is_some();
    let shown = Shown { machine: name, command, told: false, asked };
    let mut log = Log::new(env.say, shown, seen_before(env, app)).tracing(trace);
    let mut hear = |stream, bytes: &[u8]| log.hear(stream, bytes);
    let code = machine.run(&words, &mut hear, &mut machine::ctrl_c())?;
    let mut outcome = log.finish();
    let trace = outcome.trace.take();
    let code = say_end(env, machine, app, options, &outcome, code, &turn)?;
    Ok(Ran { code, trace })
}

/// Says how a run ended with `code`, and gives the exit code the command has
/// for it when that is not 0.
fn say_end(
    env: &Env,
    machine: &dyn Machine,
    app: &App,
    options: &Options<'_>,
    outcome: &Outcome,
    code: i32,
    turn: &Turn,
) -> Result<Option<u8>> {
    let stopped = machine.interrupted();
    if !outcome.started && !stopped && code != 0 {
        let error = not_started(machine.name());
        return Err(if app.what == FromFolder::Package && is_usage(&outcome.log) {
            error.hint(format!(
                "Its Dukovo does not know `bundle develop {PACKAGE}`, which keeps a package you \
                 did not sign apart from your own build. `system-update` there brings it up to \
                 date."
            ))
        } else {
            error
        });
    }
    advise(env, app, outcome.end.is_some(), &outcome.seen.end())?;
    if stopped {
        return Ok(None);
    }
    let begins = options.begins.is_some();
    if begins && matches!(outcome.played, Some(Played::Not { .. })) {
        // For which it ended, and is not at fault.
        played::check(outcome.played.as_ref())?;
    }
    let ended = outcome.end.as_ref();
    let code = ended.map_or(code, |end| end.code);
    let why = ended.and_then(|end| end.why.as_deref());
    // A run that was replaced ends by a signal, which says nothing is wrong
    // with the app.
    if why.is_none() && turn.was_taken() {
        env.say.news(Tone::Notice, "ended", STARTED_BY_ANOTHER, &[]);
        return Ok(None);
    }
    let command = app.kind == Kind::Command;
    // A command says by its code what it found, which is no bad end.
    if why.is_some() || (code != 0 && !(command && ended.is_some())) {
        say_bad_end(env, machine.name(), app, outcome, code)?;
        return Ok(Some(exit_code(command, code)));
    }
    if begins {
        played::check(outcome.played.as_ref())?;
    }
    Ok((code != 0).then(|| exit_code(command, code)))
}

/// Sends the app and the files to open to `machine`, and gives the words
/// that run it there: for the first time, or again.
fn send(
    machine: &dyn Machine,
    app: &App,
    options: &Options<'_>,
    first: bool,
) -> Result<Vec<String>> {
    let there = app.there();
    machine.send(&app.folder, &there)?;
    let mut words = ["bundle", "develop", &there].map(String::from).to_vec();
    if !options.text {
        words.push("--news".into());
    }
    if app.what == FromFolder::Package {
        words.push(PACKAGE.into());
    }
    if options.fresh && first {
        words.push("--fresh".into());
    }
    for file in send_files(machine, app, &there, &options.open)? {
        words.extend(["--open".into(), file]);
    }
    if options.release_id {
        words.push("--release-id".into());
    }
    if let Some(watched) = options.trace {
        words.push("--trace".into());
        words.extend(watched.data.then(|| "--data".into()));
    }
    let text = options.text.then(|| "--text".to_string());
    if text.is_some() || !options.words.is_empty() {
        words.push("--".into());
        words.extend(text);
        words.extend_from_slice(options.words);
    }
    Ok(words)
}

/// The words that run `words` with the settings `asks` in its environment.
fn with(asks: Vec<String>, words: Vec<String>) -> Vec<String> {
    if asks.is_empty() {
        return words;
    }
    [vec!["env".to_string()], asks, words].concat()
}

/// What the runs before this one showed of the app's permissions, to go on
/// with.
fn seen_before(env: &Env, app: &App) -> Seen {
    let before = Advice::read(Path::new("."), Some(&app.target)).unwrap_or_else(|why| {
        env.say.news(Tone::Notice, "advice", &why.message, &[]);
        None
    });
    let program = app.program.as_deref().unwrap_or(Path::new(""));
    Seen::new(program, app.asked.as_deref().unwrap_or_default(), before.unwrap_or_default())
}

/// Why `--text` is refused for a project of the kind `kind` that does not
/// say it works in a terminal.
fn not_for_a_terminal(kind: Kind) -> Error {
    let why = "--text runs an app that works in a terminal, and bundle.toml does not say that \
               this one does";
    Error::new(why).hint(match kind {
        Kind::App => "Add these two lines to the end of bundle.toml:\n[app]\nterminal = true",
        _ => "A command runs in a terminal as it is: leave --text out.",
    })
}

/// Why nothing runs though `bundle develop` was asked to: it said that
/// itself.
fn not_started(machine: &str) -> Error {
    Error::new(format!("the app did not start on {machine}"))
}

/// Whether what bundle(1) said is how it is used, its answer to a word that
/// it does not know.
fn is_usage(said: &[String]) -> bool {
    said.iter().any(|line| line.contains("Usage: bundle "))
}

/// The exit code of `run` after the app ended badly or with `code`: that of
/// a `command`, which a script reads, and 1 for an app with a window.
fn exit_code(command: bool, code: i32) -> u8 {
    match u8::try_from(code) {
        Ok(code) if command && code != 0 => code,
        _ => 1,
    }
}

/// Copies the files of `--open` to a folder of their own on the machine and
/// gives their paths there.
fn send_files(
    machine: &dyn Machine,
    app: &App,
    there: &str,
    files: &[PathBuf],
) -> Result<Vec<String>> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let folder = app.keep().join("open");
    if folder.exists() {
        std::fs::remove_dir_all(&folder).context(|| format!("emptying {}", folder.display()))?;
    }
    std::fs::create_dir_all(&folder).context(|| format!("making {}", folder.display()))?;
    let mut names = Vec::new();
    for file in files {
        let name = file.file_name().and_then(|name| name.to_str());
        let name = name.filter(|_| file.is_file()).ok_or_else(|| {
            Error::new(format!("{} is not a file that can be opened", file.display()))
        })?;
        if names.iter().any(|other| other == name) {
            return Err(Error::new(format!("--open has two files called {name}")));
        }
        let copy = folder.join(name);
        std::fs::copy(file, &copy).context(|| format!("copying {}", file.display()))?;
        names.push(name.to_string());
    }
    let open = format!("{there}-open");
    machine.send(&folder, &open)?;
    Ok(names.iter().map(|name| format!("{open}/{name}")).collect())
}

/// The latest run of an app on a machine, which this computer keeps so that
/// a run can tell that a later one took its place.
struct Turn {
    path: PathBuf,
    mine: String,
}

impl Turn {
    fn take(keep: &Path, machine: &str) -> Result<Turn> {
        let plain = |c: char| if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' };
        let machine: String = machine.chars().map(plain).collect();
        std::fs::create_dir_all(keep).context(|| format!("making {}", keep.display()))?;
        let path = keep.join(format!("latest-run-{machine}"));
        let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
        let mine = format!("{}-{}", std::process::id(), since.as_nanos());
        std::fs::write(&path, &mine).context(|| format!("writing {}", path.display()))?;
        Ok(Turn { path, mine })
    }

    fn was_taken(&self) -> bool {
        std::fs::read_to_string(&self.path).is_ok_and(|latest| latest != self.mine)
    }
}

/// Keeps what the runs of the app showed of its permissions, the last with
/// them, and says it. `ended` is whether that one said how it ended.
fn advise(env: &Env, app: &App, ended: bool, advice: &Advice) -> Result<()> {
    let Some(asked) = &app.asked else { return Ok(()) };
    // A run that neither ended nor was refused anything shows nothing.
    if !ended && advice.refusals.is_empty() {
        return Ok(());
    }
    let path = crate::advice::file(&app.target);
    let text = serde_json::to_string(advice).context(|| "writing the advice".to_string())?;
    crate::outside::replace(&path, text.as_bytes())?;
    permissions::report_advice(env.say, &app.name, asked, advice);
    Ok(())
}

/// Says that the app ended badly and where, and keeps the report.
fn say_bad_end(env: &Env, machine: &str, app: &App, outcome: &Outcome, code: i32) -> Result<()> {
    let end = outcome.end.as_ref();
    let why = end.and_then(|end| end.why.as_deref());
    let places: Vec<String> = match (&app.program, end) {
        (Some(program), Some(end)) => frames::own(program, &end.frames)
            .into_iter()
            .map(|place| format!("{}:{}", place.file, place.line))
            .collect(),
        _ => Vec::new(),
    };
    let mut lines = why.unwrap_or_default().lines();
    let first = lines.next().map_or_else(String::new, |line| format!(": {line}"));
    let text = format!("{} {} with code {code}{first}", app.name, app.version);
    env.say.news(
        Tone::Bad,
        "ended",
        &text,
        &[("code", json!(code)), ("why", json!(why)), ("places", json!(places))],
    );
    for line in lines {
        env.say.lines(&format!("         {line}"));
    }
    for place in &places {
        env.say.lines(&format!("         {}", env.say.tone(Tone::Place, place)));
    }

    let now = times::now();
    let mut report = format!(
        "{} {} ({}) on {machine}, SDK {}\n{}\n{text}\n",
        app.name,
        app.version,
        app.id,
        app.sdk,
        times::rfc3339(now),
    );
    if let Some(why) = why {
        report.push_str(&format!("\n{why}\n"));
    }
    if !places.is_empty() {
        report.push_str("\nIn the app's code:\n");
        report.extend(places.iter().map(|place| format!("  {place}\n")));
    }
    report.push_str("\nThe end of the run:\n");
    report.extend(outcome.log.iter().map(|line| format!("  {line}\n")));
    let path = report::write(&app.keep(), &times::stamp(now), &report)?;
    env.say.news(
        Tone::Place,
        "report",
        &crate::say::shown_path(&path, std::env::home_dir().as_deref()),
        &[("file", json!(path.display().to_string()))],
    );
    Ok(())
}

#[cfg(test)]
mod tests;
