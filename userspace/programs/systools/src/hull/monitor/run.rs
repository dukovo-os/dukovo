// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The monitor from its start to its end, in the order conmon does it:
//!
//! 1. The command line is read and the runtime's path checked.
//! 2. Unless `--sync` was given, the monitor forks and the parent writes
//!    `--conmon-pidfile` and ends, so that Podman, which waits for its
//!    child, goes on. The child leads a session of its own.
//! 3. It claims the pipes Podman made (`_OCI_SYNCPIPE`, `_OCI_STARTPIPE`
//!    and, for an exec with attach, `_OCI_ATTACHPIPE`), becomes the
//!    subreaper of its descendants and waits for Podman's byte on the start
//!    pipe.
//! 4. It opens the log, makes the attach socket, the `ctl` fifo and, for a
//!    container with a terminal, the console socket.
//! 5. It runs the runtime ([`super::runtime::command`]), reads the pid file
//!    it wrote, takes the terminal from the console socket and tells Podman
//!    the container's pid on the sync pipe.
//! 6. [`super::session`] carries the container's output and input, and
//!    runs its health checks when their timer says, until its process ends.
//! 7. It writes the oom files if the container ran out of memory and the
//!    exit files, reports an exec session's exit code on the sync pipe and
//!    runs the exit command. Whatever fails once the container's pid is
//!    told, these are done: Podman waits for them.
//!
//! A failure before the pid is told goes down the sync pipe as `-1` and a
//! message, which Podman shows as the runtime's error. After it there is no
//! one to tell, and the monitor says what failed on its standard error.
//!
//! Where to look when a container does not start: that message, then the
//! runtime's own log (`--runtime-arg --log`), then the monitor's standard
//! error. The boot test is the `containers-monitor` case; the host test of
//! this module runs the monitor as a process against a runtime made of a
//! shell script.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sysapi::Pid;
use sysapi::fd::{self, Standard};
use sysapi::process::{self, Fork};

use super::Stream;
use super::args::{ArgsError, Invocation, Options, parse};
use super::console::ConsoleSocket;
use super::exit::{self, KillTarget};
use super::finish;
use super::health::HealthTimer;
use super::logfile::FileLog;
use super::logs::K8sLog;
use super::serve::{AttachServer, ControlFifo};
use super::session::{Ended, HangUp, Input, Output, Session, watch_signals};
use super::sync::{self, RUNTIME_ERROR_MAX, pipe_fd_from_env};
use super::{error, say, warn};
use crate::args::Args;
use crate::hull::config::Process;
use crate::hull::exec;
use crate::hull::state::{self, Container};
use crate::hull::stats;
use crate::util::Fail;

/// How long a container the monitor has killed is waited for.
const KILL_WAIT: Duration = Duration::from_secs(5);

/// The pipes Podman gave the monitor, claimed from the environment.
struct Pipes {
    sync: Option<File>,
    start: Option<File>,
    attach: Option<File>,
    /// `_OCI_STARTPIPE` as a number: what [`sync::start_pipe`] decides on.
    start_number: Option<i32>,
}

/// The `hull-monitor` program: `main` of the tool table.
///
/// # Errors
///
/// None: what failed is said on standard error, in conmon's words, and
/// the status is the exit status.
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let argv: Vec<String> =
        args.rest().iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
    let working_folder = std::env::current_dir().unwrap_or_default();
    match parse(&argv, &working_folder.to_string_lossy()) {
        Err(failure) => {
            say(&failure.to_string());
            Ok(1)
        }
        Ok(Invocation::Version(text) | Invocation::Help(text)) => {
            print!("{text}");
            Ok(0)
        }
        Ok(Invocation::Run(options)) => Ok(run(&options)),
    }
}

/// Runs the monitor for `options` and returns its exit status. A monitor
/// that forked into the background ends in the child, here, with `_exit`.
pub fn run(options: &Options) -> i32 {
    for line in &options.warnings {
        say(line);
    }
    if let Err(failure) = sysapi::fs::check_access(Path::new(&options.runtime), libc::X_OK) {
        let reason = failure.to_string();
        let reason = reason.split(" (os error").next().unwrap_or_default();
        say(&ArgsError::runtime_path_invalid(&options.runtime, reason).to_string());
        return 1;
    }
    let numbers = match pipe_numbers(options) {
        Ok(numbers) => numbers,
        Err(line) => {
            say(&line);
            return 1;
        }
    };
    if options.sync {
        write_conmon_pidfile(options, std::process::id());
        return supervise(options, numbers);
    }
    match process::fork() {
        Ok(Fork::Parent(child)) => {
            write_conmon_pidfile(options, u32::try_from(child).unwrap_or_default());
            0
        }
        Ok(Fork::Child) => {
            if let Err(failure) = process::new_session() {
                warn(&format!("Failed to create a new session: {failure}"));
            }
            // With the `passthrough` log driver the streams are the
            // container's, as conmon keeps them then: Podman hands over its
            // own and waits for none of them to end.
            if !options.log.passthrough
                && let Err(failure) = detach_streams()
            {
                warn(&format!("Failed to let go of the standard streams: {failure}"));
            }
            let status = supervise(options, numbers);
            let _ = io::stderr().flush();
            process::exit_now(status)
        }
        Err(failure) => {
            error(&format!("Failed to fork the monitor: {failure}"));
            1
        }
    }
}

/// Points the monitor's standard streams at the null device, as conmon's
/// child does, and sends what it says to the system log from then on.
/// Podman reads a monitor's standard error into memory for a container
/// with a terminal and waits for its end; the monitor that forked into the
/// background, holding it as long as the container runs, would keep
/// Podman from ever starting the container. Podman learns of a failure
/// from the sync pipe and of the end from the exit file.
fn detach_streams() -> io::Result<()> {
    let null = std::fs::OpenOptions::new().read(true).write(true).open("/dev/null")?;
    for which in [Standard::Input, Standard::Output, Standard::Error] {
        fd::redirect(which, &null)?;
    }
    super::DETACHED.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

/// The numbers of the pipes in the environment: sync, start and attach (the
/// last only for an exec with attach, as conmon reads it).
fn pipe_numbers(options: &Options) -> Result<[Option<i32>; 3], String> {
    let read = |name: &str| pipe_fd_from_env(name, std::env::var(name).ok().as_deref());
    let attach = if options.exec_attach { read("_OCI_ATTACHPIPE")? } else { None };
    Ok([read("_OCI_SYNCPIPE")?, read("_OCI_STARTPIPE")?, attach])
}

fn write_conmon_pidfile(options: &Options, pid: u32) {
    let Some(path) = options.conmon_pidfile.as_deref().filter(|path| !path.is_empty()) else {
        return;
    };
    let file = exit::ExitFile { path: path.to_owned(), contents: pid.to_string() };
    if let Err(failure) = finish::write_whole(&file) {
        error(&format!("Failed to write the conmon pid to {path}: {failure}"));
    }
}

fn claim(number: Option<i32>, name: &str) -> Result<Option<File>, String> {
    let Some(number) = number.filter(|&number| number > 2) else { return Ok(None) };
    fd::handed_down(number)
        .map(|owned| Some(File::from(owned)))
        .map_err(|failure| format!("Failed to take {name}, descriptor {number}: {failure}"))
}

/// The monitor's life after it has forked: everything from the start pipe
/// to the exit command. Its result is the exit status.
fn supervise(options: &Options, numbers: [Option<i32>; 3]) -> i32 {
    let claimed = claim(numbers[0], "_OCI_SYNCPIPE").and_then(|sync| {
        Ok(Pipes {
            sync,
            start: claim(numbers[1], "_OCI_STARTPIPE")?,
            attach: claim(numbers[2], "_OCI_ATTACHPIPE")?,
            start_number: numbers[1],
        })
    });
    let mut pipes = match claimed {
        Ok(pipes) => pipes,
        Err(message) => {
            error(&message);
            return 1;
        }
    };
    match life(options, &mut pipes) {
        Ok(status) => status,
        Err(message) => {
            // Podman shows this as the runtime's error. After the pid has
            // gone the pipe is closed, and the line below is all there is.
            error(&String::from_utf8_lossy(&message));
            let line = sync::create_failure(options, &message);
            if let Some(pipe) = &mut pipes.sync {
                let _ = pipe.write_all(&line);
            }
            1
        }
    }
}

fn text_failure(what: &str, failure: impl std::fmt::Display) -> Vec<u8> {
    format!("{what}: {failure}").into_bytes()
}

/// Everything from the start pipe's byte to the exit command. An `Err` is
/// the message for the sync pipe, as bytes since a runtime's error need not
/// be text.
fn life(options: &Options, pipes: &mut Pipes) -> Result<i32, Vec<u8>> {
    let wake =
        watch_signals().map_err(|failure| text_failure("Failed to watch signals", failure))?;
    if let Err(failure) = process::become_subreaper() {
        warn(&format!("Failed to become the subreaper: {failure}"));
    }
    let plan = sync::start_pipe(pipes.start_number, options.exec_attach);
    if plan.wait {
        wait_for_start(&mut pipes.start)?;
        if plan.close_after_wait {
            pipes.start = None;
        }
    }
    let log = open_log(options)?;
    let hang_up = if hangs_up(options) { HangUp::WhenLeft } else { HangUp::Never };
    let attached = !options.log.passthrough && (!options.exec || options.exec_attach);
    let mut server = if attached {
        AttachServer::create(options)
            .map_err(|failure| text_failure("Failed to set up the attach socket", failure))?
    } else {
        None
    };
    // conmon makes the ctl fifo with the attach socket. A container whose
    // health checks the monitor runs has one even when its log passes
    // through, as Podman sets their timer through it.
    let runs_health_checks = !options.exec && options.healthcheck_command.is_some();
    let control = if server.is_some() || runs_health_checks {
        Some(
            ControlFifo::create(options)
                .map_err(|failure| text_failure("Failed to set up the ctl fifo", failure))?,
        )
    } else {
        None
    };
    let console = if options.terminal && !options.log.passthrough {
        Some(
            ConsoleSocket::create(std::env::temp_dir())
                .map_err(|failure| text_failure("Failed to create the console socket", failure))?,
        )
    } else {
        None
    };
    if let Some(attach) = &mut pipes.attach {
        // Podman attaches once it reads this, and starts an exec by writing
        // to the start pipe again.
        let _ = attach.write_all(&sync::report(options, 0, None));
    }
    pipes.attach = None;
    if plan.runtime_waits {
        wait_for_start(&mut pipes.start)?;
        pipes.start = None;
    }
    // A client that attached before the runtime runs gets its output from
    // the first byte, as Podman attaches and only then lets an exec run:
    // the loop below might see a quick process end before it took the
    // client, which would then be refused as the socket closed.
    if let Some(server) = &mut server
        && let Err(failure) = server.accept_waiting()
    {
        warn(&format!("Failed to accept client connection: {failure}"));
    }
    let stdio = RuntimeStdio::new(options)?;
    let argv = super::runtime::command(options, console.as_ref().map(ConsoleSocket::path));
    let stdio = start_runtime(options, &argv, stdio)?;
    let container = read_pid(&options.container_pidfile)?;
    let (outputs, input) = connect_streams(options, stdio, console.as_ref())?;
    if let Some(line) = sync::pid_report(options, container) {
        report(&mut pipes.sync, &line);
    }
    if !options.exec {
        pipes.sync = None;
    }
    let mut session = Session {
        options,
        log,
        outputs,
        input,
        server,
        control,
        health: HealthTimer::default(),
        wake,
        container,
        deadline: exit::timeout_seconds(options)
            .map(|seconds| Instant::now() + Duration::from_secs(u64::from(seconds))),
        hang_up,
    };
    let status = end(options, &mut session);
    // The sockets go before the exit command, which may remove the bundle.
    drop(session);
    drop(console);
    if options.exec {
        report(&mut pipes.sync, &status.report);
    }
    if let Err(failure) = finish::run_exit_command(options) {
        error(&format!("Failed to run the exit command: {failure}"));
    }
    Ok(status.code)
}

/// Whether the session's terminal is hung up when its last client goes: an
/// exec on a terminal whose process spec has the mark `exec::HANGS_UP`. A
/// spec that does not read is the runtime's to refuse.
fn hangs_up(options: &Options) -> bool {
    options.exec
        && options.terminal
        && std::fs::read(&options.exec_process_spec).is_ok_and(|text| marked(&text))
}

/// Whether the process spec `text` has the mark.
fn marked(text: &[u8]) -> bool {
    serde_json::from_slice::<Process>(text).is_ok_and(|process| exec::hangs_up(&process.env))
}

fn report(pipe: &mut Option<File>, line: &[u8]) {
    if let Some(pipe) = pipe
        && let Err(failure) = pipe.write_all(line)
        // Podman ends with the terminal an exec session is hung up with.
        && failure.kind() != io::ErrorKind::BrokenPipe
    {
        warn(&format!("Failed to write to the sync pipe: {failure}"));
    }
}

/// Reads Podman's byte from the start pipe.
fn wait_for_start(pipe: &mut Option<File>) -> Result<(), Vec<u8>> {
    let Some(pipe) = pipe else { return Ok(()) };
    let mut byte = [0u8; 1];
    loop {
        match pipe.read(&mut byte) {
            Ok(_) => return Ok(()),
            Err(failure) if failure.kind() == io::ErrorKind::Interrupted => {}
            Err(failure) => return Err(text_failure("Failed to read the start pipe", failure)),
        }
    }
}

fn open_log(options: &Options) -> Result<Option<K8sLog<FileLog>>, Vec<u8>> {
    let Some(path) = &options.log.k8s_file else { return Ok(None) };
    let (file, size) = FileLog::open(Path::new(path))
        .map_err(|failure| text_failure(&format!("Failed to open the log file {path}"), failure))?;
    Ok(Some(K8sLog::new(file, size, options)))
}

/// What the runtime is given as its standard streams, and the monitor's
/// ends of them.
struct RuntimeStdio {
    stdin: Stdio,
    stdout: Stdio,
    stderr: Stdio,
    /// The container's input, when it has pipes and `-i`.
    input: Option<OwnedFd>,
    /// The container's output, when it has pipes.
    outputs: Vec<(OwnedFd, Stream)>,
    /// What the runtime says on its standard error while it creates the
    /// container; with a terminal, that is all there is of it.
    errors: Option<OwnedFd>,
}

impl RuntimeStdio {
    /// A container's standard streams are the runtime's own, as the runtime
    /// gives them on to it: pipes the monitor reads, or the monitor's own
    /// with the `passthrough` log driver. With a terminal the container
    /// has its pseudo-terminal, and the runtime's streams are only for its
    /// complaints.
    fn new(options: &Options) -> Result<Self, Vec<u8>> {
        let pipe = || fd::pipe().map_err(|failure| text_failure("Failed to make a pipe", failure));
        if options.log.passthrough {
            return Ok(RuntimeStdio {
                stdin: Stdio::inherit(),
                stdout: Stdio::inherit(),
                stderr: Stdio::inherit(),
                input: None,
                outputs: Vec::new(),
                errors: None,
            });
        }
        let (error_read, error_write) = pipe()?;
        if options.terminal {
            return Ok(RuntimeStdio {
                stdin: Stdio::null(),
                stdout: Stdio::null(),
                stderr: error_write.into(),
                input: None,
                outputs: Vec::new(),
                errors: Some(error_read),
            });
        }
        let (output_read, output_write) = pipe()?;
        let (stdin, input) = if options.stdin {
            let (input_read, input_write) = pipe()?;
            (Stdio::from(input_read), Some(input_write))
        } else {
            (Stdio::null(), None)
        };
        let error_for_loop = error_read
            .try_clone()
            .map_err(|failure| text_failure("Failed to make a pipe", failure))?;
        Ok(RuntimeStdio {
            stdin,
            stdout: output_write.into(),
            stderr: error_write.into(),
            input,
            outputs: vec![(output_read, Stream::Stdout), (error_for_loop, Stream::Stderr)],
            errors: Some(error_read),
        })
    }
}

/// Runs the runtime and waits for it. A runtime that fails gives its
/// standard error as the message.
fn start_runtime(
    options: &Options,
    argv: &[String],
    mut stdio: RuntimeStdio,
) -> Result<RuntimeStdio, Vec<u8>> {
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .env_remove("_OCI_SYNCPIPE")
        .env_remove("_OCI_STARTPIPE")
        .env_remove("_OCI_ATTACHPIPE")
        .stdin(std::mem::replace(&mut stdio.stdin, Stdio::null()))
        .stdout(std::mem::replace(&mut stdio.stdout, Stdio::null()))
        .stderr(std::mem::replace(&mut stdio.stderr, Stdio::null()));
    let started = command.spawn();
    // The command holds the ends the runtime was given; with them still
    // open here, the monitor would never see the end of the output.
    drop(command);
    let mut child = started.map_err(|failure| {
        text_failure(&format!("Failed to execute the runtime {}", options.runtime), failure)
    })?;
    let status =
        child.wait().map_err(|failure| text_failure("Failed to wait for the runtime", failure))?;
    if status.success() {
        return Ok(stdio);
    }
    let said = stdio.errors.as_ref().map_or_default(read_what_is_there);
    if said.is_empty() {
        let code = status.code().map_or_else(|| String::from("killed"), |code| code.to_string());
        return Err(format!("Failed to create container: exit status {code}").into_bytes());
    }
    Err(said)
}

/// What a pipe holds now, up to [`RUNTIME_ERROR_MAX`] bytes.
fn read_what_is_there(pipe: &OwnedFd) -> Vec<u8> {
    let mut said = Vec::new();
    if fd::set_nonblocking(pipe, true).is_err() {
        return said;
    }
    let mut buffer = [0u8; 1024];
    while said.len() < RUNTIME_ERROR_MAX {
        match fd::read(pipe, &mut buffer) {
            Ok(read) if read > 0 => said.extend_from_slice(&buffer[..read]),
            _ => break,
        }
    }
    said.truncate(RUNTIME_ERROR_MAX);
    said
}

fn read_pid(path: &str) -> Result<Pid, Vec<u8>> {
    let text = std::fs::read_to_string(path)
        .map_err(|failure| text_failure(&format!("Failed to read the pid file {path}"), failure))?;
    text.trim()
        .parse::<Pid>()
        .ok()
        .filter(|&pid| pid > 0)
        .ok_or_else(|| format!("The pid file {path} holds no process number").into_bytes())
}

/// The container's outputs and input, from its pipes or, with a terminal,
/// the master the runtime sent to the console socket.
fn connect_streams(
    options: &Options,
    stdio: RuntimeStdio,
    console: Option<&ConsoleSocket>,
) -> Result<(Vec<Output>, Input), Vec<u8>> {
    let made =
        |failure: io::Error| text_failure("Failed to set up the container's streams", failure);
    if let Some(console) = console {
        let master = console
            .receive_terminal()
            .map_err(|failure| text_failure("Failed to receive the terminal", failure))?;
        let input = master.try_clone().map_err(made)?;
        let outputs = vec![Output::new(master, Stream::Stdout).map_err(made)?];
        return Ok((outputs, Input::new(Some(input)).map_err(made)?));
    }
    let mut outputs = Vec::new();
    for (descriptor, stream) in stdio.outputs {
        outputs.push(Output::new(descriptor, stream).map_err(made)?);
    }
    // A container that has input but no `-i` keeps no pipe.
    let input = if options.stdin { stdio.input } else { None };
    Ok((outputs, Input::new(input).map_err(made)?))
}

/// What the end of the container comes to.
struct Ending {
    code: i32,
    /// The line an exec session's sync pipe gets.
    report: Vec<u8>,
}

/// Runs the session to its end and does what the end asks: the kill for a
/// timeout, the last of the output, the oom files and the exit files.
fn end(options: &Options, session: &mut Session<'_>) -> Ending {
    let container = session.container;
    let (timed_out, wait_status, alive) = match session.run() {
        Ok(Ended::Exited(status)) => (false, status, 0),
        Ok(Ended::TimedOut) => (true, 0, container),
        // A monitor that can no longer watch its container ends it, so
        // that its end is still recorded.
        Err(failure) => {
            error(&format!("The monitor's loop failed, so the container is killed: {failure}"));
            kill(container);
            (false, wait_for(container), 0)
        }
    };
    let ending = exit::ending(timed_out, alive, wait_status);
    if ending.kill {
        kill(container);
    }
    if ending.drain_output {
        session.drain();
    }
    if !options.exec && ran_out_of_memory(options, ending.status) {
        finish::create_oom_files(options);
    }
    if let Err(failure) = finish::write_exit_files(options, ending.status) {
        error(&failure.to_string());
    }
    Ending {
        code: if options.exec { u8::try_from(ending.status).map_or(1, i32::from) } else { 0 },
        report: sync::exec_exit_report(options, ending.status, ending.message),
    }
}

/// Sends SIGKILL to the container's process group, or to the process alone.
fn kill(container: Pid) {
    // A container in the monitor's own group would take the monitor with
    // it, and the exit files with it.
    let group = process::group_of(container)
        .ok()
        .filter(|&group| group != process::process_group())
        .unwrap_or(0);
    let (target, signal_to) = match exit::kill_target(container, group) {
        KillTarget::Group(group) => (-group, group),
        KillTarget::Process(pid) => (pid, pid),
    };
    if let Err(failure) = process::kill(target, libc::SIGKILL) {
        warn(&format!("Failed to kill process {signal_to}: {failure}"));
    }
}

/// The wait status of the container, which has been sent SIGKILL, or one
/// that says nothing if it does not end.
fn wait_for(container: Pid) -> i32 {
    let until = Instant::now() + KILL_WAIT;
    while Instant::now() < until {
        match process::reap() {
            Some((pid, status)) if pid == container => return status.into_raw(),
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    -1
}

/// Whether the keeper says memory ran short for the container, which Hull
/// keeps in its state folder ([`stats::MEMORY_END`]). Another runtime
/// leaves no such file.
fn ran_out_of_memory(options: &Options, status: i32) -> bool {
    let Ok(container) = Container::new(&state_root(&options.runtime_args), &options.cid) else {
        return false;
    };
    std::fs::read_to_string(container.dir().join(stats::MEMORY_END))
        .is_ok_and(|end| stats::ran_out_of_memory(&end, status))
}

/// The folder of the runtime's state folders: what its arguments give as
/// `--root`, or Hull's own default.
fn state_root(runtime_args: &[String]) -> PathBuf {
    let mut args = runtime_args.iter();
    while let Some(arg) = args.next() {
        if arg == "--root" {
            if let Some(root) = args.next() {
                return root.into();
            }
        } else if let Some(root) = arg.strip_prefix("--root=") {
            return root.into();
        }
    }
    state::default_root(sysapi::process::uid())
}
