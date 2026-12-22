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
//!   then each signal sent to it, for the app;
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
//! An app a desktop starts has a runner with no link: nobody waits for it.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsFd, RawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accounts::request::Request;
use sysapi::poll::{PollFd, poll};
use sysapi::process::{self, Who};
use sysapi::signal::{self, Caught};

use super::protocol::{self, Answer, Found};
use super::run::{self, By};
use super::{answer, grants::Grant};
use crate::args::{Arg, Args};
use crate::util::{self, Fail, fail, fail_with, usage};
use crate::{elevate, signin};

/// The signals sent to the program that asked for an app that are passed
/// on to the app: those a person, a shell or `timeout` sends a program.
const PASSED_ON: [libc::c_int; 6] =
    [libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGHUP, libc::SIGUSR1, libc::SIGUSR2];

/// The most an [`Order`] takes: more than the kernel lets a program be
/// started with.
const ORDER_MAX: u64 = 16 * 1024 * 1024;

/// The longest line of the link but an order's fields and a failure's
/// words.
const LINE_MAX: u64 = 64;

/// What to run of the app, and with what of the asker's.
#[derive(Debug, Default, PartialEq, Eq)]
struct Order {
    /// The command, or the bundle's program with none.
    command: Option<String>,
    /// The folder the asker is in.
    folder: PathBuf,
    /// The asker's niceness.
    nice: i32,
    /// What of the asker's environment an app's is made from.
    env: Vec<(String, String)>,
    args: Vec<OsString>,
}

impl Order {
    /// Its bytes: a line with the length of the rest, which is its fields,
    /// with a NUL between each two, as none holds one.
    fn bytes(&self) -> Vec<u8> {
        let mut fields: Vec<Vec<u8>> = vec![
            self.command.clone().unwrap_or_default().into_bytes(),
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
        let command = Some(text()?).filter(|command| !command.is_empty());
        let folder = PathBuf::from(OsString::from_vec(fields.next()?));
        let mut text = || String::from_utf8(fields.next()?).ok();
        let nice = text()?.parse().ok()?;
        let count: usize = text()?.parse().ok()?;
        let mut env = Vec::new();
        for _ in 0..count {
            let (name, value) = text()?.split_once('=').map(|(n, v)| (n.into(), v.into()))?;
            env.push((name, value));
        }
        Some(Order { command, folder, nice, env, args: fields.map(OsString::from_vec).collect() })
    }
}

/// What the runner says on the link.
#[derive(Debug)]
enum Said {
    /// The app ended with this exit status.
    Done(i32),
    /// The app stopped, alone.
    Stopped,
    /// The app did not start.
    Failed(Fail),
}

impl Said {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Said::Done(code) => format!("done {code}\n"),
            Said::Stopped => "stopped\n".into(),
            Said::Failed(why) => {
                format!("failed {} {}\n{}", why.code, why.message.len(), why.message)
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
        if let Some(code) = line.strip_prefix("done ") {
            return code.parse().ok().map(Said::Done);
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

/// Has authd run the app `found` names for this program, with its
/// descriptors 0 to 2, and waits for it: its exit status.
pub(super) fn ask(found: &Found, command: Option<&str>, args: Vec<OsString>) -> Result<i32, Fail> {
    let order = Order {
        command: command.map(String::from),
        folder: std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
        nice: process::priority(Who::Process(0)).unwrap_or(0),
        env: run::caller_environment().into_iter().filter(run::passes_on).collect(),
        args,
    };
    let (link, runners) = UnixStream::pair().map_err(|e| util::failed(&"a link", e))?;
    // Caught before the app starts, so that none sent to this program is
    // lost to it. One that was ignored as this program started stays so.
    let (sent, wake) = sysapi::fd::pipe().map_err(|e| util::failed(&"a pipe", e))?;
    // The handler does not wait for room: a full pipe wakes the loop
    // already, and loses only a repeat of a signal.
    let caught = sysapi::fd::set_nonblocking(&wake, true)
        .and_then(|()| ASKER_SENT.wake_through(wake))
        .and_then(|()| {
            PASSED_ON
                .into_iter()
                .filter(|&passed| !signal::ignored_at_start(passed))
                .try_for_each(|passed| signal::catch(passed, &ASKER_SENT, libc::SA_RESTART))
        })
        // The runner may end first, and says why, or that is said here.
        .and_then(|()| signal::ignore(libc::SIGPIPE));
    caught.map_err(|e| util::failed(&"its signals", e))?;
    let request = Request::RunApp { id: found.id.clone(), display: elevate::own_display() };
    let [input, output, error] = elevate::standard();
    let descriptors = [input, output, error, runners.as_fd()];
    let (answer, _) = elevate::ask_with(&request, &descriptors)?;
    elevate::done(answer)?;
    drop(runners);
    // A runner that takes no more of it has ended, and said why.
    let _ = (&link).write_all(&order.bytes());
    wait(&link, &sent)
}

/// Waits for the app at the other end of `link`, passing on the signals
/// that come through `sent`: its exit status.
fn wait(link: &UnixStream, sent: impl AsFd) -> Result<i32, Fail> {
    let mut input = BufReader::new(link);
    let mut last = None;
    loop {
        // What was read already is taken before waiting.
        let time = (!input.buffer().is_empty()).then_some(Duration::ZERO);
        let mut fds =
            [PollFd::new(link.as_fd(), libc::POLLIN), PollFd::new(sent.as_fd(), libc::POLLIN)];
        match poll(&mut fds, time) {
            Err(err) if err.kind() != io::ErrorKind::Interrupted => {
                return Err(util::failed(&"waiting for the app", err));
            }
            _ => {}
        }
        let [said, signalled] = fds.map(|fd| fd.revents() != 0);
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

/// The signals the runner itself was sent since they were last passed on,
/// in the order of [`PASSED_ON`].
static RUNNER_SENT: [Caught; PASSED_ON.len()] = [const { Caught::new() }; PASSED_ON.len()];

/// How far a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The app has not started: the person may be being asked.
    Before,
    /// The app is this process.
    Runs(u64),
    /// The app was waited for.
    Ended,
}

/// A run authd started, as its runner has it.
pub(crate) struct Run {
    /// bundled's connection, which proves it.
    proof: UnixStream,
    /// The link to who asked, if anyone did.
    link: Option<UnixStream>,
    stage: Arc<Mutex<Stage>>,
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
        // A signal that the group was sent before the app was in it did
        // not reach the app: it is passed on.
        for sent in &RUNNER_SENT {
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
        let mut stage = locked(&self.stage);
        if self.link.is_some() {
            for (passed, sent) in PASSED_ON.into_iter().zip(&RUNNER_SENT) {
                signal::catch(passed, sent, libc::SA_RESTART)
                    .map_err(|e| format!("its signals: {}", util::strip_os_error(&e)))?;
            }
        }
        (&self.proof)
            .write_all(protocol::started_line(process).as_bytes())
            .map_err(|_| "bundled, which keeps the apps, went away: run it again".to_string())?;
        *stage = Stage::Runs(process);
        Ok(Starting { _stage: stage })
    }

    /// The app was waited for: its number is no longer its.
    pub(crate) fn ended(&self) {
        *locked(&self.stage) = Stage::Ended;
    }

    /// The app stopped, alone: who asked is to stop too, if anyone did.
    pub(crate) fn stopped(&self) {
        self.say(&Said::Stopped);
    }

    fn say(&self, said: &Said) {
        if let Some(link) = &self.link {
            // Who asked may have ended.
            let _ = (&*link).write_all(&said.bytes());
        }
    }
}

/// Passes on to the app each signal that comes on the link, until who
/// asked ends.
fn listen(mut input: BufReader<UnixStream>, stage: &Mutex<Stage>) {
    while let Some(line) = line(&mut input) {
        let Some(signal) = line.strip_prefix("signal ").and_then(|n| n.parse().ok()) else { break };
        pass_on(signal, stage);
    }
    hang_up(stage);
}

/// Sends the app `signal`, which the program that asked was sent. When all
/// the group was, as by a terminal's Ctrl+C, the runner was too, and the
/// app has it already if it is in the group still.
fn pass_on(signal: libc::c_int, stage: &Mutex<Stage>) {
    let stage = locked(stage);
    match *stage {
        // Its action is the default one until the app starts.
        Stage::Before => {
            let _ = signal::raise(signal);
        }
        Stage::Runs(app) => {
            let Ok(app) = i32::try_from(app) else { return };
            let at = PASSED_ON.iter().position(|&passed| passed == signal);
            let runner_too = at.is_some_and(|at| RUNNER_SENT[at].take());
            let together = process::group_of(app).is_ok_and(|g| g == process::process_group());
            if !(runner_too && together) {
                let _ = process::kill(app, signal);
            }
        }
        Stage::Ended => {}
    }
}

/// Who asked ended before the app, killed or not: the app and what it
/// started hang up, as when their terminal closes, and go on if they were
/// stopped, to end.
fn hang_up(stage: &Mutex<Stage>) {
    let stage = locked(stage);
    match *stage {
        Stage::Before => process::exit_now(1),
        Stage::Runs(app) => {
            // Each one found before any is signaled: one whose parent ends
            // is no longer found as its child.
            for process in run::tree(app) {
                if let Ok(process) = i32::try_from(process) {
                    let _ = process::kill(process, libc::SIGHUP);
                    let _ = process::kill(process, libc::SIGCONT);
                }
            }
        }
        Stage::Ended => {}
    }
}

/// `bundle run-started [--no-windows WHY] [--quiet] ID`: the runner of an
/// app that authd starts, with its proof and its link where
/// [`signin::start_runner`] puts them.
pub(super) fn main(args: &mut Args) -> Result<i32, Fail> {
    // First of all, as what is opened next takes the lowest free numbers.
    let proof = sysapi::fd::handed_down(signin::RUNNER_PROOF as RawFd)
        .map_err(|_| usage("bundle run-started is authd's: `bundle run ID` runs an app".into()))?;
    let link = sysapi::fd::handed_down(signin::RUNNER_LINK as RawFd).ok();
    let mut no_windows = None;
    let mut quiet = false;
    args.stop_at_operand();
    let id = loop {
        match args.next()? {
            Some(Arg::Long(l)) if l == "no-windows" => no_windows = Some(args.text()?),
            Some(Arg::Long(l)) if l == "quiet" => quiet = true,
            Some(Arg::Operand(id)) => break id.to_string_lossy().into_owned(),
            _ => return Err(usage("bundle run-started [--no-windows WHY] [--quiet] ID".into())),
        }
    };
    // A program that asked and ended is seen at the link's end.
    let _ = signal::ignore(libc::SIGPIPE);
    let run = Run {
        proof: proof.into(),
        link: link.map(UnixStream::from),
        stage: Arc::new(Mutex::new(Stage::Before)),
    };
    let result = started(&id, &run, no_windows, quiet);
    if run.link.is_none() {
        return result;
    }
    let (said, code) = match result {
        Ok(code) => (Said::Done(code), code),
        Err(why) => {
            let code = why.code;
            (Said::Failed(why), code)
        }
    };
    run.say(&said);
    Ok(code)
}

/// Runs the app `id` for `run`: its exit status.
fn started(id: &str, run: &Run, no_windows: Option<String>, quiet: bool) -> Result<i32, Fail> {
    let order = match &run.link {
        Some(link) => {
            let link = link.try_clone().map_err(|e| util::failed(&"its link", e))?;
            let mut input = BufReader::new(link);
            let order =
                Order::read(&mut input).ok_or_else(|| fail("what to run did not come".into()))?;
            let stage = Arc::clone(&run.stage);
            std::thread::Builder::new()
                .name("link".into())
                .spawn(move || listen(input, &stage))
                .map_err(|e| util::failed(&"following who asked", e))?;
            order
        }
        // Started by a desktop: out of authd's process group.
        None => {
            let _ = process::new_session();
            Order { folder: "/".into(), ..Order::default() }
        }
    };
    if order.nice > 0 {
        let _ = process::set_priority(Who::Process(0), order.nice);
    }
    // A Linux bundle's program may be told where it was started; a folder
    // that is gone is not where it is.
    let _ = std::env::set_current_dir(&order.folder);
    let (found, said, proof) = found(id, &run.proof)?;
    let by = By::authd(order.env, no_windows, quiet, proof, run);
    run::start_here(&found, &said, order.command.as_deref(), order.args, by)
}

/// bundled's answer on `proof`: the bundle, what the person said of its
/// permissions, and the connection, to read what ends the run from.
fn found(id: &str, proof: &UnixStream) -> Result<(Found, Vec<Grant>, BufReader<UnixStream>), Fail> {
    let proof = proof
        .set_nonblocking(false)
        .and_then(|()| proof.try_clone())
        .map_err(|e| util::failed(&"bundled's connection", e))?;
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
    use super::*;

    #[test]
    fn an_order_comes_as_it_was_given() {
        let orders = [
            Order::default(),
            Order {
                command: Some("notes".into()),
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
        for bad in ["", "order 5\nabc", "order x\n", "done 0\n", "order 3\n\0\0\0", "order 1\n\0"] {
            assert_eq!(Order::read(&mut bad.as_bytes()), None, "{bad:?}");
        }
    }

    #[test]
    fn what_a_runner_says_reads_back() {
        let mut bytes = Said::Stopped.bytes();
        let why = "org.example.notes: it lacks a folder\nand more".to_string();
        bytes.extend(Said::Failed(fail_with(3, why.clone())).bytes());
        bytes.extend(Said::Done(130).bytes());
        let mut input = &bytes[..];
        assert!(matches!(Said::read(&mut input), Some(Said::Stopped)));
        let failed = Said::read(&mut input);
        assert!(matches!(failed, Some(Said::Failed(f)) if f.message == why && f.code == 3));
        assert!(matches!(Said::read(&mut input), Some(Said::Done(130))));
        assert!(Said::read(&mut input).is_none());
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
        assert_eq!(wait(&link, &sent).ok(), Some(143));
        assert_eq!(app.join().unwrap().as_deref(), Some("signal 15"));
        // A runner that ends with no word, and nothing sent.
        let (link, runner) = UnixStream::pair().unwrap();
        let (sent, _wake) = sysapi::fd::pipe().unwrap();
        drop(runner);
        assert!(wait(&link, &sent).unwrap_err().message.contains("runner"));
    }

    #[test]
    fn a_signal_reaches_an_app_that_did_not_have_it() {
        use std::os::unix::process::{CommandExt, ExitStatusExt};
        let mut sleeper = std::process::Command::new("sleep");
        // In a group of its own, as an app that leads a job has.
        let mut app = sleeper.arg("60").process_group(0).spawn().unwrap();
        let stage = Mutex::new(Stage::Runs(app.id().into()));
        pass_on(libc::SIGUSR1, &stage);
        assert_eq!(app.wait().unwrap().signal(), Some(libc::SIGUSR1));
        *locked(&stage) = Stage::Ended;
        // Nothing is sent to a process that took its number.
        pass_on(libc::SIGKILL, &stage);
        hang_up(&stage);
    }
}
