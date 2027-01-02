// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Running an app that authd starts (ADR 1098): both ends of it.
//!
//! `bundle run`, and an app's command by its name, find the app and ask
//! authd to start it ([`ask`]). authd starts `bundle run-started` as the
//! person, in a view of its own making and from the system's own files,
//! beside the program that asked: in its process group, at its terminal
//! and with its limits. That process is the app's runner ([`main`]). It
//! builds the sandbox as a run the person's own programs made could, but
//! none of them made it, so its word for which process is the app can be
//! believed: it gives it to bundled, on the connection authd opened for
//! this run (`bundled::runs`).
//!
//! Whoever asked waits for the app, and is what a shell, `timeout` or a
//! script sees. The two are joined by a link, a pair of sockets:
//!
//! - who asked says what to run ([`Order`]), which authd never reads, and
//!   then each signal sent to it, for the app ([`pass_on`]);
//! - the runner says how the app ended, that it stopped, or why it did
//!   not start ([`Said`]);
//! - and when who asked ends first, however it ends, the runner has the
//!   app hang up, as a terminal's programs do when it closes.
//!
//! The app has the terminal, pipes and files of who asked as they are, not
//! copies, so nothing it writes passes through here. A terminal's Ctrl+C
//! and Ctrl+Z reach the app, the runner and who asked at once, as they are
//! one process group, and a shell stops and continues the three as one
//! job.
//!
//! A signal that asks a program to end or to do something may be sent to
//! either of the two, by its process or by the name `bundle`, and is the
//! app's: the runner passes on those it was sent itself as it does those
//! of who asked.
//!
//! A command that finds an app's data (`bundle data`) has a runner and a link
//! as an app has ([`lend`], [`data`]). Where the person is asked first, the
//! runner says on the link by which number ([`Said::Asks`]), and who asked
//! takes that to the service that asks them ([`Asking`]).
//!
//! An app a desktop starts has a runner with no link: nobody waits for it.
//!
//! One that runs from its developer's folder (ADR 1244) does not outlive the
//! run that was asked to end, as the next build of it is about to start:
//! what is left of it [`END_TIME`] later is killed.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsFd, OwnedFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use accounts::request::Request;
use dkv::develop::{LINE_MOST, News, TRACE_MOST, between_lines};
use manifest::bundle::{Manifest, START_AGAIN};
use sysapi::fd::{Standard, redirect};
use sysapi::poll::{PollFd, poll};
use sysapi::process::{self, Who};
use sysapi::signal::{self, Caught};

use super::advice::{Developed, Listener};
use super::data::{self, Asking};
use super::data_ask::Reach;
use super::develop::end;
use super::developed::{asks, opened};
use super::handed::Following;
use super::protocol::{self, Answer, Found};
use super::run::{self, ACTIVATION_TOKEN, By, Choice, ChoiceOptions, Ended};
use super::tracing::{self, Asked, Wanted};
use super::{answer, grants::Grant};
use crate::args::{Arg, Args};
use crate::util::{self, Fail, fail, fail_with, usage};
use crate::{elevate, signin};

/// The signals of a terminal's keys, which it sends every process of the
/// group in front: who asked, the runner and the app.
const OF_KEYS: [libc::c_int; 2] = [libc::SIGINT, libc::SIGQUIT];

/// The signals a person, a shell or `timeout` sends a program by its
/// process. They are the app's, whether who asked or the runner was sent
/// them. A group that was sent one has the app hear it more than once.
const TO_THE_APP: [libc::c_int; 4] = [libc::SIGTERM, libc::SIGHUP, libc::SIGUSR1, libc::SIGUSR2];

/// How long an app that runs from a folder has to end once it was sent
/// SIGTERM or SIGHUP: enough to save what is open, and little enough that
/// its developer waits for it.
const END_TIME: Duration = Duration::from_secs(5);

/// The most an [`Order`] takes: more than the kernel lets a program be
/// started with.
const ORDER_MAX: u64 = 16 * 1024 * 1024;

/// The longest line of the link but an order's fields and a failure's
/// words.
const LINE_MAX: u64 = 64;

/// What to run of the app, and with what of the asker's.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Order {
    /// Which of its programs.
    pub(super) choice: Choice,
    /// For a command that finds the app's data, what it does with that;
    /// its words are then `args`.
    pub(super) reach: Option<Reach>,
    /// What the asker hears of an app that runs from its developer's folder.
    pub(super) hears: Hears,
    /// The folder the asker is in.
    pub(super) folder: PathBuf,
    /// The asker's niceness.
    pub(super) nice: i32,
    /// What of the asker's environment an app's is made from.
    pub(super) env: Vec<(String, String)>,
    pub(super) args: Vec<OsString>,
}

/// What who asked for a run hears of an app that runs from its developer's
/// folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Hears {
    /// Nothing but its end.
    #[default]
    Nothing,
    /// What happens to it ([`Said::News`]).
    News,
    /// That, and its trace ([`Said::Trace`]).
    Trace(Wanted),
}

impl Hears {
    /// All that there are, by their words in an order.
    const WORDS: [(&str, Hears); 4] = [
        ("", Hears::Nothing),
        ("news", Hears::News),
        ("trace", Hears::Trace(Wanted { data: false })),
        ("trace-data", Hears::Trace(Wanted { data: true })),
    ];

    fn word(self) -> &'static str {
        Hears::WORDS.iter().find(|(_, hears)| *hears == self).map_or("", |(word, _)| word)
    }

    fn from_word(word: &str) -> Option<Hears> {
        Hears::WORDS.iter().find(|(named, _)| *named == word).map(|(_, hears)| *hears)
    }
}

/// Where a program that has authd run an app writes what it hears of it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hearing<'a> {
    pub(super) to: &'a File,
    /// What of a trace it wants too, if it wants one.
    pub(super) trace: Option<Wanted>,
}

impl Order {
    /// Its bytes: a line with the length of the rest, which is its fields,
    /// with a NUL between each two, as none holds one.
    fn bytes(&self) -> Vec<u8> {
        let mut fields: Vec<Vec<u8>> = vec![
            self.choice.words().into_bytes(),
            self.reach.as_ref().map_or_default(Reach::word).into_bytes(),
            self.hears.word().into(),
            self.folder.as_os_str().as_bytes().to_vec(),
            self.nice.to_string().into_bytes(),
            self.env.len().to_string().into_bytes(),
        ];
        fields.extend(self.env.iter().map(|(name, value)| format!("{name}={value}").into_bytes()));
        fields.extend(self.args.iter().map(|arg| arg.as_bytes().to_vec()));
        let fields = fields.join(&0);
        let mut bytes = format!("order {}\n", fields.len()).into_bytes();
        bytes.extend(fields);
        bytes
    }

    /// Reads one; `None` for anything else.
    fn read(input: &mut impl BufRead) -> Option<Order> {
        let length = line(input)?.strip_prefix("order ")?.parse().ok()?;
        let fields = block(input, length)?;
        let mut fields = fields.split(|&byte| byte == 0).map(<[u8]>::to_vec);
        let mut text = || String::from_utf8(fields.next()?).ok();
        let choice = Choice::from_words(&text()?)?;
        let reach = match text()? {
            word if word.is_empty() => None,
            word => Some(Reach::from_word(&word)?),
        };
        let hears = Hears::from_word(&text()?)?;
        let folder = PathBuf::from(OsString::from_vec(fields.next()?));
        let mut text = || String::from_utf8(fields.next()?).ok();
        let nice = text()?.parse().ok()?;
        let count: usize = text()?.parse().ok()?;
        let mut env = Vec::new();
        for _ in 0..count {
            let (name, value) = text()?.split_once('=').map(|(n, v)| (n.into(), v.into()))?;
            env.push((name, value));
        }
        let args = fields.map(OsString::from_vec).collect();
        Some(Order { choice, reach, hears, folder, nice, env, args })
    }
}

/// What the runner says on the link.
#[derive(Debug)]
pub(super) enum Said {
    /// The person is asked first, by this number of bundled's.
    Asks(u64),
    /// The app ended with this exit status.
    Done(i32),
    /// The app stopped, alone.
    Stopped,
    /// The app did not start.
    Failed(Fail),
    /// Something happened to an app that runs from its developer's folder.
    News(News),
    /// A piece of the trace of one.
    Trace(Vec<u8>),
}

impl Said {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Said::Asks(number) => format!("asks {number}\n"),
            Said::Done(code) => format!("done {code}\n"),
            Said::Stopped => "stopped\n".into(),
            Said::Failed(why) => {
                format!("failed {} {}\n{}", why.code, why.message.len(), why.message)
            }
            Said::News(news) => {
                let line = news.line();
                format!("news {}\n{line}", line.len())
            }
            Said::Trace(piece) => {
                return [format!("trace {}\n", piece.len()).as_bytes(), piece].concat();
            }
        }
        .into_bytes()
    }

    /// Reads the next; `None` when the runner is gone.
    fn read(input: &mut impl BufRead) -> Option<Said> {
        let line = line(input)?;
        if line == "stopped" {
            return Some(Said::Stopped);
        }
        if let Some(number) = line.strip_prefix("asks ") {
            return number.parse().ok().map(Said::Asks);
        }
        if let Some(code) = line.strip_prefix("done ") {
            return code.parse().ok().map(Said::Done);
        }
        if let Some(length) = line.strip_prefix("news ") {
            let length = length.parse().ok().filter(|&length| length <= LINE_MOST as u64)?;
            let line = String::from_utf8(block(input, length)?).ok()?;
            return News::read(&line).map(Said::News);
        }
        if let Some(length) = line.strip_prefix("trace ") {
            let length = length.parse().ok().filter(|&length| length <= TRACE_MOST as u64)?;
            return block(input, length).map(Said::Trace);
        }
        let (code, length) = line.strip_prefix("failed ")?.split_once(' ')?;
        let words = block(input, length.parse().ok()?)?;
        let words = String::from_utf8_lossy(&words).into_owned();
        Some(Said::Failed(fail_with(code.parse().ok()?, words)))
    }
}

/// The next line of `input`, without its newline; `None` at its end, and
/// for one that is too long or not text.
fn line(input: &mut impl BufRead) -> Option<String> {
    let mut line = Vec::new();
    input.by_ref().take(LINE_MAX).read_until(b'\n', &mut line).ok()?;
    if line.pop() != Some(b'\n') {
        return None;
    }
    String::from_utf8(line).ok()
}

/// The next `length` bytes of `input`.
fn block(input: &mut impl BufRead, length: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let read = input.by_ref().take(length.min(ORDER_MAX)).read_to_end(&mut bytes).ok()?;
    (read as u64 == length).then_some(bytes)
}

/// The line that passes `signal` on.
fn signal_line(signal: libc::c_int) -> String {
    format!("signal {signal}\n")
}

/// The signals [`ask`] is sent, each of which writes its number to the
/// pipe its loop waits on.
static ASKER_SENT: Caught = Caught::new();

/// The setting of `caller`, an environment, that brings the app's first
/// window in front.
fn token_of(caller: &[(String, String)]) -> Option<(String, String)> {
    run::activation_token(caller).map(|token| (ACTIVATION_TOKEN.into(), token.into()))
}

/// Has authd run the app `found` names for this program, with its
/// descriptors 0 to 2 and what its environment, `caller`, has for an app,
/// and waits for it: its exit status. What `hearing` wants of an app that
/// runs from its developer's folder is written there.
pub(super) fn ask(
    found: &Found,
    choice: &Choice,
    args: Vec<OsString>,
    caller: &[(String, String)],
    hearing: Option<Hearing<'_>>,
) -> Result<i32, Fail> {
    let mut order = Order { choice: choice.clone(), args, ..Order::here(caller) };
    order.env.extend(token_of(caller));
    order.env.extend(asks::of(found, caller));
    order.hears =
        hearing.map_or(Hears::Nothing, |hearing| hearing.trace.map_or(Hears::News, Hears::Trace));
    let request = Request::RunApp { id: found.id.clone(), display: elevate::own_display() };
    beside(&request, &order, |heard| {
        let Some(mut to) = hearing.map(|hearing| hearing.to) else { return };
        // Who reads it may have ended.
        let _ = match heard {
            Heard::News(news) => writeln!(to, "{}", news.line()),
            Heard::Trace(piece) => to.write_all(&between_lines(piece)),
        };
    })
}

/// Has authd run the command `args`, which finds the data of the app `found`
/// names, as [`ask`] has it run the app: the command's exit status.
pub(super) fn lend(
    found: &Found,
    reach: Reach,
    args: Vec<OsString>,
    caller: &[(String, String)],
) -> Result<i32, Fail> {
    let order = Order { reach: Some(reach), args, ..Order::here(caller) };
    beside(&Request::RunData { id: found.id.clone() }, &order, |_| {})
}

impl Order {
    /// What of this program and of `caller`, its environment, what it asks
    /// for starts with.
    fn here(caller: &[(String, String)]) -> Order {
        Order {
            folder: std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
            nice: process::priority(Who::Process(0)).unwrap_or(0),
            env: caller.iter().filter(|setting| run::passes_on(setting)).cloned().collect(),
            ..Order::default()
        }
    }
}

/// What a runner says of an app that who asked for the run hears of.
#[derive(Clone, Copy, Debug)]
enum Heard<'a> {
    News(&'a News),
    Trace(&'a [u8]),
}

/// Has authd start the runner `request` asks for, with this program's
/// descriptors 0 to 2, says `order` to it, and waits, giving `heard` what the
/// runner says of the app: the exit status.
fn beside(request: &Request, order: &Order, heard: impl FnMut(Heard<'_>)) -> Result<i32, Fail> {
    let (link, runners) = UnixStream::pair().map_err(|e| util::failed(&"a link", e))?;
    // Caught before the app starts, so that none sent to this program is
    // lost to it. One that was ignored as this program started stays so.
    let (sent, wake) = sysapi::fd::pipe().map_err(|e| util::failed(&"a pipe", e))?;
    // The handler does not wait for room: a full pipe wakes the loop
    // already, and loses only a repeat of a signal.
    let caught = sysapi::fd::set_nonblocking(&wake, true)
        .and_then(|()| ASKER_SENT.wake_through(wake))
        .and_then(|()| {
            OF_KEYS
                .into_iter()
                .chain(TO_THE_APP)
                .filter(|&passed| !signal::ignored_at_start(passed))
                .try_for_each(|passed| signal::catch(passed, &ASKER_SENT, libc::SA_RESTART))
        })
        // The runner may end first, and says why, or that is said here.
        .and_then(|()| signal::ignore(libc::SIGPIPE));
    caught.map_err(|e| util::failed(&"its signals", e))?;
    let [input, output, error] = elevate::standard();
    let descriptors = [input, output, error, runners.as_fd()];
    let (answer, _) = elevate::ask_with(request, &descriptors)?;
    elevate::done(answer)?;
    drop(runners);
    // A runner that takes no more of it has ended, and said why.
    let _ = (&link).write_all(&order.bytes());
    wait(&link, &sent, Asking::begin, heard)
}

/// Waits for the app at the other end of `link`, passing on the signals
/// that come through `sent`: its exit status. `asks` has the person asked
/// what the run waits for, by its number, and the run is over when they do
/// not allow it: the runner ends as the link does. `heard` is given what it
/// says of the app.
fn wait(
    link: &UnixStream,
    sent: impl AsFd,
    asks: impl Fn(u64) -> Result<Asking, Fail>,
    mut heard: impl FnMut(Heard<'_>),
) -> Result<i32, Fail> {
    let mut input = BufReader::new(link);
    let mut last = None;
    let mut asking: Option<Asking> = None;
    loop {
        // What was read already is taken before waiting.
        let time = (!input.buffer().is_empty()).then_some(Duration::ZERO);
        let answers = asking.as_ref().map(Asking::says);
        let mut fds = [
            PollFd::new(link.as_fd(), libc::POLLIN),
            PollFd::new(sent.as_fd(), libc::POLLIN),
            PollFd::optional(answers, libc::POLLIN),
        ];
        match poll(&mut fds, time) {
            Err(err) if err.kind() != io::ErrorKind::Interrupted => {
                return Err(util::failed(&"waiting for the app", err));
            }
            _ => {}
        }
        let [said, signalled, answered] = fds.map(|fd| fd.revents() != 0);
        if answered && let Some(asked) = asking.take_if(Asking::is_over) {
            asked.allowed()?;
        }
        if signalled {
            let mut signals = [0u8; 16];
            let read = elevate::read_some(&sent, &mut signals);
            for &signal in &signals[..read] {
                last = Some(i32::from(signal));
                let _ = (&*link).write_all(signal_line(signal.into()).as_bytes());
            }
        }
        if !said && time.is_none() {
            continue;
        }
        match Said::read(&mut input) {
            Some(Said::Done(code)) => return Ok(code),
            Some(Said::Failed(why)) => return Err(why),
            Some(Said::Asks(number)) => asking = Some(asks(number)?),
            Some(Said::News(news)) => heard(Heard::News(&news)),
            Some(Said::Trace(piece)) => heard(Heard::Trace(&piece)),
            Some(Said::Stopped) => {
                // This stops too, so that the shell has its terminal back,
                // and has the app go on when it does.
                let _ = signal::raise(libc::SIGSTOP);
                let _ = (&*link).write_all(signal_line(libc::SIGCONT).as_bytes());
            }
            // Ctrl+C while the person was asked about a permission ends
            // the runner as it would have ended this.
            None => {
                return match last {
                    Some(signal) => Ok(128 + signal),
                    None => Err(fail("its runner ended before it did".into())),
                };
            }
        }
    }
}

/// Which of [`OF_KEYS`], in that order, the runner itself was sent since
/// who asked last passed it on.
static KEYS_SENT: [Caught; OF_KEYS.len()] = [const { Caught::new() }; OF_KEYS.len()];

/// The runner was sent one of [`TO_THE_APP`] but SIGHUP, each of which
/// writes its number to the pipe [`listen`] waits on.
static RUNNER_SENT: Caught = Caught::new();

/// The runner was sent SIGHUP, which writes to the same pipe. It is apart
/// so that who sent it is known.
static RUNNER_HUNG_UP: Caught = Caught::new();

/// How long the runner's own hangup may come after what the same hangup did
/// to who asked: a login session's processes are hung up one after another.
const HANGUP_TIME: Duration = Duration::from_millis(100);

/// Which record the runner keeps of `signal`, one of [`TO_THE_APP`].
fn runner_s(signal: libc::c_int) -> &'static Caught {
    if signal == libc::SIGHUP { &RUNNER_HUNG_UP } else { &RUNNER_SENT }
}

/// Has each of [`TO_THE_APP`] that the runner is sent write its number to
/// `wake`.
fn wake_runner(wake: OwnedFd) -> io::Result<()> {
    RUNNER_HUNG_UP.wake_through(wake.try_clone()?)?;
    RUNNER_SENT.wake_through(wake)
}

/// Whether authd, which started the runner, hung up its whole login session
/// as the person signed out. The app is in that session and has had the
/// hangup, and takes a second one for the word to end at once.
fn session_hung_up() -> bool {
    RUNNER_HUNG_UP
        .sender()
        .is_some_and(|sender| u32::try_from(sender) == Ok(std::os::unix::process::parent_id()))
}

/// Whether `hung_up` comes true within [`HANGUP_TIME`].
fn soon(hung_up: impl Fn() -> bool) -> bool {
    let end = Instant::now() + HANGUP_TIME;
    while !hung_up() {
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// The app this runner has is one that is killed [`END_TIME`] after it was
/// asked to end. It is so once for each time the app starts.
static ENDS_IN_TIME: AtomicBool = AtomicBool::new(false);

/// How soon it is looked at first whether what an app left running ended, and
/// how seldom at last, twice as long each time.
const LOOK_FIRST: Duration = Duration::from_millis(20);
const LOOK_MOST: Duration = Duration::from_secs(5);

/// How far a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The app has not started: the person may be being asked.
    Before,
    /// The app is this process.
    Runs(u64),
    /// The app was waited for.
    Ended,
    /// So it was, and who asked for it has ended too.
    HungUp,
}

/// What an app's first process left running when it ended.
pub(crate) struct Left {
    /// Hangs up once it is not followed for bundled any more, which went away
    /// or had it end.
    pub(crate) followed: Receiver<()>,
    /// Whether any of it still runs.
    pub(crate) goes_on: Box<dyn Fn() -> bool>,
    /// What follows docd for the folders that it has in place, which may be
    /// taken back from it.
    pub(crate) places: Option<Following>,
}

impl Left {
    /// Waits until none of it runs or nothing follows it.
    fn outlast(&self) {
        let mut pause = LOOK_FIRST;
        while (self.goes_on)() {
            if self.followed.recv_timeout(pause) == Err(RecvTimeoutError::Disconnected) {
                if self.places.is_none() {
                    return;
                }
                std::thread::sleep(pause);
            }
            pause = (pause * 2).min(LOOK_MOST);
        }
    }
}

/// A run authd started, as its runner has it.
pub(crate) struct Run {
    /// bundled's connection, which proves it.
    proof: UnixStream,
    /// The link to who asked, if anyone did. Held while something is said
    /// on it: the app's news come from more than one thread.
    link: Option<Arc<Mutex<UnixStream>>>,
    stage: Arc<Mutex<Stage>>,
    /// Whether who asked hears what happens to the app.
    news: bool,
    /// The process that was the app last, once it was waited for; 0 before.
    last: AtomicU64,
    /// Whether bundled had it end.
    by_bundled: AtomicBool,
    /// What its app left running, and each app before it if it was started
    /// again.
    left: Mutex<Vec<Left>>,
}

fn locked(stage: &Mutex<Stage>) -> MutexGuard<'_, Stage> {
    stage.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Held while the app starts, so that no signal is passed on to it before
/// it can take one.
#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
pub(crate) struct Starting<'a> {
    _stage: MutexGuard<'a, Stage>,
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        // A key's signal that the group was sent before the app was in it
        // did not reach the app: it is passed on.
        for sent in &KEYS_SENT {
            sent.take();
        }
    }
}

#[cfg_attr(not(target_os = "radix"), allow(dead_code))]
impl Run {
    /// Tells bundled that `process`, which is made and does not run yet, is
    /// the app. The app starts while what this returns is held.
    ///
    /// # Errors
    ///
    /// When bundled went away: it would not know the app.
    pub(crate) fn starting(&self, process: u64) -> Result<Starting<'_>, String> {
        (&self.proof)
            .write_all(protocol::started_line(process).as_bytes())
            .map_err(|_| "bundled, which keeps the apps, went away: run it again".to_string())?;
        self.follows(process)
    }

    /// Has the signals sent to who asked and to the runner reach `process`,
    /// which is made and does not run yet, for as long as it runs. It starts
    /// while what this returns is held.
    ///
    /// # Errors
    ///
    /// When a signal cannot be caught.
    pub(super) fn follows(&self, process: u64) -> Result<Starting<'_>, String> {
        let mut stage = locked(&self.stage);
        // The keys of a terminal reach a runner that somebody asked for:
        // one a desktop started is in a session of its own.
        let keys = OF_KEYS.into_iter().zip(&KEYS_SENT).filter(|_| self.link.is_some());
        let caught = keys
            .chain(TO_THE_APP.map(|passed| (passed, runner_s(passed))))
            .try_for_each(|(passed, sent)| signal::catch(passed, sent, libc::SA_RESTART));
        caught.map_err(|e| format!("its signals: {}", util::strip_os_error(&e)))?;
        *stage = Stage::Runs(process);
        Ok(Starting { _stage: stage })
    }

    /// Readies the run for its app to be started again, with a proof of its
    /// own from authd, as the version may be another. Returns whether it may
    /// be: not once who asked for it has ended.
    ///
    /// # Errors
    ///
    /// When authd or bundled does not answer.
    fn begin_again(&mut self) -> Result<bool, Fail> {
        {
            let mut stage = locked(&self.stage);
            if *stage == Stage::HungUp {
                return Ok(false);
            }
            // Until the app runs, a signal ends the runner, as at first.
            for passed in OF_KEYS.into_iter().chain(TO_THE_APP) {
                signal::restore_default(passed).map_err(|e| util::failed(&"its signals", e))?;
            }
            *stage = Stage::Before;
        }
        self.proof = elevate::ask_for(&Request::AppAgain)?.into();
        Ok(true)
    }

    /// The app of `manifest` runs, as whoever wants its news is told.
    pub(crate) fn runs(&self, manifest: &Manifest) {
        self.say_news(opened::started(manifest));
    }

    /// The app's first process was waited for: its number is no longer its,
    /// which bundled is told too.
    pub(crate) fn ended(&self) {
        self.waited();
        // bundled may have gone away.
        let _ = (&self.proof).write_all(protocol::ENDED_LINE.as_bytes());
    }

    /// What [`Run::follows`] said runs was waited for: its number is no longer
    /// its.
    pub(super) fn waited(&self) {
        let before = std::mem::replace(&mut *locked(&self.stage), Stage::Ended);
        if let Stage::Runs(app) = before {
            self.last.store(app, Ordering::Relaxed);
        }
    }

    /// The app ended because bundled had it end, and the runner said why.
    pub(crate) fn ended_by_bundled(&self) {
        self.by_bundled.store(true, Ordering::Relaxed);
    }

    /// The app ended and left this running.
    pub(crate) fn leaves(&self, left: Left) {
        self.left.lock().unwrap_or_else(PoisonError::into_inner).push(left);
    }

    /// Stays, once whoever asked knows how the app ended, for as long as what
    /// it left running does, so that a permission taken away or a version
    /// withdrawn ends that as it does the app.
    fn outlasts_what_is_left(self) {
        let mut left = self.left.into_inner().unwrap_or_else(PoisonError::into_inner);
        left.retain(|left| (left.goes_on)());
        if left.is_empty() {
            return;
        }
        // No terminal, pipe or folder of whoever asked is kept busy by it.
        let _ = process::new_session();
        let _ = std::env::set_current_dir("/");
        if let Ok(null) = File::options().read(true).write(true).open("/devices/null") {
            for standard in [Standard::Input, Standard::Output, Standard::Error] {
                let _ = redirect(standard, &null);
            }
        }
        left.iter().for_each(Left::outlast);
    }

    /// The news that the app ended with the status `code`, after it was
    /// refused and used the permissions `seen`. That bundled had it end is
    /// nothing wrong with the app, so its signal is no reason.
    fn end_news(&self, code: i32, seen: (Vec<u32>, Vec<String>)) -> News {
        let said = end::of(code, self.last.load(Ordering::Relaxed), seen);
        end::last(code, said, "", self.by_bundled.load(Ordering::Relaxed))
    }

    /// Says `news` of the app to who asked, if they want it. It is for an app
    /// that runs from its developer's folder alone: nothing is said of an
    /// installed one.
    pub(crate) fn say_news(&self, news: News) {
        if self.news {
            self.say(&Said::News(news));
        }
    }

    /// The app stopped, alone: who asked is to stop too, if anyone did.
    pub(crate) fn stopped(&self) {
        self.say(&Said::Stopped);
    }

    /// bundled's connection, to ask it on.
    pub(super) fn proof(&self) -> &UnixStream {
        &self.proof
    }

    pub(super) fn say(&self, said: &Said) {
        if let Some(link) = &self.link {
            say_on(link, said);
        }
    }

    /// Who hears the app's news, from any thread: who asked, if they want
    /// it.
    fn listener(&self) -> Option<Listener> {
        let link = Arc::clone(self.link.as_ref().filter(|_| self.news)?);
        Some(Arc::new(move |news| say_on(&link, &Said::News(news))))
    }

    /// Who takes the app's trace, which who asked wants as `wanted`.
    fn traced(&self, wanted: Wanted) -> Option<Asked> {
        let link = Arc::clone(self.link.as_ref()?);
        Some(Asked::new(wanted, Arc::new(move |piece| say_on(&link, &Said::Trace(piece)))))
    }
}

/// Says `said` on `link`, whole. Who asked may have ended.
fn say_on(link: &Mutex<UnixStream>, said: &Said) {
    let mut link = link.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = link.write_all(&said.bytes());
}

/// Passes on to the app each signal that comes on the link, until who asked
/// ends, and each that the runner itself was sent, which `sent` reads. A
/// runner with no link has but the second. `hung_up` says whether the app
/// was hung up with its login session ([`session_hung_up`]), and is hung up
/// no more.
fn listen(
    link: Option<BufReader<UnixStream>>,
    sent: impl AsFd,
    stage: &Arc<Mutex<Stage>>,
    hung_up: impl Fn() -> bool,
) {
    let Some(mut link) = link else {
        while pass_on_read(&sent, stage, &hung_up) {}
        return;
    };
    loop {
        // What was read already is taken before waiting.
        let time = (!link.buffer().is_empty()).then_some(Duration::ZERO);
        let mut fds =
            [link.get_ref().as_fd(), sent.as_fd()].map(|waited| PollFd::new(waited, libc::POLLIN));
        match poll(&mut fds, time) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
            Ok(_) => {}
        }
        let [said, signalled] = fds.map(|fd| fd.revents() != 0);
        if signalled {
            pass_on_read(&sent, stage, &hung_up);
        }
        if said || time.is_some() {
            let line = line(&mut link);
            let signal = line.and_then(|line| line.strip_prefix("signal ")?.parse().ok());
            let Some(signal) = signal else { break };
            pass_on(signal, stage, signal == libc::SIGHUP && soon(&hung_up));
        }
    }
    hang_up(stage, soon(&hung_up));
}

/// Waits for signals the runner was sent, and passes them on. Whether more
/// may come.
fn pass_on_read(sent: impl AsFd, stage: &Arc<Mutex<Stage>>, hung_up: impl Fn() -> bool) -> bool {
    let mut signals = [0u8; 16];
    let read = elevate::read_some(&sent, &mut signals);
    for signal in signals[..read].iter().copied().map(libc::c_int::from) {
        pass_on(signal, stage, signal == libc::SIGHUP && hung_up());
    }
    read > 0
}

/// Sends the app `signal`, which the program that asked was sent, or the
/// runner. A key's reaches all the group, so the app has one already that
/// the runner was sent too, if it is in the group still; `has_it` says that
/// it has this one for another reason.
fn pass_on(signal: libc::c_int, stage: &Arc<Mutex<Stage>>, has_it: bool) {
    let now = locked(stage);
    match *now {
        // Its action is the default one until the app starts.
        Stage::Before => {
            let _ = signal::raise(signal);
        }
        Stage::Runs(app) => {
            let Ok(app) = i32::try_from(app) else { return };
            let at = OF_KEYS.iter().position(|&key| key == signal);
            let runner_too = at.is_some_and(|at| KEYS_SENT[at].take());
            let together = process::group_of(app).is_ok_and(|g| g == process::process_group());
            if !(has_it || runner_too && together) {
                let _ = process::kill(app, signal);
            }
        }
        Stage::Ended | Stage::HungUp => {}
    }
    drop(now);
    if matches!(signal, libc::SIGTERM | libc::SIGHUP) {
        ends_in_time(stage);
    }
}

/// Who asked ended before the app, killed or not: the app and what it
/// started hang up, as when their terminal closes, unless they `had_it`
/// already, and go on if they were stopped, to end.
fn hang_up(stage: &Arc<Mutex<Stage>>, had_it: bool) {
    let mut now = locked(stage);
    match *now {
        Stage::Before => process::exit_now(1),
        Stage::Runs(app) => {
            // Each one found before any is signaled: one whose parent ends
            // is no longer found as its child.
            for process in run::tree(app) {
                if let Ok(process) = i32::try_from(process) {
                    if !had_it {
                        let _ = process::kill(process, libc::SIGHUP);
                    }
                    let _ = process::kill(process, libc::SIGCONT);
                }
            }
        }
        // An app that asked to be started again is not.
        Stage::Ended | Stage::HungUp => *now = Stage::HungUp,
    }
    drop(now);
    ends_in_time(stage);
}

/// Has what is left of the app killed in [`END_TIME`], if it is one that
/// ends in time and that was not begun already.
fn ends_in_time(stage: &Arc<Mutex<Stage>>) {
    if !ENDS_IN_TIME.swap(false, Ordering::SeqCst) {
        return;
    }
    let of_run = Arc::clone(stage);
    let started = std::thread::Builder::new()
        .name("ends in time".into())
        .spawn(move || kill_after(&of_run, END_TIME));
    if started.is_err() {
        eprintln!("bundle: cannot wait for the app to end: nothing kills it if it does not");
    }
}

/// Kills the app that `stage` says runs, with what it started, if it runs
/// `time` later.
fn kill_after(stage: &Mutex<Stage>, time: Duration) {
    let app = *locked(stage);
    std::thread::sleep(time);
    // Held, so that the app is not waited for and its number another's.
    let now = locked(stage);
    let Stage::Runs(number) = *now else { return };
    if *now != app {
        return;
    }
    for process in run::tree(number) {
        if let Ok(process) = i32::try_from(process) {
            let _ = process::kill(process, libc::SIGKILL);
        }
    }
}

/// How authd has a runner's app show its windows.
#[derive(Clone, Debug, Default)]
pub(super) struct Shows {
    /// On the desktop authd connects it to, rather than on the one its
    /// environment names, if any.
    pub(super) from_authd: bool,
    /// On none, and why, though it was asked for on one.
    pub(super) no_windows: Option<String>,
    /// Behind the window in front.
    pub(super) quiet: bool,
    /// None until the person opens one: it was started for a call of an AI
    /// client's that takes none.
    pub(super) windowless: bool,
}

/// `bundle run-started [--desktop-from-authd] [--no-windows WHY]
/// [--quiet|--windowless] [--launcher ID [--task ID]] ID`: the runner of an
/// app that authd starts, with its proof and its link where
/// [`signin::start_runner`] puts them. The launcher is the one the person
/// chose of an app that nobody waits for. `bundle run-started --lend-data ID`
/// is the runner of a command that finds the app's data.
pub(super) fn main(args: &mut Args) -> Result<i32, Fail> {
    // First of all, as what is opened next takes the lowest free numbers.
    let proof = sysapi::fd::handed_down(signin::RUNNER_PROOF as RawFd)
        .map_err(|_| usage("bundle run-started is authd's: `bundle run ID` runs an app".into()))?;
    let link = sysapi::fd::handed_down(signin::RUNNER_LINK as RawFd).ok();
    let (mut shows, mut lends) = (Shows::default(), false);
    let mut chosen = ChoiceOptions::default();
    args.stop_at_operand();
    let id = loop {
        match args.next()? {
            Some(Arg::Long(l)) if l == signin::RUNNER_ASKS => shows.from_authd = true,
            Some(Arg::Long(l)) if l == signin::RUNNER_LENDS => lends = true,
            Some(Arg::Long(l)) if l == "no-windows" => shows.no_windows = Some(args.text()?),
            Some(Arg::Long(l)) if l == "quiet" => shows.quiet = true,
            Some(Arg::Long(l)) if l == "windowless" => {
                (shows.quiet, shows.windowless) = (true, true);
            }
            Some(Arg::Long(l)) if chosen.takes(&l, args)? => {}
            Some(Arg::Operand(id)) => break id.to_string_lossy().into_owned(),
            _ => return Err(usage("bundle run-started is authd's: `bundle run ID`".into())),
        }
    };
    // A program that asked and ended is seen at the link's end.
    let _ = signal::ignore(libc::SIGPIPE);
    let mut run = Run {
        proof: proof.into(),
        link: link.map(|link| Arc::new(Mutex::new(link.into()))),
        stage: Arc::new(Mutex::new(Stage::Before)),
        news: false,
        last: AtomicU64::new(0),
        by_bundled: AtomicBool::new(false),
        left: Mutex::new(Vec::new()),
    };
    let result = started(&id, &mut run, chosen.choice()?, (!lends).then_some(shows));
    let (said, code) = match result {
        Ok(code) => (Said::Done(code), code),
        Err(why) => {
            if run.link.is_none() {
                eprintln!("bundle: {}", why.message);
            }
            let code = why.code;
            (Said::Failed(why), code)
        }
    };
    run.say(&said);
    run.outlasts_what_is_left();
    Ok(code)
}

/// Runs for `run` the app `id`, showing its windows as `shows` says, or with
/// none a command that finds its data: its exit status. Who asked says what
/// of it runs, and `choice` does for an app that nobody waits for.
fn started(id: &str, run: &mut Run, choice: Choice, shows: Option<Shows>) -> Result<i32, Fail> {
    let (order, input) = match &run.link {
        Some(link) => {
            let link = link.lock().unwrap_or_else(PoisonError::into_inner).try_clone();
            let mut input = BufReader::new(link.map_err(|e| util::failed(&"its link", e))?);
            let order =
                Order::read(&mut input).ok_or_else(|| fail("what to run did not come".into()))?;
            (order, Some(input))
        }
        // Started by a desktop: out of authd's process group.
        None => {
            let _ = process::new_session();
            // Of its environment, which authd made, the app gets the token
            // of the person's start and nothing else.
            let env = token_of(&run::caller_environment()).into_iter().collect();
            (Order { choice, folder: "/".into(), env, ..Order::default() }, None)
        }
    };
    // The handler does not wait for room, as the asker's does not.
    let (sent, wake) = sysapi::fd::pipe().map_err(|e| util::failed(&"a pipe", e))?;
    sysapi::fd::set_nonblocking(&wake, true)
        .and_then(|()| wake_runner(wake))
        .map_err(|e| util::failed(&"its signals", e))?;
    let stage = Arc::clone(&run.stage);
    std::thread::Builder::new()
        .name("signals".into())
        .spawn(move || listen(input, sent, &stage, session_hung_up))
        .map_err(|e| util::failed(&"following its signals", e))?;
    if order.nice > 0 {
        let _ = process::set_priority(Who::Process(0), order.nice);
    }
    match shows {
        Some(shows) => run_app(id, order, run, shows),
        None => data::run(order, run),
    }
}

/// Runs the app `id` as `order` says: its exit status. An app that was
/// updated while it ran may ask to be started again: it is, as the version
/// installed now, with the options it was given and not the files.
fn run_app(id: &str, order: Order, run: &mut Run, mut shows: Shows) -> Result<i32, Fail> {
    // A Linux bundle's program may be told where it was started; a folder
    // that is gone is not where it is.
    let _ = std::env::set_current_dir(&order.folder);
    let Order { mut choice, hears, folder, mut env, mut args, .. } = order;
    let options = run::options(&args);
    // The person is asked of arguments that reach the app's data once: an
    // app that is started again has some of those they allowed.
    let mut asks_in = Some(folder);
    let mut developed = None;
    loop {
        let (found, said, proof) = found(id, &run.proof)?;
        ENDS_IN_TIME.store(found.developed.is_some(), Ordering::SeqCst);
        run.news = hears != Hears::Nothing && found.developed.is_some();
        if let Hears::Trace(_) = hears {
            tracing::may(found.developed.is_some(), true)
                .map_err(|why| fail(format!("{id}: {why}")))?;
        }
        if found.developed.is_some() {
            developed.get_or_insert_with(|| {
                let trace = match hears {
                    Hears::Trace(wanted) => run.traced(wanted),
                    _ => None,
                };
                Developed::new(run.listener()).traced(trace.unwrap_or_default())
            });
        }
        let by = By::authd(env.clone(), shows.clone(), proof, (run, asks_in.take()))
            .of_developer(developed.as_ref());
        let given = std::mem::replace(&mut args, options.clone());
        match run::start_here(&found, &said, &choice, &given, by)? {
            Ended::ToStartAgain if run.begin_again()? => {}
            Ended::ToStartAgain => return Ok(START_AGAIN),
            Ended::With(code) => {
                if let Some(developed) = developed.filter(|_| run.news) {
                    run.say_news(run.end_news(code, developed.ended()));
                }
                return Ok(code);
            }
        }
        // The person asked for it in the app, so its window comes to the
        // front, with no token for that but the first run's, which is spent.
        env.retain(|(name, _)| name != ACTIVATION_TOKEN);
        choice = choice.again();
        (shows.quiet, shows.windowless) = (false, false);
    }
}

/// bundled's answer on `proof`: the bundle, what the person said of its
/// permissions, and the connection, to read what ends the run from.
fn found(id: &str, proof: &UnixStream) -> Result<(Found, Vec<Grant>, BufReader<UnixStream>), Fail> {
    let proof = proof.try_clone().map_err(|e| util::failed(&"bundled's connection", e))?;
    let mut input = BufReader::new(proof);
    let mut found = None;
    let mut said = Vec::new();
    loop {
        match answer(&mut input)? {
            Answer::Found(f) if found.is_none() && f.id == id => found = Some(f),
            Answer::Granted(grant) if found.is_some() => said.push(grant),
            Answer::Ok(_) => break,
            Answer::Error(why) => return Err(fail(why)),
            _ => return Err(fail("bundled answered out of turn".into())),
        }
    }
    let found = found.ok_or_else(|| fail("bundled found nothing".into()))?;
    Ok((found, said, input))
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::sync::atomic::Ordering;

    use super::*;

    #[test]
    fn an_order_comes_as_it_was_given() {
        let orders = [
            Order::default(),
            Order { reach: Some(Reach::Snapshot("daily 2".into())), ..Order::default() },
            Order { hears: Hears::News, ..Order::default() },
            Order { hears: Hears::Trace(Wanted { data: false }), ..Order::default() },
            Order { hears: Hears::Trace(Wanted { data: true }), ..Order::default() },
            Order {
                choice: Choice::Launcher { id: "list".into(), task: Some("new".into()) },
                reach: None,
                hears: Hears::Nothing,
                folder: "/users/anna/a folder\nof two lines".into(),
                nice: 5,
                env: vec![("TERM".into(), "xterm".into()), ("TZ".into(), "a=b".into())],
                args: vec!["".into(), OsString::from_vec(vec![0xff, b'\n']), "".into()],
            },
        ];
        for order in orders {
            let mut bytes = order.bytes();
            bytes.extend(signal_line(libc::SIGTERM).as_bytes());
            let mut input = &bytes[..];
            // An order with no argument reads back with none.
            assert_eq!(Order::read(&mut input).as_ref(), Some(&order));
            assert_eq!(line(&mut input).as_deref(), Some("signal 15"), "nothing past it is read");
        }
        for bad in ["", "order 5\nabc", "order x\n", "done 0\n", "order 4\n\0\0\0\0", "order 1\n\0"]
        {
            assert_eq!(Order::read(&mut bad.as_bytes()), None, "{bad:?}");
        }
    }

    #[test]
    fn an_app_a_desktop_starts_gets_the_token_of_the_press_and_nothing_else_of_the_environment() {
        let set = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let token = set("XDG_ACTIVATION_TOKEN", &"a1".repeat(16));
        let environment = [set("HOME", "/users/ana"), token.clone(), set("LANG", "de")];
        assert_eq!(token_of(&environment), Some(token));
        assert_eq!(token_of(&environment[..1]), None);
        assert_eq!(token_of(&[set("XDG_ACTIVATION_TOKEN", "a b\nLD_PRELOAD=x")]), None);
    }

    #[test]
    fn what_a_runner_says_reads_back() {
        let mut bytes = Said::Stopped.bytes();
        let why = "org.example.notes: it lacks a folder\nand more".to_string();
        bytes.extend(Said::Failed(fail_with(3, why.clone())).bytes());
        bytes.extend(Said::Asks(4).bytes());
        bytes.extend(Said::Done(130).bytes());
        let mut input = &bytes[..];
        assert!(matches!(Said::read(&mut input), Some(Said::Stopped)));
        let failed = Said::read(&mut input);
        assert!(matches!(failed, Some(Said::Failed(f)) if f.message == why && f.code == 3));
        assert!(matches!(Said::read(&mut input), Some(Said::Asks(4))));
        assert!(matches!(Said::read(&mut input), Some(Said::Done(130))));
        assert!(Said::read(&mut input).is_none());
    }

    /// For a run that asks nobody.
    fn nobody(_: u64) -> Result<Asking, Fail> {
        panic!("nobody is asked");
    }

    /// For a run of an installed app.
    fn no_news(heard: Heard<'_>) {
        panic!("nobody wants {heard:?}");
    }

    fn run_of(proof: UnixStream, link: UnixStream, stage: Arc<Mutex<Stage>>) -> Run {
        Run {
            proof,
            link: Some(Arc::new(Mutex::new(link))),
            stage,
            news: false,
            last: AtomicU64::new(0),
            by_bundled: AtomicBool::new(false),
            left: Mutex::new(Vec::new()),
        }
    }

    #[test]
    fn the_news_of_an_app_reaches_who_asked_if_they_want_it() {
        for wanted in [false, true] {
            let (proof, _bundled) = UnixStream::pair().unwrap();
            let (link, asker) = UnixStream::pair().unwrap();
            let (sent, _wake) = sysapi::fd::pipe().unwrap();
            let mut run = run_of(proof, link, Arc::new(Mutex::new(Stage::Runs(640))));
            run.news = wanted;
            let text = manifest::bundle::template("org.example.notes", "Notes", "E", "MIT");
            run.runs(&manifest::bundle::from_json(&text).unwrap());
            run.ended();
            run.say_news(News::Out { text: "a\nb".into() });
            run.say(&Said::Done(7));
            let mut heard = Vec::new();
            let hears = |said: Heard<'_>| match said {
                Heard::News(news) => heard.push(news.clone()),
                Heard::Trace(piece) => panic!("nobody asked for {piece:?}"),
            };
            assert_eq!(wait(&asker, &sent, nobody, hears).ok(), Some(7));
            assert_eq!(heard.len(), if wanted { 2 } else { 0 }, "{heard:?}");
            if wanted {
                assert!(matches!(&heard[0], News::Started { id, .. } if id == "org.example.notes"));
                assert_eq!(heard[1], News::Out { text: "a\nb".into() });
            }
            assert_eq!(run.last.load(Ordering::Relaxed), 640, "a crash is looked for by it");
        }
        for long in [format!("news {}\n", LINE_MOST + 1), format!("trace {}\n", TRACE_MOST + 1)] {
            let long = long + &"{".repeat(LINE_MOST.max(TRACE_MOST) + 1);
            assert!(Said::read(&mut long.as_bytes()).is_none());
        }
    }

    #[test]
    fn a_piece_of_a_trace_comes_as_it_is_between_the_news() {
        let (proof, _bundled) = UnixStream::pair().unwrap();
        let (link, asker) = UnixStream::pair().unwrap();
        let (sent, _wake) = sysapi::fd::pipe().unwrap();
        let mut run = run_of(proof, link, Arc::new(Mutex::new(Stage::Runs(640))));
        run.news = true;
        let piece: Vec<u8> = (0..=255).chain(*b"\ndone 1\n").collect();
        run.say_news(News::Out { text: "a".into() });
        run.say(&Said::Trace(piece.clone()));
        run.say_news(News::Out { text: "b".into() });
        run.say(&Said::Done(0));
        let mut heard = Vec::new();
        let hears = |said: Heard<'_>| match said {
            Heard::News(news) => heard.push(news.line().into_bytes()),
            Heard::Trace(piece) => heard.push(piece.to_vec()),
        };
        assert_eq!(wait(&asker, &sent, nobody, hears).ok(), Some(0));
        assert_eq!(heard[1], piece);
        assert_eq!(heard.len(), 3);
    }

    #[test]
    fn an_end_that_bundled_asked_for_is_nothing_wrong_with_the_app() {
        let (proof, _bundled) = UnixStream::pair().unwrap();
        let (link, _asker) = UnixStream::pair().unwrap();
        let run = run_of(proof, link, Arc::new(Mutex::new(Stage::Runs(640))));
        let why = |run: &Run| match run.end_news(143, (Vec::new(), Vec::new())) {
            News::Ended { code: 143, why, .. } => why,
            other => panic!("{other:?}"),
        };
        assert_eq!(why(&run).as_deref(), Some("ended by SIGTERM"));
        run.ended_by_bundled();
        assert_eq!(why(&run), None);
    }

    #[test]
    fn bundled_hears_that_the_app_ended_and_of_a_command_nothing() {
        let (proof, mut bundled) = UnixStream::pair().unwrap();
        let (link, _asker) = UnixStream::pair().unwrap();
        let run = run_of(proof, link, Arc::new(Mutex::new(Stage::Runs(640))));
        run.waited();
        assert_eq!(*locked(&run.stage), Stage::Ended);
        *locked(&run.stage) = Stage::Runs(641);
        run.ended();
        assert_eq!(*locked(&run.stage), Stage::Ended);
        drop(run);
        let mut said = String::new();
        bundled.read_to_string(&mut said).unwrap();
        assert_eq!(said, protocol::ENDED_LINE);
    }

    #[test]
    fn a_runner_outlasts_what_an_app_left_while_something_follows_it() {
        // It ends by itself: looked at until then.
        let (_follows, followed) = std::sync::mpsc::channel();
        let looks = AtomicU64::new(0);
        let looks: &'static AtomicU64 = Box::leak(Box::new(looks));
        let goes_on = Box::new(|| looks.fetch_add(1, Ordering::Relaxed) < 3);
        Left { followed, goes_on, places: None }.outlast();
        assert_eq!(looks.load(Ordering::Relaxed), 4);
        // Nothing follows it any more, so neither does the runner.
        let (follows, followed) = std::sync::mpsc::channel();
        let ends = std::thread::spawn(move || drop(follows));
        Left { followed, goes_on: Box::new(|| true), places: None }.outlast();
        ends.join().unwrap();
    }

    #[test]
    fn a_run_goes_on_after_a_yes_and_is_over_after_a_no() {
        let run = |answer: &str| {
            let (link, mut runner) = UnixStream::pair().unwrap();
            let (sent, _wake) = sysapi::fd::pipe().unwrap();
            runner.write_all(&Said::Asks(4).bytes()).unwrap();
            let runner = std::thread::spawn(move || {
                // The command takes longer than the answer.
                std::thread::sleep(Duration::from_millis(200));
                runner.write_all(&Said::Done(5).bytes()).unwrap();
            });
            let asks = |number| {
                assert_eq!(number, 4);
                Asking::by(std::process::Command::new("sh").args(["-c", answer]))
            };
            let ended = wait(&link, &sent, asks, no_news);
            runner.join().unwrap();
            ended.map_err(|why| why.message)
        };
        assert_eq!(run("exit 0"), Ok(5));
        assert_eq!(run("echo 'actions: You said no.' >&2; exit 1"), Err("You said no.".into()));
        // One that is still asked when the run is over is asked no more.
        assert_eq!(run("exec sleep 60"), Ok(5));
    }

    #[test]
    fn who_asked_gives_what_the_app_did_and_passes_signals_on() {
        let (link, mut runner) = UnixStream::pair().unwrap();
        let (sent, wake) = sysapi::fd::pipe().unwrap();
        std::io::PipeWriter::from(wake).write_all(&[libc::SIGTERM as u8]).unwrap();
        let app = std::thread::spawn(move || {
            let mut input = BufReader::new(runner.try_clone().unwrap());
            let passed = line(&mut input);
            runner.write_all(&Said::Done(143).bytes()).unwrap();
            passed
        });
        assert_eq!(wait(&link, &sent, nobody, no_news).ok(), Some(143));
        assert_eq!(app.join().unwrap().as_deref(), Some("signal 15"));
        // A runner that ends with no word, and nothing sent.
        let (link, runner) = UnixStream::pair().unwrap();
        let (sent, _wake) = sysapi::fd::pipe().unwrap();
        drop(runner);
        assert!(wait(&link, &sent, nobody, no_news).unwrap_err().message.contains("runner"));
    }

    /// An app of the test's, and how far its run is: in the runner's own
    /// group, or in one it leads.
    fn app(leads: bool) -> (std::process::Child, Arc<Mutex<Stage>>) {
        let mut sleeper = std::process::Command::new("sleep");
        if leads {
            sleeper.process_group(0);
        }
        let app = sleeper.arg("60").spawn().unwrap();
        let stage = Arc::new(Mutex::new(Stage::Runs(app.id().into())));
        (app, stage)
    }

    /// The process has one [`KEYS_SENT`], which a test holds while it uses
    /// it.
    static KEYS: Mutex<()> = Mutex::new(());

    #[test]
    fn a_runner_keeps_a_key_to_itself_and_has_the_rest_for_the_app() {
        let _keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
        let caught = || OF_KEYS.into_iter().chain(TO_THE_APP);
        let saved: Vec<_> = caught().map(|signal| signal::save(signal).unwrap()).collect();
        let (sent, wake) = sysapi::fd::pipe().unwrap();
        sysapi::fd::set_nonblocking(&sent, true).unwrap();
        wake_runner(wake).unwrap();
        let (proof, bundled) = UnixStream::pair().unwrap();
        let (link, _asker) = UnixStream::pair().unwrap();
        let run = run_of(proof, link, Arc::new(Mutex::new(Stage::Before)));
        drop(run.starting(640).unwrap());
        for signal in caught() {
            signal::raise(signal).unwrap();
        }
        for saved in saved {
            saved.restore().unwrap();
        }
        assert_eq!(KEYS_SENT.each_ref().map(Caught::take), [true; OF_KEYS.len()]);
        let mut passed = [0; 16];
        let read = elevate::read_some(&sent, &mut passed);
        assert_eq!(passed[..read], TO_THE_APP.map(|signal| signal as u8));
        let said = line(&mut BufReader::new(bundled));
        assert_eq!(said.as_deref(), protocol::started_line(640).strip_suffix('\n'));
        assert_eq!(*locked(&run.stage), Stage::Runs(640));
    }

    #[test]
    fn a_keys_signal_that_all_were_sent_is_not_passed_on() {
        let _keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut together, stage) = app(false);
        KEYS_SENT[0].flag().store(true, Ordering::SeqCst);
        pass_on(libc::SIGINT, &stage, false);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(together.try_wait().unwrap(), None, "it was sent the key itself");
        // The next that who asked passes on is one the runner was not sent.
        pass_on(libc::SIGINT, &stage, false);
        assert_eq!(together.wait().unwrap().signal(), Some(libc::SIGINT));
        // An app that left the group was sent none.
        let (mut apart, stage) = app(true);
        KEYS_SENT[0].flag().store(true, Ordering::SeqCst);
        pass_on(libc::SIGINT, &stage, false);
        assert_eq!(apart.wait().unwrap().signal(), Some(libc::SIGINT));
    }

    #[test]
    fn the_app_is_sent_what_who_asked_or_the_runner_was() {
        for signal in TO_THE_APP {
            for by_runner in [false, true] {
                let (mut app, stage) = app(false);
                let (mut link, runners) = UnixStream::pair().unwrap();
                let (sent, wake) = sysapi::fd::pipe().unwrap();
                let mut wake = std::io::PipeWriter::from(wake);
                if by_runner {
                    wake.write_all(&[signal as u8]).unwrap();
                } else {
                    link.write_all(signal_line(signal).as_bytes()).unwrap();
                }
                let listening = Arc::clone(&stage);
                let listener = std::thread::spawn(move || {
                    listen(Some(BufReader::new(runners)), sent, &listening, || false);
                });
                assert_eq!(app.wait().unwrap().signal(), Some(signal));
                *locked(&stage) = Stage::Ended;
                drop(link);
                listener.join().unwrap();
            }
        }
    }

    #[test]
    fn a_runner_nobody_waits_for_passes_on_what_it_is_sent() {
        let (mut app, stage) = app(true);
        let (sent, wake) = sysapi::fd::pipe().unwrap();
        let mut wake = std::io::PipeWriter::from(wake);
        let listener = std::thread::spawn(move || listen(None, sent, &stage, || false));
        wake.write_all(&[libc::SIGTERM as u8]).unwrap();
        assert_eq!(app.wait().unwrap().signal(), Some(libc::SIGTERM));
        drop(wake);
        listener.join().unwrap();
    }

    #[test]
    fn an_app_hangs_up_when_who_asked_ends() {
        let (mut app, stage) = app(true);
        let (link, runners) = UnixStream::pair().unwrap();
        let (sent, _wake) = sysapi::fd::pipe().unwrap();
        drop(link);
        listen(Some(BufReader::new(runners)), sent, &stage, || false);
        assert_eq!(app.wait().unwrap().signal(), Some(libc::SIGHUP));
    }

    #[test]
    fn an_app_hung_up_with_its_session_is_hung_up_by_nobody_else() {
        let (mut app, stage) = app(true);
        let (mut link, runners) = UnixStream::pair().unwrap();
        let (sent, wake) = sysapi::fd::pipe().unwrap();
        // The runner's own hangup, the one who asked had, and its end.
        std::io::PipeWriter::from(wake).write_all(&[libc::SIGHUP as u8]).unwrap();
        link.write_all(signal_line(libc::SIGHUP).as_bytes()).unwrap();
        drop(link);
        listen(Some(BufReader::new(runners)), sent, &stage, || true);
        assert_eq!(app.try_wait().unwrap(), None);
        // What is no hangup reaches it as ever.
        pass_on(libc::SIGTERM, &stage, false);
        assert_eq!(app.wait().unwrap().signal(), Some(libc::SIGTERM));
    }

    #[test]
    fn a_hangup_of_the_session_may_come_a_moment_after_its_effect() {
        let begun = Instant::now();
        assert!(soon(|| begun.elapsed() >= Duration::from_millis(20)));
        assert!(!soon(|| false));
    }

    #[test]
    fn an_app_is_not_started_again_once_who_asked_ended() {
        let (link, asker) = UnixStream::pair().unwrap();
        let (proof, _bundled) = UnixStream::pair().unwrap();
        let input = BufReader::new(link.try_clone().unwrap());
        let stage = Arc::new(Mutex::new(Stage::Ended));
        let mut run = run_of(proof, link, Arc::clone(&stage));
        let (sent, _wake) = sysapi::fd::pipe().unwrap();
        drop(asker);
        listen(Some(input), sent, &stage, || false);
        assert!(!run.begin_again().unwrap());
    }

    #[test]
    fn what_an_app_leaves_running_past_its_time_is_killed_and_nothing_else() {
        let (mut slow, stage) = app(true);
        kill_after(&stage, Duration::ZERO);
        assert_eq!(slow.wait().unwrap().signal(), Some(libc::SIGKILL));
        // One that ended in time, or that was started again meanwhile.
        for then in [Stage::Ended, Stage::HungUp, Stage::Before, Stage::Runs(u64::MAX)] {
            let (mut other, stage) = app(true);
            let ending = Arc::clone(&stage);
            let waiter =
                std::thread::spawn(move || kill_after(&ending, Duration::from_millis(100)));
            std::thread::sleep(Duration::from_millis(20));
            *locked(&stage) = then;
            waiter.join().unwrap();
            assert_eq!(other.try_wait().unwrap(), None, "{then:?}");
            other.kill().unwrap();
            other.wait().unwrap();
        }
    }

    #[test]
    fn nothing_is_sent_to_a_process_that_took_an_app_s_number() {
        let (mut app, stage) = app(true);
        app.kill().unwrap();
        *locked(&stage) = Stage::Ended;
        pass_on(libc::SIGTERM, &stage, false);
        hang_up(&stage, false);
        assert_eq!(app.wait().unwrap().signal(), Some(libc::SIGKILL));
    }
}
