// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! QMP, QEMU's control protocol: one JSON object a line, commands answered
//! in turn, with events between them.
//!
//! QEMU serves one client at a time and lets one or two more wait, so a
//! connection is made for what is asked and dropped again. Those made to a
//! QEMU that is held stay in that queue, and the next one finds it full: some
//! systems have it wait for as long as that lasts, so connecting has a limit
//! of its own ([`open`]). Who speaks to it can run programs as whoever
//! started it, and it asks for no password. So it listens on a Unix socket
//! in the machine's folder, which is its owner's alone, on Windows too: a
//! port of 127.0.0.1 would serve every account of the computer.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use app_build::{Context, Error, Result};
use serde_json::{Value, json};
use socket2::{Domain, SockAddr, Socket, Type};

/// How long QEMU may take to answer: saving or loading the memory of a
/// large machine takes a while.
const ANSWER_TIME: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 120 });
/// How long QEMU may take to have room for a connection.
const CONNECT_TIME: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// The same where only whether it listens is asked.
const LISTENS_TIME: Duration = Duration::from_secs(1);
/// The time between two tries to connect.
const CONNECT_PAUSE: Duration = Duration::from_millis(50);
/// The longest line read, well over any answer QEMU gives here.
const LINE_MAX: u64 = 1024 * 1024;
/// The most events passed over while an answer is waited for.
const EVENTS_MAX: usize = 1000;

/// A connection to QEMU's control.
#[derive(Debug)]
pub struct Qmp {
    socket: BufReader<Socket>,
}

/// Connects to the Unix socket at `path`, which the standard library cannot on
/// Windows and nowhere with a limit: within `limit`, or with an error that
/// [`is_full`] knows.
fn open(path: &Path, limit: Duration) -> io::Result<Socket> {
    let address = SockAddr::unix(path)?;
    let socket = Socket::new(Domain::UNIX, Type::STREAM, None)?;
    if cfg!(windows) {
        socket.connect_timeout(&address, limit)?;
        return Ok(socket);
    }
    // Linux says at once that the queue is full, and never when it has room
    // again, which `connect_timeout` would wait to hear.
    let began = Instant::now();
    socket.set_nonblocking(true)?;
    while let Err(why) = socket.connect(&address) {
        if !is_full(&why) || began.elapsed() >= limit {
            return Err(why);
        }
        std::thread::sleep(CONNECT_PAUSE);
    }
    socket.set_nonblocking(false)?;
    Ok(socket)
}

/// Whether [`open`] failed since what listens there takes no connection for
/// now.
fn is_full(why: &io::Error) -> bool {
    matches!(why.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

impl Qmp {
    /// Connects to the QEMU that listens at the socket `path` and greets it.
    ///
    /// # Errors
    ///
    /// If nothing listens there, or what does is no QEMU or does not answer.
    // A socket's timeouts fail on Dukovo, where no test machine runs
    // (`check_host`), so nothing connects here.
    pub fn connect(path: &Path) -> Result<Qmp> {
        let connecting = || "connecting to the test machine's control".to_string();
        let socket = open(path, CONNECT_TIME).context(connecting)?;
        socket.set_read_timeout(Some(ANSWER_TIME)).context(connecting)?;
        socket.set_write_timeout(Some(ANSWER_TIME)).context(connecting)?;
        let mut qmp = Qmp { socket: BufReader::new(socket) };
        if qmp.read()?.get("QMP").is_none() {
            return Err(Error::new("what listens there is no test machine"));
        }
        qmp.execute("qmp_capabilities", &json!({}))?;
        Ok(qmp)
    }

    /// Whether something still listens at the socket `path`, though it may
    /// answer nothing: what ended does not.
    #[must_use]
    pub fn listens(path: &Path) -> bool {
        open(path, LISTENS_TIME).map_or_else(|why| is_full(&why), |_| true)
    }

    fn read(&mut self) -> Result<Value> {
        let reading = || "reading what the test machine's control says".to_string();
        let mut line = Vec::new();
        Read::by_ref(&mut self.socket)
            .take(LINE_MAX)
            .read_until(b'\n', &mut line)
            .context(reading)?;
        if line.last() != Some(&b'\n') {
            return Err(Error::new("the test machine's control closed or says too much"));
        }
        serde_json::from_slice(&line).context(reading)
    }

    /// Runs `command` with `arguments` and gives what it returns.
    ///
    /// # Errors
    ///
    /// If QEMU refuses it or does not answer.
    pub fn execute(&mut self, command: &str, arguments: &Value) -> Result<Value> {
        let mut request = json!({ "execute": command });
        if arguments.as_object().is_some_and(|fields| !fields.is_empty()) {
            request["arguments"] = arguments.clone();
        }
        let socket = self.socket.get_mut();
        writeln!(socket, "{request}")
            .and_then(|()| socket.flush())
            .context(|| format!("asking the test machine to {command}"))?;
        for _ in 0..EVENTS_MAX {
            let mut answer = self.read()?;
            if let Some(value) = answer.get_mut("return") {
                return Ok(value.take());
            }
            if let Some(error) = answer.get("error") {
                let why = error.get("desc").and_then(Value::as_str).unwrap_or("no reason");
                return Err(Error::new(format!("the test machine refused `{command}`: {why}")));
            }
        }
        Err(Error::new(format!("the test machine did not answer `{command}`")))
    }

    /// Runs a command of QEMU's monitor and gives what it prints, which is
    /// where it says why it failed.
    ///
    /// # Errors
    ///
    /// As [`Qmp::execute`].
    pub fn monitor(&mut self, line: &str) -> Result<String> {
        let said = self.execute("human-monitor-command", &json!({ "command-line": line }))?;
        Ok(said.as_str().unwrap_or_default().trim().to_string())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::outside::Scratch;

    #[test]
    fn a_control_whose_queue_is_full_listens_and_holds_nobody() {
        let folder = Scratch::new("qmp-full");
        let path = folder.0.join("q");
        // As QEMU does, which takes no connection while it is held.
        let held = Socket::new(Domain::UNIX, Type::STREAM, None).unwrap();
        held.bind(&SockAddr::unix(&path).unwrap()).unwrap();
        held.listen(1).unwrap();
        let mut waiting = Vec::new();
        let why = loop {
            match open(&path, Duration::ZERO) {
                Ok(socket) => waiting.push(socket),
                Err(why) => break why,
            }
        };
        assert!(is_full(&why) && waiting.len() < 5, "{why}: {}", waiting.len());
        let began = Instant::now();
        let error = Qmp::connect(&path).unwrap_err();
        assert!(error.message.starts_with("connecting to the test machine's control"), "{error}");
        assert!(Qmp::listens(&path));
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());

        // One that waited as there was no room is served once there is.
        let taker = std::thread::spawn(move || {
            std::thread::sleep(CONNECT_PAUSE * 4);
            held.accept().unwrap();
            held
        });
        open(&path, Duration::from_secs(20)).unwrap();
        drop(taker.join().unwrap());
        assert!(!Qmp::listens(&path), "it ended");
    }
}
