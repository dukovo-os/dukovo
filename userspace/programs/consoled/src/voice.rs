// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen reader's service, started and stopped for the person at the
//! graphical sign-in or in a session, whom sessiond(8) asks for: it runs as
//! an account that starts no service, as it powers no machine off.
//!
//! readerd(8) ends at once unless something says that it is to run:
//! reader.toml(5), for the whole computer, or the file [`ASKED`], which is
//! made here before it is started. The file is in a folder that a start of
//! the computer empties, so that what a person turned on is over then, unless
//! sessiond, which keeps it, asks again.
//!
//! One `service` runs at a time, and the one after it does what was asked
//! last: two at once could reach Spark in either order.

use std::io;
use std::path::{Path, PathBuf};

/// The file that has readerd run though reader.toml(5) has it off.
const ASKED: &str = "/system/live/readerd/asked";

/// What starts and stops a service.
pub const SERVICE: &str = "/system/commands/service";

/// The words after [`SERVICE`] that start the reader's service, or stop it.
pub fn words(on: bool) -> [&'static str; 3] {
    ["readerd", if on { "start" } else { "stop" }, "--quiet"]
}

/// The reader's service as it was asked for.
#[derive(Debug)]
pub struct Voice {
    /// [`ASKED`], but in tests.
    asked: PathBuf,
    /// What was asked last and is not under way yet.
    wanted: Option<bool>,
    /// The process that starts or stops the service.
    runs: Option<i32>,
}

impl Default for Voice {
    fn default() -> Voice {
        Voice { asked: ASKED.into(), wanted: None, runs: None }
    }
}

impl Voice {
    /// The reader is to run, or not. `start` starts `service` with the words
    /// of [`words`] and gives the number of its process.
    pub fn want(&mut self, on: bool, start: impl FnOnce(bool) -> io::Result<i32>) {
        self.wanted = Some(on);
        if self.runs.is_none() {
            self.next(start);
        }
    }

    /// The child `pid` ended. If it was the `service` that ran, what was
    /// asked since is done. Says whether it was.
    pub fn ended(&mut self, pid: i32, start: impl FnOnce(bool) -> io::Result<i32>) -> bool {
        if self.runs != Some(pid) {
            return false;
        }
        self.runs = None;
        self.next(start);
        true
    }

    fn next(&mut self, start: impl FnOnce(bool) -> io::Result<i32>) {
        let Some(on) = self.wanted.take() else { return };
        let started = mark(&self.asked, on).and_then(|()| start(on));
        match started {
            Ok(pid) => self.runs = Some(pid),
            Err(err) => {
                let word = if on { "start" } else { "stop" };
                eprintln!("consoled: cannot {word} the screen reader: {err}");
            }
        }
    }
}

/// Has the file at `path` be there, or not.
fn mark(path: &Path, on: bool) -> io::Result<()> {
    if on {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        return std::fs::write(path, "");
    }
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_asked_last_is_done_after_what_is_under_way_and_nothing_twice() {
        let folder = std::env::temp_dir().join(format!("consoled-voice-{}", std::process::id()));
        let mut voice = Voice { asked: folder.join("readerd/asked"), ..Voice::default() };
        let none = |_| -> io::Result<i32> { panic!("one runs") };
        voice.want(true, |on| Ok(i32::from(on) + 40));
        assert!(voice.asked.is_file(), "readerd finds the file when it starts");
        voice.want(false, none);
        voice.want(true, none);
        voice.want(false, none);
        assert!(!voice.ended(7, none), "another's child");
        let mut did = Vec::new();
        let mut start = |on| {
            did.push(on);
            Ok(50)
        };
        assert!(voice.ended(41, &mut start));
        assert!(!voice.asked.exists());
        assert!(voice.ended(50, &mut start));
        assert_eq!(did, [false]);
        // One that could not be started keeps none after it out.
        voice.want(true, |_| Err(io::Error::other("no memory")));
        voice.want(false, |on| Ok(i32::from(on) + 60));
        assert_eq!(voice.runs, Some(60));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_service_is_the_reader_s() {
        assert_eq!(words(true), ["readerd", "start", "--quiet"]);
        assert_eq!(words(false), ["readerd", "stop", "--quiet"]);
    }
}
