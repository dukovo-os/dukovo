// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A worker's process, seen from outside: how it is started, asked its one
//! question and heard.

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use file_work::{lines, wire};
use radix_abi::capability::Rights;
use sysapi::deadline::Deadline;
use sysapi::kernel;

use crate::words::Question;

/// A started worker that waits for its question. It ends when this goes.
#[derive(Debug)]
pub struct Worker {
    stream: UnixStream,
    process: Option<Child>,
}

impl Worker {
    /// Starts the program at `path` with `arguments`, a socket for its
    /// standard input, and nothing else that is open or known here.
    ///
    /// # Errors
    ///
    /// What starting it fails with.
    pub fn start(path: &Path, arguments: &[&str]) -> io::Result<Worker> {
        let (stream, its) = UnixStream::pair()?;
        let mut command = Command::new(path);
        command.args(arguments).env_clear().current_dir("/").stdin(OwnedFd::from(its));
        // What a file makes a reader say is nothing for the system's log.
        let process = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
        Ok(Worker { stream, process: Some(process) })
    }

    /// The worker at the other end of `stream`, played by a test.
    #[must_use]
    pub fn played(stream: UnixStream) -> Worker {
        Worker { stream, process: None }
    }

    /// Asks `question` of `file`, whose contents are all that the worker is
    /// given of it: it can neither write there nor change when it was
    /// written.
    ///
    /// # Errors
    ///
    /// When the worker is gone.
    pub(crate) fn ask(&self, question: &Question, file: &File) -> io::Result<()> {
        let mut line = Vec::new();
        lines::write(&mut line, question)?;
        if cfg!(target_os = "radix") {
            let rights = Rights::READ.union(Rights::COPY);
            let to_read = kernel::narrowed(file, rights).map_err(kernel::io_error)?;
            return wire::send(&self.stream, &line, &[to_read.as_fd()]);
        }
        wire::send(&self.stream, &line, &[file.as_fd()])
    }

    pub(crate) fn stream(&self) -> &UnixStream {
        &self.stream
    }

    /// What the worker says from now on, for as long as `patience`.
    pub(crate) fn hear(&self, patience: Duration) -> io::Result<BufReader<impl Read>> {
        Ok(BufReader::new(Deadline::new(&self.stream, patience)?))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(process) = &mut self.process {
            // One that is gone already is waited for all the same.
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}
