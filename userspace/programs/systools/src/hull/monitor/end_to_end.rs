// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The monitor run as a process, against a runtime made of a shell script
//! (and, for a terminal, of this test program started again), the way
//! Podman runs it: sync and start pipes as seqpacket pairs named in the
//! environment, conmon's command line, then the attach socket, the log, the
//! exit files and the exit command checked from outside.
//!
//! The monitor sets itself subreaper and reaps, which no test thread may do
//! to the test program, so each test starts the test program again with the
//! arguments in the environment, and that process runs [`monitor_entry`],
//! which does nothing in any other run. The monitor is given `--sync`: a
//! fork needs a process with one thread, which the test program, a harness
//! thread beside its main thread, is not, so the fork and the conmon pid
//! file of a monitor that detaches are not covered here. The fake runtime
//! of the terminal test is [`fake_runtime_entry`] the same way, reached
//! through `TERMINAL_RUNTIME_SCRIPT`. The tests hold one lock, since
//! the pipes they hand to the monitor have close-on-exec clear while the
//! child starts, and another test's child must not get them.
//!
//! When a test hangs, the monitor's standard error is in `monitor.err` in
//! the test's folder under the system's temporary folder, which a failed
//! test leaves.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use socket2::{Domain, SockAddr, Socket, Type};
use sysapi::{net, numbered, poll, terminal};

use super::args::{Invocation, parse};
use super::run;
use crate::hull::exec;
use crate::stand_in;

/// Names the arguments of the monitor, joined by [`SEPARATOR`], for the
/// process that is to run it.
const MONITOR_ARGS: &str = "HULL_MONITOR_TEST_ARGS";
/// The runtime's arguments, joined by spaces, for the fake runtime
/// process.
const RUNTIME_ARGS: &str = "HULL_FAKE_RUNTIME_ARGS";
const SEPARATOR: char = '\u{1f}';
const PATIENCE: Duration = Duration::from_secs(10);

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

/// The shell script that is the runtime: it records its verb and the
/// container's ID, and its whole command line in a second file, fails for
/// the container `fail`, and for a create, a restore or an exec starts
/// `$FAKE_CONTAINER` in the background with the runtime's own input and
/// output, and writes its process number to the pid file. The container
/// outlives the script, and the subreaper takes it over: it waits at a fifo
/// that the script holds open for as long as it runs. A shell takes any
/// child that has ended out of the process table after each command, so the
/// monitor would never learn of the end of a container that ended sooner.
const RUNTIME_SCRIPT: &str = r#"#!/bin/sh
echo "$*" >> "$FAKE_RUNTIME_LOG.argv"
verb=
while [ $# -gt 0 ]; do
  case "$1" in
    create|restore|exec) verb=$1 ;;
    --pid-file) pidfile=$2; shift ;;
    --bundle|--process|--console-socket|--image-path|--work-path) shift ;;
    --detach|--no-pivot|--no-new-keyring|--frozen|--tcp-established) ;;
    *) id=$1 ;;
  esac
  shift
done
echo "$verb $id" >> "$FAKE_RUNTIME_LOG"
if [ "$id" = fail ]; then
  echo "runtime says no" >&2
  exit 3
fi
exec 3<&0
gate="$pidfile.$$"
mkfifo "$gate"
sh -c 'read -r end < "$0"; exec sh -c "$FAKE_CONTAINER"' "$gate" <&3 3<&- &
exec 4> "$gate"
echo $! > "$pidfile"
"#;

/// A runtime that starts this test program as [`fake_runtime_entry`], which
/// makes the terminal a container with a terminal needs.
const TERMINAL_RUNTIME_SCRIPT: &str = r#"#!/bin/sh
HULL_FAKE_RUNTIME_ARGS="$*" exec "$HULL_TEST_PROGRAM" --exact \
  hull::monitor::end_to_end::fake_runtime_entry --test-threads=1 --nocapture >/dev/null
"#;

/// Runs the monitor in the process the tests start, which is the test
/// program again with [`MONITOR_ARGS`] set; in any other run it is a test
/// that passes.
#[test]
fn monitor_entry() {
    let Ok(joined) = std::env::var(MONITOR_ARGS) else { return };
    let args: Vec<String> = joined.split(SEPARATOR).map(str::to_owned).collect();
    let Ok(Invocation::Run(options)) = parse(&args, "/") else { std::process::exit(2) };
    std::process::exit(run::run(&options));
}

/// The runtime of a container with a terminal: makes a pseudo-terminal,
/// sends its master to the console socket, starts `$FAKE_CONTAINER` on its
/// slave and writes the pid file. In any other run it is a test that
/// passes.
#[test]
fn fake_runtime_entry() {
    let Ok(joined) = std::env::var(RUNTIME_ARGS) else { return };
    let words: Vec<&str> = joined.split(' ').collect();
    let after = |flag: &str| {
        let at = words.iter().position(|word| *word == flag).expect("the runtime gets the flag");
        words[at + 1].to_owned()
    };
    let pty = terminal::open_pty(None).expect("a pseudo-terminal");
    let console = connect(&after("--console-socket"));
    let console = UnixStream::from(OwnedFd::from(console));
    net::send_with_fds(&console, b"pty", &[pty.master.as_fd()]).expect("the master is sent");
    let slave = |stdio: &OwnedFd| Stdio::from(stdio.try_clone().expect("a duplicate"));
    let container = Command::new("/bin/sh")
        .args(["-c", &std::env::var("FAKE_CONTAINER").expect("the container's script")])
        .stdin(slave(&pty.terminal))
        .stdout(slave(&pty.terminal))
        .stderr(slave(&pty.terminal))
        .spawn()
        .expect("the container starts");
    fs::write(after("--pid-file"), container.id().to_string()).expect("the pid file");
    std::process::exit(0);
}

fn connect(path: &str) -> Socket {
    let client = Socket::new(Domain::UNIX, Type::SEQPACKET, None).expect("a socket");
    client.connect(&SockAddr::unix(path).expect("an address")).expect("the connection");
    client
}

/// A test's folder, its runtime and what the monitor writes.
struct Fixture {
    dir: PathBuf,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Fixture {
    fn new(name: &str, runtime: &str) -> Fixture {
        let lock = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("hull-e2e-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for folder in ["bundle", "persist", "exits"] {
            fs::create_dir_all(dir.join(folder)).expect("the test folders are made");
        }
        stand_in::program(&dir.join("runtime"), runtime);
        Fixture { dir, _lock: lock }
    }

    fn path(&self, name: &str) -> String {
        self.dir.join(name).to_string_lossy().into_owned()
    }

    /// The command line every test starts from: a container `ctr1` in the
    /// bundle, with the runtime script and the sockets in the folder.
    fn arguments(&self, extra: &[&str]) -> Vec<String> {
        let mut args: Vec<String> = [
            "-c",
            "ctr1",
            "-u",
            "uuid1",
            "-r",
            &self.path("runtime"),
            "-b",
            &self.path("bundle"),
            "-p",
            &self.path("bundle/pidfile"),
            "--api-version",
            "1",
            "--full-attach",
            "--sync",
            "--socket-dir-path",
            &self.path(""),
        ]
        .iter()
        .map(|word| (*word).to_owned())
        .collect();
        args.extend(extra.iter().map(|word| (*word).to_owned()));
        args
    }

    /// Starts the monitor as Podman does: the test program again, with
    /// the arguments and the pipes, and returns it with Podman's ends.
    fn start(&self, args: &[String], container: &str) -> Monitor {
        let (sync, sync_child) = pair();
        let (start, start_child) = pair();
        let (attach, attach_child) = pair();
        let numbers: Vec<i32> = [sync_child, start_child, attach_child]
            .into_iter()
            .map(|end| {
                let number = numbered::keep(OwnedFd::from(end));
                numbered::set_close_on_exec(number, false).expect("the end is handed down");
                number
            })
            .collect();
        let program = std::env::current_exe().expect("the test program's path");
        let log = File::create(self.dir.join("monitor.err")).expect("the monitor's error file");
        let child = Command::new(&program)
            .args(["--exact", "hull::monitor::end_to_end::monitor_entry"])
            .args(["--test-threads=1", "--nocapture"])
            .env(MONITOR_ARGS, args.join(&SEPARATOR.to_string()))
            .env("_OCI_SYNCPIPE", numbers[0].to_string())
            .env("_OCI_STARTPIPE", numbers[1].to_string())
            .env("_OCI_ATTACHPIPE", numbers[2].to_string())
            .env("FAKE_RUNTIME_LOG", self.path("runtime.log"))
            .env("FAKE_CONTAINER", container)
            .env("HULL_TEST_PROGRAM", &program)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .expect("the monitor starts");
        for number in numbers {
            numbered::close(number).expect("the monitor has its own copy");
        }
        Monitor { child, sync, start, attach, folder: self.dir.clone() }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // A test that failed leaves its folder for a person to read; one
        // that passed does not.
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

fn pair() -> (Socket, Socket) {
    Socket::pair(Domain::UNIX, Type::SEQPACKET, None).expect("a seqpacket pair")
}

/// The monitor as the test sees it: Podman's ends of the pipes.
struct Monitor {
    child: Child,
    sync: Socket,
    start: Socket,
    attach: Socket,
    folder: PathBuf,
}

impl Monitor {
    fn signal_start(&self) {
        (&self.start).write_all(&[0]).expect("the start byte is written");
    }

    /// One message from `socket`, `what` in words, as text.
    fn message(&self, socket: &Socket, what: &str) -> String {
        let mut buffer = [0u8; 9000];
        if !poll::wait_readable(socket, PATIENCE).expect("a wait") {
            let said = fs::read_to_string(self.folder.join("monitor.err")).unwrap_or_default();
            panic!("{what} did not come; the monitor said: {said:?}");
        }
        let read = (&*socket).read(&mut buffer).expect("a message");
        String::from_utf8_lossy(&buffer[..read]).into_owned()
    }

    fn sync_line(&self) -> String {
        self.message(&self.sync, "a line on the sync socket")
    }

    /// Waits for the monitor to end and gives its exit status.
    fn status(&mut self) -> Option<i32> {
        self.child.wait().expect("the monitor ends").code()
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // The monitor of a test that failed would stay for good.
        let pid = fs::read_to_string(self.folder.join("conmon-pid"))
            .ok()
            .and_then(|text| text.trim().parse::<i32>().ok());
        if let Some(pid) = pid {
            let _ = sysapi::process::kill(pid, libc::SIGKILL);
        }
    }
}

/// The monitor's process number, from the pid file it wrote.
fn monitor_pid(pidfile: &str) -> i32 {
    wait_until("the conmon pid file", || fs::metadata(pidfile).is_ok());
    fs::read_to_string(pidfile).expect("the conmon pid file").trim().parse().expect("a pid")
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn contents(path: &str) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

/// Reads records from an attach client until every wanted text has come,
/// each as `STREAM:DATA`.
fn records_until(client: &Socket, wanted: &[&str]) -> String {
    let mut seen = String::new();
    let deadline = Instant::now() + PATIENCE;
    while !wanted.iter().all(|text| seen.contains(text)) {
        assert!(Instant::now() < deadline, "timed out; seen {seen:?}, wanted {wanted:?}");
        if poll::wait_readable(client, Duration::from_millis(100)).expect("a wait") {
            let mut buffer = [0u8; 9000];
            let read = (&*client).read(&mut buffer).expect("a record");
            assert!(read > 0, "the monitor closed the client; seen {seen:?}");
            seen.push_str(&format!("{}:{}", buffer[0], String::from_utf8_lossy(&buffer[1..read])));
        }
    }
    seen
}

#[test]
fn a_container_with_pipes_is_attached_logged_and_ended() {
    let fx = Fixture::new("pipes", RUNTIME_SCRIPT);
    let (log, marker) = (fx.path("container.log"), fx.path("ran"));
    let args = fx.arguments(&[
        "-i",
        "-n",
        "name",
        "--persist-dir",
        &fx.path("persist"),
        "--exit-dir",
        &fx.path("exits"),
        "-l",
        &format!("k8s-file:{log}"),
        "--conmon-pidfile",
        &fx.path("conmon-pid"),
        "--exit-command",
        "/bin/sh",
        "--exit-command-arg",
        "-c",
        "--exit-command-arg",
        &format!("echo ran > {marker}"),
    ]);
    let container = "echo ready; read l; echo \"got $l\"; echo \"oops $l\" >&2; read l2; \
                     echo \"got $l2\"; exit 7";
    let mut monitor = fx.start(&args, container);
    monitor.signal_start();
    let line = monitor.sync_line();
    let pid: i32 = line
        .strip_prefix("{\"data\": ")
        .and_then(|rest| rest.strip_suffix("}\n"))
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("the sync line was {line:?}"));
    assert!(pid > 1, "the container's pid is told");
    assert!(monitor_pid(&fx.path("conmon-pid")) > 1);
    assert_eq!(contents(&fx.path("runtime.log")), "create ctr1\n");

    let client = connect(&fx.path("bundle/attach"));
    (&client).write_all(b"ping\n").expect("input goes to the container");
    // What the container wrote before the monitor read it may come in the
    // same record as the answer, so the stream is checked for the text.
    records_until(&client, &["got ping\n", "3:oops ping\n"]);
    wait_until("the log to hold the first lines", || {
        let text = contents(&log);
        text.contains(" stdout F ready\n")
            && text.contains(" stdout F got ping\n")
            && text.contains(" stderr F oops ping\n")
    });

    // The `ctl` fifo's reopen starts the log again.
    let mut ctl = OpenOptions::new().write(true).open(fx.path("bundle/ctl")).expect("the fifo");
    ctl.write_all(b"2 0 0\n").expect("the reopen is written");
    wait_until("the log to be reopened", || !contents(&log).contains("ready"));
    (&client).write_all(b"second\n").expect("input goes to the container");
    records_until(&client, &["got second\n"]);

    wait_until("the exit files", || contents(&fx.path("exits/ctr1")) == "7");
    assert_eq!(contents(&fx.path("persist/exit")), "7");
    wait_until("the exit command", || contents(&marker) == "ran\n");
    assert_eq!(monitor.status(), Some(0));
    assert!(!fx.dir.join("bundle/attach").exists(), "the socket goes with the monitor");
    let text = contents(&log);
    assert!(text.contains(" stdout F got second\n") && !text.contains("ready"), "{text:?}");
}

#[test]
fn a_log_that_cannot_start_again_still_leaves_the_exit_status() {
    let fx = Fixture::new("full-log", RUNTIME_SCRIPT);
    let log = fx.path("container.log");
    fs::create_dir(format!("{log}.tmp")).expect("a folder in the new file's way");
    let args = fx.arguments(&[
        "--persist-dir",
        &fx.path("persist"),
        "--exit-dir",
        &fx.path("exits"),
        "--log-size-max",
        "100",
        "-l",
        &format!("k8s-file:{log}"),
    ]);
    let mut monitor = fx.start(&args, "echo one; echo two; sleep 0.3; echo three; exit 3");
    monitor.signal_start();
    monitor.sync_line();
    wait_until("the exit files", || contents(&fx.path("exits/ctr1")) == "3");
    assert_eq!(monitor.status(), Some(0));
}

#[test]
fn the_keepers_word_that_memory_ran_out_makes_the_oom_files() {
    let fx = Fixture::new("oom", RUNTIME_SCRIPT);
    let state = fx.path("state/ctr1");
    fs::create_dir_all(&state).expect("the state folder");
    fs::write(format!("{state}/memory-end"), "limit").expect("what the keeper leaves");
    let args = fx.arguments(&[
        "--persist-dir",
        &fx.path("persist"),
        "--exit-dir",
        &fx.path("exits"),
        "--runtime-arg",
        "--root",
        "--runtime-arg",
        &fx.path("state"),
        "-l",
        "none",
    ]);
    let mut monitor = fx.start(&args, "kill -9 $$");
    monitor.signal_start();
    monitor.sync_line();
    wait_until("the exit files", || contents(&fx.path("exits/ctr1")) == "137");
    assert!(fx.dir.join("persist/oom").exists() && fx.dir.join("bundle/oom").exists());
    assert_eq!(monitor.status(), Some(0));
}

#[test]
fn a_runtime_that_fails_gives_its_words_on_the_sync_pipe_and_ends_the_monitor() {
    let fx = Fixture::new("fails", RUNTIME_SCRIPT);
    let mut args = fx.arguments(&["-l", "none"]);
    args[1] = String::from("fail");
    let mut monitor = fx.start(&args, "true");
    monitor.signal_start();
    assert_eq!(monitor.sync_line(), "{\"data\": -1, \"message\": \"runtime says no\\n\"}\n");
    assert_eq!(monitor.status(), Some(1));
}

#[test]
fn an_exec_session_is_attached_before_it_starts_and_reports_its_exit_code() {
    let fx = Fixture::new("exec", RUNTIME_SCRIPT);
    let spec = fx.path("process.json");
    fs::write(&spec, "{}").expect("the process spec is written");
    let args = fx.arguments(&[
        "-e",
        "--exec-attach",
        "--exec-process-spec",
        &spec,
        "-l",
        "none",
        "--conmon-pidfile",
        &fx.path("conmon-pid"),
    ]);
    let mut monitor = fx.start(&args, "echo exec-out; exit 5");
    monitor.signal_start();
    assert_eq!(monitor.message(&monitor.attach, "the word that it is attached"), "{\"data\": 0}\n");
    let client = connect(&fx.path("bundle/attach"));
    // Podman attaches first and then lets the runtime run the exec, so
    // that no output is lost.
    assert!(!fx.dir.join("runtime.log").exists(), "the exec waits for the second byte");
    monitor.signal_start();
    assert!(monitor.sync_line().starts_with("{\"data\": "));
    records_until(&client, &["2:exec-out\n"]);
    assert_eq!(monitor.sync_line(), "{\"data\": 5}\n");
    assert_eq!(contents(&fx.path("runtime.log")), "exec ctr1\n");
    // An exec session's exit code is the monitor's own.
    assert_eq!(monitor.status(), Some(5));
}

#[test]
fn a_container_with_a_terminal_is_driven_through_the_master_the_runtime_sent() {
    let fx = Fixture::new("terminal", TERMINAL_RUNTIME_SCRIPT);
    let log = fx.path("container.log");
    let args = fx.arguments(&[
        "-t",
        "-i",
        "-l",
        &format!("k8s-file:{log}"),
        "--exit-dir",
        &fx.path("exits"),
        "--conmon-pidfile",
        &fx.path("conmon-pid"),
    ]);
    let container = "echo tty-ready; while read l; do case \"$l\" in size) stty size;; \
                     quit) exit 3;; *) echo \"tty got $l\";; esac; done";
    let mut monitor = fx.start(&args, container);
    monitor.signal_start();
    assert!(monitor.sync_line().starts_with("{\"data\": "));
    wait_until("the log to hold the first line", || contents(&log).contains(" stdout F tty-ready"));

    let client = connect(&fx.path("bundle/attach"));
    (&client).write_all(b"x\n").expect("input goes to the terminal");
    records_until(&client, &["tty got x"]);

    // A resize through the fifo reaches the terminal: ask the container
    // for its size until it says the new one.
    let mut ctl = OpenOptions::new().write(true).open(fx.path("bundle/ctl")).expect("the fifo");
    ctl.write_all(b"1 30 100\n").expect("the resize is written");
    let deadline = Instant::now() + PATIENCE;
    let mut seen = String::new();
    while !seen.contains("30 100") {
        assert!(Instant::now() < deadline, "the size never changed; seen {seen:?}");
        (&client).write_all(b"size\n").expect("input goes to the terminal");
        if poll::wait_readable(&client, Duration::from_millis(200)).expect("a wait") {
            let mut buffer = [0u8; 9000];
            let read = (&client).read(&mut buffer).expect("a record");
            seen.push_str(&String::from_utf8_lossy(&buffer[1..read]));
        }
    }
    (&client).write_all(b"quit\n").expect("input goes to the terminal");
    wait_until("the exit file", || contents(&fx.path("exits/ctr1")) == "3");
    assert_eq!(monitor.status(), Some(0));
}

/// Starts an exec session on a terminal as Podman does for `exec -it`, with
/// `env` in its process spec, and takes it to where the runtime has run:
/// the monitor and the client that attached.
fn exec_on_a_terminal(fx: &Fixture, env: &str, container: &str) -> (Monitor, Socket) {
    let spec = fx.path("process.json");
    let text = format!(r#"{{"terminal": true, "args": ["sh"], "env": ["TERM=linux", "{env}"]}}"#);
    fs::write(&spec, text).expect("the process spec is written");
    let words = ["-e", "--exec-attach", "--exec-process-spec", &spec, "-t", "-i", "-l", "none"];
    let monitor = fx.start(&fx.arguments(&words), container);
    monitor.signal_start();
    assert_eq!(monitor.message(&monitor.attach, "the word that it is attached"), "{\"data\": 0}\n");
    let client = connect(&fx.path("bundle/attach"));
    monitor.signal_start();
    assert!(monitor.sync_line().starts_with("{\"data\": "));
    (monitor, client)
}

#[test]
fn a_marked_exec_session_is_hung_up_when_its_last_client_goes_and_not_before() {
    let fx = Fixture::new("hang-up", TERMINAL_RUNTIME_SCRIPT);
    // It never reads, so only the signal ends it.
    let container = "echo ready; while :; do sleep 0.05; done";
    let (mut monitor, client) = exec_on_a_terminal(&fx, exec::HANGS_UP, container);
    records_until(&client, &["ready"]);
    let second = connect(&fx.path("bundle/attach"));
    // Neither the end of what a client sends nor one client's going is the
    // last client's.
    second.shutdown(std::net::Shutdown::Write).expect("the client ends its input");
    drop(client);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(monitor.child.try_wait().expect("a look at the monitor"), None);
    drop(second);
    assert_eq!(monitor.sync_line(), "{\"data\": 129}\n");
    assert_eq!(monitor.status(), Some(129));
}

#[test]
fn a_hung_up_process_that_stays_is_killed() {
    let fx = Fixture::new("hang-up-kill", TERMINAL_RUNTIME_SCRIPT);
    let container = "trap '' HUP; echo ready; while :; do sleep 0.05; done";
    let (mut monitor, client) = exec_on_a_terminal(&fx, exec::HANGS_UP, container);
    records_until(&client, &["ready"]);
    drop(client);
    assert_eq!(monitor.sync_line(), "{\"data\": 137}\n");
    assert_eq!(monitor.status(), Some(137));
}

#[test]
fn an_exec_session_without_the_mark_outlives_its_clients() {
    let fx = Fixture::new("no-hang-up", TERMINAL_RUNTIME_SCRIPT);
    let stop = fx.path("stop");
    let container = format!("echo ready; while [ ! -e {stop} ]; do sleep 0.05; done; exit 4");
    let (mut monitor, client) = exec_on_a_terminal(&fx, "LANG=C", &container);
    records_until(&client, &["ready"]);
    drop(client);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(monitor.child.try_wait().expect("a look at the monitor"), None);
    fs::write(&stop, "").expect("the process is told to end");
    assert_eq!(monitor.sync_line(), "{\"data\": 4}\n");
    assert_eq!(monitor.status(), Some(4));
}

#[test]
fn a_container_s_health_checks_run_on_the_timer_podman_sets_through_the_ctl_fifo() {
    let fx = Fixture::new("health", RUNTIME_SCRIPT);
    let (checks, stop) = (fx.path("checks"), fx.path("stop"));
    let args = fx.arguments(&[
        "-l",
        "passthrough",
        "--exit-dir",
        &fx.path("exits"),
        "--conmon-pidfile",
        &fx.path("conmon-pid"),
        "--healthcheck-command",
        "/bin/sh",
        "--healthcheck-command-arg",
        "-c",
        "--healthcheck-command-arg",
        &format!("echo check >> {checks}"),
    ]);
    let checks_run = || contents(&checks).lines().count();
    let mut monitor = fx.start(&args, &format!("while [ ! -e {stop} ]; do sleep 0.05; done"));
    monitor.signal_start();
    assert!(monitor.sync_line().starts_with("{\"data\": "));
    // A log that passes through has no attach socket, and the fifo is there
    // all the same for the health checks.
    assert!(!fx.dir.join("bundle/attach").exists());
    let mut ctl = OpenOptions::new().write(true).open(fx.path("bundle/ctl")).expect("the fifo");

    ctl.write_all(b"11 200 0\n").expect("the timer is set");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(checks_run(), 0, "a timer that is not started runs nothing");

    ctl.write_all(b"12 0 0\n").expect("the timer is started");
    wait_until("a check at once and another an interval later", || checks_run() >= 2);

    ctl.write_all(b"13 0 0\n").expect("the timer is stopped");
    // A check that ran when the stop came finishes.
    std::thread::sleep(Duration::from_millis(100));
    let after_stop = checks_run();
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(checks_run(), after_stop, "a stopped timer runs no more checks");

    fs::write(&stop, "").expect("the container is told to end");
    wait_until("the exit file", || contents(&fx.path("exits/ctr1")) == "0");
    assert_eq!(monitor.status(), Some(0));
}

#[test]
fn a_container_that_outlives_its_timeout_is_killed_and_its_status_is_minus_one() {
    let fx = Fixture::new("timeout", RUNTIME_SCRIPT);
    let args = fx.arguments(&[
        "--timeout",
        "1",
        "-l",
        "none",
        "--exit-dir",
        &fx.path("exits"),
        "--conmon-pidfile",
        &fx.path("conmon-pid"),
    ]);
    let mut monitor = fx.start(&args, "sleep 60");
    monitor.signal_start();
    assert!(monitor.sync_line().starts_with("{\"data\": "));
    wait_until("the exit file", || contents(&fx.path("exits/ctr1")) == "-1");
    assert_eq!(monitor.status(), Some(0));
}

#[test]
fn a_restored_container_s_exit_reaches_the_monitor_as_a_created_one_s_does() {
    let fx = Fixture::new("restored", RUNTIME_SCRIPT);
    let (marker, checkpoint) = (fx.path("ran"), fx.path("checkpoint"));
    // Podman restores with the runtime holding the container until it has
    // set up the network (`--frozen`), then lets it run.
    let args = fx.arguments(&[
        "-n",
        "name",
        "--persist-dir",
        &fx.path("persist"),
        "--exit-dir",
        &fx.path("exits"),
        "-l",
        "none",
        "--conmon-pidfile",
        &fx.path("conmon-pid"),
        "--restore",
        &checkpoint,
        "--runtime-opt",
        "--tcp-established",
        "--runtime-opt",
        "--frozen",
        "--exit-command",
        "/bin/sh",
        "--exit-command-arg",
        "-c",
        "--exit-command-arg",
        &format!("echo ran > {marker}"),
    ]);
    let mut monitor = fx.start(&args, "sleep 0.3; exit 9");
    monitor.signal_start();
    let line = monitor.sync_line();
    let pid: i32 = line
        .strip_prefix("{\"data\": ")
        .and_then(|rest| rest.strip_suffix("}\n"))
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("the sync line was {line:?}"));
    assert!(pid > 1, "the restored container's pid is told, as a created one's is");
    assert_eq!(contents(&fx.path("runtime.log")), "restore ctr1\n");
    // The options come before the ID, after the command's own.
    let (bundle, pidfile) = (fx.path("bundle"), fx.path("bundle/pidfile"));
    assert_eq!(
        contents(&fx.path("runtime.log.argv")),
        format!(
            "restore --bundle {bundle} --pid-file {pidfile} --detach --image-path {checkpoint} \
             --work-path {bundle} --tcp-established --frozen ctr1\n"
        )
    );
    // The monitor reaps the pid the runtime wrote, which is the restored
    // container's process 1, and reports its status in the same files.
    wait_until("the exit files", || contents(&fx.path("exits/ctr1")) == "9");
    assert_eq!(contents(&fx.path("persist/exit")), "9");
    wait_until("the exit command", || contents(&marker) == "ran\n");
    assert_eq!(monitor.status(), Some(0));
}
