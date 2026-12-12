// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dump.log` and `restore.log` in the work folder: what a checkpoint or a
//! restore did, refused or found slow, a line each, after the seconds since
//! it began, as CRIU's logs put them, so that a failure that `hull` reports
//! in one line can be followed step by step.

use std::fmt::Display;
use std::fs::File;
use std::io::Write;
use std::time::Instant;

/// A checkpoint's log.
pub const DUMP: &str = "dump.log";
/// A restore's log.
pub const RESTORE: &str = "restore.log";

/// A log being written.
#[derive(Debug)]
pub struct Log {
    file: Option<File>,
    start: Instant,
}

impl Log {
    /// A log written to `file`, from now.
    #[must_use]
    pub fn to(file: File) -> Log {
        Log { file: Some(file), start: Instant::now() }
    }

    /// A log that writes nothing, for a work folder that could not be
    /// written: the step it would have said still fails or succeeds.
    #[must_use]
    pub fn none() -> Log {
        Log { file: None, start: Instant::now() }
    }

    /// Writes `line`.
    pub fn line(&mut self, line: impl Display) {
        let Some(file) = &mut self.file else { return };
        let elapsed = self.start.elapsed();
        let text = format!("({:02}.{:06}) {line}\n", elapsed.as_secs(), elapsed.subsec_micros());
        if file.write_all(text.as_bytes()).is_err() {
            // A full disk stops the log, not the checkpoint, which says
            // its own failure.
            self.file = None;
        }
    }
}
