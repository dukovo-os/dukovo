// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The monitor's main loop: it carries the container's output to the log
//! and to the clients attached, their input and the `ctl` fifo's messages
//! to the container, starts the container's health checks when their timer
//! says ([`super::health`]), and watches for the container's end and the
//! timeout, until the container's process has ended.
//!
//! One thread waits in `poll` for all of it, as conmon's main loop does.
//! SIGCHLD, SIGTERM and SIGINT wake it through a pipe ([`watch_signals`]),
//! so that no signal handler does more than write a byte. A SIGTERM or a
//! SIGINT is passed on to the container's process, which is what ends the
//! loop; the monitor itself does not stop first, so that its exit files
//! say how the container ended.
//!
//! An exec session on a terminal goes on without its clients, as conmon's
//! does, unless its process has Hull's mark (`exec::HANGS_UP`): then the
//! monitor hangs the terminal up once the last client has gone
//! ([`HangUp`]).
//!
//! Where to look when a container's output goes missing: the monitor's own
//! standard error says `failed to flush buffer to log` for a log it cannot
//! write, and an output that ends early shows as the last record on the
//! attach socket.

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Caught};
use sysapi::terminal::{self, WindowSize};
use sysapi::{Pid, fd, process, time};

use super::Stream;
use super::args::Options;
use super::attach::{CtlMessage, STDIO_READ_SIZE, client_end_closes_stdin};
use super::health::HealthTimer;
use super::logfile::FileLog;
use super::logs::{K8sLog, Timestamp};
use super::serve::{AttachServer, ClientRead, ControlFifo};
use super::warn;

/// How long a terminal that nothing holds open is left before it is read
/// again.
const UNOPENED_REST: Duration = Duration::from_millis(100);
/// The most read from an output once the container has ended, which is at
/// least what a pipe holds, and for how long: a process the container
/// left behind may write for as long as it is read.
const DRAIN_BYTES: usize = 1 << 20;
const DRAIN_TIME: Duration = Duration::from_secs(1);
/// How much input waits for the container before the monitor stops reading
/// the clients, so that a container that does not read cannot make the
/// monitor's memory grow.
const INPUT_PENDING_MAX: usize = 1 << 20;
/// How long a process whose terminal was hung up may take to end before it
/// is killed: a shell that waits for a command which ignores SIGHUP would
/// stay for as long as the container.
const HANG_UP_TIME: Duration = Duration::from_secs(5);

static CHILD_ENDED: Caught = Caught::new();
static TERMINATED: Caught = Caught::new();
static INTERRUPTED: Caught = Caught::new();

/// Has SIGCHLD, SIGTERM and SIGINT write their number to a pipe, and
/// returns the pipe's read end for the loop to wait on. SIGPIPE is ignored,
/// so that a client that has gone fails a write and does not end the
/// monitor.
///
/// # Errors
///
/// What making the pipe or installing a handler fails with.
pub fn watch_signals() -> io::Result<OwnedFd> {
    signal::ignore(libc::SIGPIPE)?;
    let (read, write) = fd::pipe()?;
    fd::set_nonblocking(&read, true)?;
    fd::set_nonblocking(&write, true)?;
    let signals =
        [(libc::SIGCHLD, &CHILD_ENDED), (libc::SIGTERM, &TERMINATED), (libc::SIGINT, &INTERRUPTED)];
    for (number, caught) in signals {
        caught.wake_through(write.try_clone()?)?;
        signal::catch(number, caught, libc::SA_RESTART | libc::SA_NOCLDSTOP)?;
    }
    Ok(read)
}

/// One of the container's output streams.
pub struct Output {
    /// The pipe's read end, or the terminal's master.
    pub fd: OwnedFd,
    /// What the records of this stream are called.
    pub stream: Stream,
    open: bool,
    /// When a terminal with no one to write to it is read again.
    resting_until: Option<Instant>,
}

impl Output {
    /// An output the loop reads. The descriptor does not wait, so that a
    /// last read after the container's end cannot hang on a process that
    /// still holds the pipe.
    ///
    /// # Errors
    ///
    /// What making the descriptor not wait fails with.
    pub fn new(fd: OwnedFd, stream: Stream) -> io::Result<Self> {
        fd::set_nonblocking(&fd, true)?;
        Ok(Output { fd, stream, open: true, resting_until: None })
    }
}

/// The container's input: the pipe's write end, or the terminal's master,
/// and what has not gone into it yet.
#[derive(Default)]
pub struct Input {
    fd: Option<OwnedFd>,
    pending: Vec<u8>,
}

impl Input {
    /// Input that goes to `fd`, which does not wait. `None` is a container
    /// that has no input.
    ///
    /// # Errors
    ///
    /// What making the descriptor not wait fails with.
    pub fn new(fd: Option<OwnedFd>) -> io::Result<Self> {
        if let Some(fd) = &fd {
            fd::set_nonblocking(fd, true)?;
        }
        Ok(Input { fd, pending: Vec::new() })
    }

    fn close(&mut self) {
        self.fd = None;
        self.pending.clear();
    }

    /// Writes what the descriptor takes now and keeps the rest. A descriptor
    /// that fails is closed: the container has stopped reading.
    fn flush(&mut self) {
        let Some(descriptor) = &self.fd else {
            self.pending.clear();
            return;
        };
        while !self.pending.is_empty() {
            match fd::write(descriptor, &self.pending) {
                Ok(written) => {
                    self.pending.drain(..written);
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    self.close();
                    return;
                }
            }
        }
    }
}

/// How the loop ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// The container's process ended, with this wait status.
    Exited(i32),
    /// The timeout passed first.
    TimedOut,
}

/// What becomes of an exec session's terminal when its last client goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HangUp {
    /// Nothing, as conmon has it: the process keeps its terminal.
    Never,
    /// It is hung up then.
    WhenLeft,
    /// It was, and the process is killed at this time.
    KillAt(Instant),
    /// It was, and the process was sent SIGKILL.
    Killed,
}

enum Slot {
    Wake,
    Output(usize),
    Listener,
    Client(usize),
    /// A client that is waited on for its end alone.
    ClientEnd(usize),
    Ctl,
    Input,
}

/// Everything the loop carries.
pub struct Session<'a> {
    /// What the command line asked for.
    pub options: &'a Options,
    /// The `k8s-file` log, when `-l` named one.
    pub log: Option<K8sLog<FileLog>>,
    /// The streams the container writes.
    pub outputs: Vec<Output>,
    /// The container's input.
    pub input: Input,
    /// The attach socket, when there is one.
    pub server: Option<AttachServer>,
    /// The `ctl` fifo, when there is one.
    pub control: Option<ControlFifo>,
    /// When the container's health checks run.
    pub health: HealthTimer,
    /// The read end of the signals' pipe ([`watch_signals`]).
    pub wake: OwnedFd,
    /// The container's process, which the loop waits for.
    pub container: Pid,
    /// When the timeout passes.
    pub deadline: Option<Instant>,
    /// What the last client's end does.
    pub hang_up: HangUp,
}

impl Session<'_> {
    /// Runs until the container's process has ended or the timeout has
    /// passed.
    ///
    /// # Errors
    ///
    /// A failure of `poll`.
    pub fn run(&mut self) -> io::Result<Ended> {
        loop {
            if let Some(status) = self.reap() {
                return Ok(Ended::Exited(status));
            }
            if self.deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(Ended::TimedOut);
            }
            self.check_health();
            self.check_hang_up();
            for (slot, events) in self.wait()? {
                self.handle(&slot, events);
            }
        }
    }

    /// Takes every child that has ended out of the process table, those of
    /// the container's own descendants that the monitor adopted included,
    /// and gives the container's wait status if it is among them.
    fn reap(&mut self) -> Option<i32> {
        let mut ended = None;
        while let Some((pid, status)) = process::reap() {
            if pid == self.container {
                ended = Some(status.into_raw());
            }
            self.health.ended(pid, Instant::now());
        }
        ended
    }

    /// Starts the health check command the command line names when its
    /// timer says. Its output goes nowhere: Podman keeps each check's
    /// result in the container's health log.
    fn check_health(&mut self) {
        let now = Instant::now();
        let Some(program) = &self.options.healthcheck_command else { return };
        if !self.health.due(now) {
            return;
        }
        let started = Command::new(program)
            .args(&self.options.healthcheck_command_args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        // The loop reaps the check's process with the others, so the child
        // handle is let go without a wait.
        match started.map(|child| Pid::try_from(child.id())) {
            Ok(Ok(pid)) => self.health.started(pid),
            Ok(Err(_)) => self.health.not_started(now),
            Err(error) => {
                warn(&format!("Failed to start the health check {program}: {error}"));
                self.health.not_started(now);
            }
        }
    }

    /// Hangs the terminal up once its last client has gone, and kills the
    /// process if it stays past [`HANG_UP_TIME`]. The session ends with
    /// the process, as any does, so that its exit code is the process's.
    fn check_hang_up(&mut self) {
        match self.hang_up {
            HangUp::WhenLeft if self.server.as_ref().is_some_and(AttachServer::deserted) => {
                // The two are the terminal's only main sides, so a read of
                // the process's ends now.
                self.input.close();
                self.outputs.clear();
                let _ = process::kill(self.container, libc::SIGHUP);
                self.hang_up = HangUp::KillAt(Instant::now() + HANG_UP_TIME);
            }
            HangUp::KillAt(time) if Instant::now() >= time => {
                let _ = process::kill(self.container, libc::SIGKILL);
                self.hang_up = HangUp::Killed;
            }
            _ => {}
        }
    }

    fn wait(&self) -> io::Result<Vec<(Slot, i16)>> {
        let mut slots = vec![Slot::Wake];
        let mut fds = vec![PollFd::new(self.wake.as_fd(), libc::POLLIN)];
        let now = Instant::now();
        let read =
            |output: &Output| output.open && output.resting_until.is_none_or(|until| until <= now);
        for (index, output) in self.outputs.iter().enumerate().filter(|(_, output)| read(output)) {
            slots.push(Slot::Output(index));
            fds.push(PollFd::new(output.fd.as_fd(), libc::POLLIN));
        }
        if let Some(control) = &self.control {
            slots.push(Slot::Ctl);
            fds.push(PollFd::new(control.fd(), libc::POLLIN));
        }
        if let Some(server) = &self.server {
            if server.rest().is_none() {
                slots.push(Slot::Listener);
                fds.push(PollFd::new(server.listener(), libc::POLLIN));
            }
            let room = self.input.pending.len() < INPUT_PENDING_MAX;
            for (index, client, reading) in server.clients() {
                if reading && room {
                    slots.push(Slot::Client(index));
                    fds.push(PollFd::new(client, libc::POLLIN));
                } else if !reading || self.hang_up == HangUp::WhenLeft {
                    // poll tells a hang-up whatever it is asked for, and
                    // a client that is read no more goes unnoticed until
                    // the container writes, which it may never do.
                    slots.push(Slot::ClientEnd(index));
                    fds.push(PollFd::new(client, 0));
                }
            }
        }
        if let (Some(input), false) = (&self.input.fd, self.input.pending.is_empty()) {
            slots.push(Slot::Input);
            fds.push(PollFd::new(input.as_fd(), libc::POLLOUT));
        }
        match poll::poll(&mut fds, self.next_wakeup()) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(Vec::new()),
            Err(error) => return Err(error),
        }
        let mut ready: Vec<(Slot, i16)> = slots
            .into_iter()
            .zip(fds.iter().map(PollFd::revents))
            .filter(|(_, events)| *events != 0)
            .collect();
        // A client that is dropped moves those after it up a number, so
        // the clients are handled from the last.
        ready.reverse();
        Ok(ready)
    }

    fn next_wakeup(&self) -> Option<Duration> {
        let now = Instant::now();
        let until_deadline = self.deadline.map(|deadline| deadline.saturating_duration_since(now));
        let until_read = self
            .outputs
            .iter()
            .filter(|output| output.open)
            .filter_map(|output| output.resting_until)
            .filter(|until| *until > now)
            .map(|until| until - now)
            .min();
        let until_accept = self.server.as_ref().and_then(AttachServer::rest);
        let until_check = self
            .options
            .healthcheck_command
            .as_ref()
            .and(self.health.next())
            .map(|due| due.saturating_duration_since(now));
        let until_kill = match self.hang_up {
            HangUp::KillAt(time) => Some(time.saturating_duration_since(now)),
            _ => None,
        };
        [until_deadline, until_read, until_accept, until_check, until_kill]
            .into_iter()
            .flatten()
            .min()
    }

    fn handle(&mut self, slot: &Slot, events: i16) {
        match slot {
            Slot::Wake => self.forward_signals(),
            Slot::Output(index) => {
                self.read_output(*index);
            }
            Slot::Listener => {
                if let Some(server) = &mut self.server
                    && let Err(error) = server.accept_waiting()
                {
                    warn(&format!("Failed to accept client connection: {error}"));
                }
            }
            Slot::Client(index) => self.read_client(*index),
            Slot::ClientEnd(index) => {
                if let Some(server) = &mut self.server {
                    server.drop_client(*index);
                }
            }
            Slot::Ctl => self.read_ctl(),
            Slot::Input => {
                if events & (libc::POLLOUT | libc::POLLERR | libc::POLLHUP) != 0 {
                    self.input.flush();
                }
            }
        }
    }

    /// Passes SIGTERM and SIGINT on to the container; SIGCHLD only woke
    /// the loop.
    fn forward_signals(&mut self) {
        let mut numbers = [0u8; 64];
        while let Ok(read) = fd::read(&self.wake, &mut numbers) {
            if read == 0 {
                break;
            }
            for &number in &numbers[..read] {
                let number = libc::c_int::from(number);
                if number == libc::SIGTERM || number == libc::SIGINT {
                    let _ = process::kill(self.container, number);
                }
            }
        }
    }

    /// Reads once from output `index`, and gives how many bytes came.
    fn read_output(&mut self, index: usize) -> usize {
        let mut buffer = [0u8; STDIO_READ_SIZE];
        let Some(output) = self.outputs.get_mut(index) else { return 0 };
        let stream = output.stream;
        match fd::read(&output.fd, &mut buffer) {
            Ok(0) => output.open = false,
            Ok(read) => {
                self.emit(stream, &buffer[..read]);
                return read;
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            // A terminal's master fails with EIO while nothing holds its
            // slave open, and reads again after the next open, which a
            // process of the container may do for as long as it lives.
            Err(error) if self.options.terminal && error.raw_os_error() == Some(libc::EIO) => {
                output.resting_until = Some(Instant::now() + UNOPENED_REST);
            }
            Err(_) => output.open = false,
        }
        0
    }

    /// Reads what is left in the outputs once the container has ended,
    /// until each is empty or has given [`DRAIN_BYTES`] or had
    /// [`DRAIN_TIME`]: a process the container left behind may still write.
    pub fn drain(&mut self) {
        // A client that connected before the container ended but that the
        // loop had not taken yet, as a container that ends at once can end
        // before the loop's first wait, gets the last of the output too.
        if let Some(server) = &mut self.server
            && let Err(error) = server.accept_waiting()
        {
            warn(&format!("Failed to accept client connection: {error}"));
        }
        for index in 0..self.outputs.len() {
            let until = Instant::now() + DRAIN_TIME;
            let mut left = DRAIN_BYTES;
            while left > 0 && Instant::now() < until && self.outputs[index].open {
                let read = self.read_output(index);
                if read == 0 {
                    break;
                }
                left = left.saturating_sub(read);
            }
        }
    }

    /// Writes `data` to the log and to the clients.
    fn emit(&mut self, stream: Stream, data: &[u8]) {
        if let Some(log) = &mut self.log {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            let seconds = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
            let offset = time::utc_offset(seconds).unwrap_or(0);
            let stamp = Timestamp::from_unix(seconds, now.subsec_nanos(), offset);
            log.write(stream, data, &stamp);
            for warning in log.take_warnings() {
                warn(&warning);
            }
        }
        if let Some(server) = &mut self.server {
            server.broadcast(stream, data);
        }
    }

    fn read_client(&mut self, index: usize) {
        let Some(server) = &mut self.server else { return };
        let mut buffer = vec![0u8; super::attach::CLIENT_READ_SIZE];
        match server.read_client(index, &mut buffer) {
            ClientRead::Bytes(read) => {
                self.input.pending.extend_from_slice(&buffer[..read]);
                self.input.flush();
            }
            ClientRead::Ended => {
                if client_end_closes_stdin(self.options) && !self.options.terminal {
                    self.input.close();
                }
            }
            ClientRead::Nothing => {}
        }
    }

    fn read_ctl(&mut self) {
        let Some(control) = &mut self.control else { return };
        for message in control.read() {
            match message {
                Ok(CtlMessage::Resize { height, width }) => self.resize(height, width),
                Ok(CtlMessage::ReopenLogs) => {
                    if let Some(log) = &mut self.log {
                        log.reopen();
                        for warning in log.take_warnings() {
                            warn(&warning);
                        }
                    }
                }
                Ok(CtlMessage::HealthTimer { every, startup }) => self.health.set(every, startup),
                Ok(CtlMessage::HealthStart) => self.health.start(Instant::now()),
                Ok(CtlMessage::HealthStop { startup }) => self.health.stop(startup),
                Err(error) => warn(&error.to_string()),
            }
        }
    }

    fn resize(&self, height: u16, width: u16) {
        let Some(terminal) = self.input.fd.as_ref().filter(|_| self.options.terminal) else {
            return;
        };
        let size = WindowSize { rows: height, cols: width, width: 0, height: 0 };
        if let Err(error) = terminal::set_window_size(terminal, size) {
            warn(&format!("Failed to set the terminal's size: {error}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_goes_into_the_pipe_and_what_does_not_fit_waits() {
        let (read, write) = fd::pipe().unwrap();
        let mut input = Input::new(Some(write)).unwrap();
        input.pending = vec![b'x'; 1 << 20];
        input.flush();
        assert!(input.fd.is_some(), "a full pipe is not a failure");
        let kept = input.pending.len();
        assert!(kept > 0 && kept < 1 << 20, "the pipe took some and kept the rest waiting");
        let mut sink = vec![0u8; 1 << 20];
        assert!(fd::read(&read, &mut sink).unwrap() > 0);
        input.flush();
        assert!(input.pending.len() < kept, "what the reader freed room for went in");
    }

    #[test]
    fn input_to_a_container_that_stopped_reading_closes_the_input() {
        let (read, write) = fd::pipe().unwrap();
        let mut input = Input::new(Some(write)).unwrap();
        drop(read);
        input.pending = b"lost".to_vec();
        input.flush();
        assert!(input.fd.is_none() && input.pending.is_empty());
    }

    /// The options of a container attached through `bundle/attach`.
    fn full_attach(bundle: &std::path::Path) -> super::super::args::Options {
        use super::super::args::{Invocation, parse};
        let path = bundle.to_string_lossy().into_owned();
        let args = ["-c", "ctr1", "-u", "uuid1", "-r", "/r", "-l", "none", "-b", &path];
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let Ok(Invocation::Run(options)) =
            parse(&[args, vec!["--full-attach".into()]].concat(), "/w")
        else {
            panic!("the options parse");
        };
        *options
    }

    /// A session of `options` whose container writes its standard output to
    /// the pipe `read` is the reading end of, and the writing end of its
    /// signals' pipe. A wait in it gives up after five seconds.
    fn attached<'a>(
        options: &'a super::super::args::Options,
        read: OwnedFd,
    ) -> (Session<'a>, OwnedFd) {
        let (wake, wake_writer) = fd::pipe().unwrap();
        let session = Session {
            options,
            log: None,
            outputs: vec![Output::new(read, Stream::Stdout).unwrap()],
            input: Input::default(),
            server: AttachServer::create(options).unwrap(),
            control: Some(ControlFifo::create(options).unwrap()),
            health: HealthTimer::default(),
            wake,
            container: 0,
            deadline: Some(Instant::now() + Duration::from_secs(5)),
            hang_up: HangUp::Never,
        };
        (session, wake_writer)
    }

    fn a_folder(name: &str) -> std::path::PathBuf {
        let bundle =
            std::env::temp_dir().join(format!("hull-session-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&bundle);
        std::fs::create_dir_all(&bundle).unwrap();
        bundle
    }

    fn a_client(bundle: &std::path::Path) -> socket2::Socket {
        use socket2::{Domain, SockAddr, Socket, Type};
        let client = Socket::new(Domain::UNIX, Type::SEQPACKET, None).unwrap();
        client.connect(&SockAddr::unix(bundle.join("attach")).unwrap()).unwrap();
        client
    }

    fn a_record(client: &socket2::Socket) -> Vec<u8> {
        use std::io::Read;
        assert!(
            poll::wait_readable(client, Duration::from_secs(5)).unwrap(),
            "the client gets the container's output"
        );
        let mut buffer = [0u8; 64];
        let got = (&*client).read(&mut buffer).unwrap();
        buffer[..got].to_vec()
    }

    #[test]
    fn a_client_not_taken_yet_when_the_container_ends_gets_the_last_output() {
        let bundle = a_folder("drain");
        let options = full_attach(&bundle);
        let (read, write) = fd::pipe().unwrap();
        let (mut session, _wake) = attached(&options, read);
        // The client connects and the container writes and ends before the
        // loop has taken the client.
        let client = a_client(&bundle);
        fd::write(&write, b"last words").unwrap();
        drop(write);
        session.drain();
        assert_eq!(a_record(&client), b"\x02last words");
        drop(session);
        std::fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn a_client_that_ends_its_input_at_once_gets_the_output_after() {
        let bundle = a_folder("no-input");
        let options = full_attach(&bundle);
        let (read, write) = fd::pipe().unwrap();
        let (mut session, _wake) = attached(&options, read);
        // `podman run` without -i attaches, shuts down its writing and
        // only then starts the container.
        let client = a_client(&bundle);
        client.shutdown(std::net::Shutdown::Write).unwrap();
        for _ in 0..2 {
            for (slot, events) in session.wait().unwrap() {
                session.handle(&slot, events);
            }
        }
        fd::write(&write, b"started").unwrap();
        for (slot, events) in session.wait().unwrap() {
            session.handle(&slot, events);
        }
        assert_eq!(a_record(&client), b"\x02started");
        drop(session);
        std::fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn a_terminal_that_was_closed_and_opened_again_is_still_read() {
        let bundle = a_folder("reopen");
        let mut options = full_attach(&bundle);
        options.terminal = true;
        let pty = terminal::open_pty(None).unwrap();
        let name = terminal::path(&pty.terminal).unwrap();
        let (mut session, _wake) = attached(&options, pty.master);
        let client = a_client(&bundle);
        fd::write(&pty.terminal, b"first").unwrap();
        drop(pty.terminal);
        let turn = |session: &mut Session<'_>| {
            for (slot, events) in session.wait().unwrap() {
                session.handle(&slot, events);
            }
        };
        // The client is taken, the text read, and the end of the slave's
        // last holder met.
        for _ in 0..4 {
            turn(&mut session);
        }
        assert_eq!(a_record(&client), b"\x02first");
        let again = std::fs::OpenOptions::new().write(true).open(name).unwrap();
        fd::write(&again, b"second").unwrap();
        for _ in 0..4 {
            turn(&mut session);
        }
        assert_eq!(a_record(&client), b"\x02second");
        drop(session);
        std::fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn the_last_read_ends_while_a_process_still_writes() {
        let bundle = a_folder("endless");
        let options = full_attach(&bundle);
        // An output that is never empty, as one a process goes on writing.
        let zeros = std::fs::File::open("/dev/zero").unwrap();
        let (mut session, _wake) = attached(&options, zeros.into());
        session.drain();
        drop(session);
        std::fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn a_client_that_ended_its_input_and_left_is_dropped_though_nothing_is_written() {
        let bundle = a_folder("left");
        let options = full_attach(&bundle);
        let (read, _write) = fd::pipe().unwrap();
        let (mut session, _wake) = attached(&options, read);
        let client = a_client(&bundle);
        client.shutdown(std::net::Shutdown::Write).unwrap();
        for _ in 0..2 {
            for (slot, events) in session.wait().unwrap() {
                session.handle(&slot, events);
            }
        }
        drop(client);
        for (slot, events) in session.wait().unwrap() {
            session.handle(&slot, events);
        }
        assert_eq!(session.server.as_ref().unwrap().clients().count(), 0);
        drop(session);
        std::fs::remove_dir_all(bundle).unwrap();
    }

    #[test]
    fn an_output_with_nothing_to_read_does_not_wait() {
        let (read, _write) = fd::pipe().unwrap();
        let output = Output::new(read, Stream::Stdout).unwrap();
        let mut buffer = [0u8; 8];
        let error = fd::read(&output.fd, &mut buffer).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        assert!(output.open);
    }
}
