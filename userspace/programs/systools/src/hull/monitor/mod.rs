// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! hull-monitor's protocol with Podman, in code that touches no system call
//! (ADR 0636). Podman 6.2.1 starts hull-monitor as it starts conmon 2.2.1:
//! same command line, same pipes, same files, same sockets. This module
//! holds the parts of that agreement that a host test can check byte for
//! byte; the running monitor, which owns the descriptors, calls them.
//!
//! - [`args`] reads conmon's command line into [`args::Options`].
//! - [`runtime`] builds the command line of the OCI runtime from them.
//! - [`sync`] writes the JSON that goes down the sync pipe and reads the
//!   pipe numbers from the environment.
//! - [`logs`] writes the `k8s-file` log, rotation included.
//! - [`attach`] frames what the attach socket carries and reads the `ctl`
//!   fifo.
//! - [`exit`] names the exit and oom files, builds the exit command and
//!   decides what a timeout does.
//! - [`health`] decides when the container's health checks run, which
//!   systemd's timers do on Linux.
//!
//! What makes it run is in the other half:
//!
//! - [`run`] is the program, from its command line to its exit command;
//! - [`session`] is the loop that carries the container's output and input;
//! - [`serve`] is the attach socket and the `ctl` fifo, [`console`] the
//!   socket the runtime sends the terminal to, [`logfile`] the log's file
//!   and [`finish`] the exit files and the exit command.
//!
//! The sources of truth are conmon v2.2.1's `src/` and Podman 6.2.1's
//! `libpod/oci_conmon_*.go`. When a test here and Podman disagree, Podman
//! wins; when a message here and conmon's differ, conmon's wins.

pub mod args;
pub mod attach;
mod console;
pub mod exit;
mod finish;
pub mod health;
mod logfile;
pub mod logs;
pub mod run;
pub mod runtime;
mod serve;
mod session;
pub mod sync;

#[cfg(test)]
mod end_to_end;

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the monitor has let go of its standard streams
/// ([`run::detach_streams`]), after which what it says goes to the system
/// log.
static DETACHED: AtomicBool = AtomicBool::new(false);

/// The path of the system log, which logger(1) writes too.
const SYSTEM_LOG: &str = "/devices/kmsg";

/// Writes `line` to the monitor's standard error as it is, or once the
/// monitor has let go of its streams, to the system log as one record at
/// the warning level, as conmon writes to syslog; the kernel names it for
/// the monitor. A failed write is not an error: no one may be listening.
fn say(line: &str) {
    if !DETACHED.load(Ordering::Relaxed) {
        let _ = writeln!(std::io::stderr(), "{line}");
        return;
    }
    let mut record = b"<12>".to_vec();
    record.extend(
        line.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().bytes(),
    );
    record.push(b'\n');
    if let Ok(mut log) = std::fs::OpenOptions::new().write(true).open(SYSTEM_LOG) {
        let _ = log.write_all(&record);
    }
}

/// Says something went wrong that the monitor cannot go on after, in
/// conmon's form.
fn error(message: &str) {
    say(&format!("[conmon:e]: {message}"));
}

/// Says something went wrong that the monitor goes on after, in conmon's
/// form.
fn warn(message: &str) {
    say(&format!("[conmon:w]: {message}"));
}

/// The two streams a container writes. The numbers are the first byte of
/// a record on the attach socket, Podman's `AttachPipeStdout` and
/// `AttachPipeStderr`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    /// Standard output, and a terminal's one stream.
    Stdout,
    /// Standard error.
    Stderr,
}

impl Stream {
    /// The byte that marks a record of this stream on the attach socket.
    pub const fn byte(self) -> u8 {
        match self {
            Stream::Stdout => 2,
            Stream::Stderr => 3,
        }
    }

    /// The stream a record's first byte names, as a client reads it.
    #[cfg(test)]
    pub const fn from_byte(byte: u8) -> Option<Stream> {
        match byte {
            2 => Some(Stream::Stdout),
            3 => Some(Stream::Stderr),
            _ => None,
        }
    }

    /// The name a log line carries.
    pub const fn name(self) -> &'static str {
        match self {
            Stream::Stdout => "stdout",
            Stream::Stderr => "stderr",
        }
    }
}
