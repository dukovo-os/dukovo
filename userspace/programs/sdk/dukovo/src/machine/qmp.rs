// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! QMP, QEMU's control protocol: one JSON object a line, commands answered
//! in turn, with events between them.
//!
//! QEMU serves one client at a time, so a connection is made for what is
//! asked and dropped again. It listens on a Unix socket in the machine's
//! folder, on Windows on a port of 127.0.0.1.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

use app_build::{Context, Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How long QEMU may take to answer: saving or loading the memory of a
/// large machine takes a while.
const ANSWER_TIME: Duration = Duration::from_secs(120);
/// The longest line read, well over any answer QEMU gives here.
const LINE_MAX: u64 = 1024 * 1024;
/// The most events passed over while an answer is waited for.
const EVENTS_MAX: usize = 1000;

/// Where QMP listens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Address {
    /// A Unix socket.
    #[cfg(unix)]
    Unix(PathBuf),
    /// A port of 127.0.0.1.
    Tcp(u16),
}

/// A connection to QEMU's control.
pub struct Qmp {
    reader: BufReader<Box<dyn Read>>,
    writer: Box<dyn Write>,
}

impl Qmp {
    /// Connects to the QEMU that listens at `address` and greets it.
    ///
    /// # Errors
    ///
    /// If nothing listens there, or what does is no QEMU.
    // A socket's timeouts fail on Dukovo, where no test machine runs
    // (`check_host`), so nothing connects here.
    #[cfg_attr(unix, allow(clippy::disallowed_methods))]
    pub fn connect(address: &Address) -> Result<Qmp> {
        let connecting = || "connecting to the test machine's control".to_string();
        let (reader, writer): (Box<dyn Read>, Box<dyn Write>) = match address {
            #[cfg(unix)]
            Address::Unix(path) => {
                let socket = std::os::unix::net::UnixStream::connect(path).context(connecting)?;
                socket.set_read_timeout(Some(ANSWER_TIME)).context(connecting)?;
                socket.set_write_timeout(Some(ANSWER_TIME)).context(connecting)?;
                (Box::new(socket.try_clone().context(connecting)?), Box::new(socket))
            }
            Address::Tcp(port) => {
                let at = SocketAddr::from((Ipv4Addr::LOCALHOST, *port));
                let socket =
                    TcpStream::connect_timeout(&at, Duration::from_secs(5)).context(connecting)?;
                socket.set_read_timeout(Some(ANSWER_TIME)).context(connecting)?;
                socket.set_write_timeout(Some(ANSWER_TIME)).context(connecting)?;
                (Box::new(socket.try_clone().context(connecting)?), Box::new(socket))
            }
        };
        let mut qmp = Qmp { reader: BufReader::new(reader), writer };
        if qmp.read()?.get("QMP").is_none() {
            return Err(Error::new("what listens there is no test machine"));
        }
        qmp.execute("qmp_capabilities", &json!({}))?;
        Ok(qmp)
    }

    fn read(&mut self) -> Result<Value> {
        let reading = || "reading what the test machine's control says".to_string();
        let mut line = Vec::new();
        Read::by_ref(&mut self.reader)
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
        writeln!(self.writer, "{request}")
            .and_then(|()| self.writer.flush())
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
