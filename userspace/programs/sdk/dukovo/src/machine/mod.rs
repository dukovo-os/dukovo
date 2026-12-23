// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Dukovos that apps run on: the test machine of an SDK, which QEMU
//! runs, and the computers a developer signs in to (ADR 1243).
//!
//! Both are reached over SSH, so what runs an app does not ask which it is.

use std::path::Path;

use app_build::Result;

use crate::Env;

/// Which machine is meant, and how a test machine starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The name `machine add` gave a computer, or `--name` a test machine.
    /// The test machine of the SDK if there is none.
    pub name: Option<String>,
    /// The SDK the app is built with.
    pub sdk: String,
    /// Show no window.
    pub headless: bool,
    /// Its memory in MiB, if not the usual.
    pub memory: Option<u32>,
    /// Its processors, if not the usual.
    pub cpus: Option<u32>,
}

/// Which of a command's two outputs a piece of text is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    /// Standard output.
    Out,
    /// Standard error.
    Err,
}

/// A machine that is on, and signed in to.
pub trait Machine {
    /// What it is called in news: `the test machine`, `alex@192.168.1.20`.
    fn name(&self) -> &str;

    /// Whether it is a test machine of this SDK, which may do what a
    /// person's computer may not.
    fn is_test_machine(&self) -> bool;

    /// Makes the folder `to` there hold what `from` holds here, sending
    /// only the files that changed, and gives how many bytes were sent. A
    /// relative `to` is below the person's home.
    ///
    /// # Errors
    ///
    /// If a file cannot be read here or written there.
    fn send(&self, from: &Path, to: &str) -> Result<u64>;

    /// Runs `words` there and gives its exit code. `hear` is given what it
    /// writes as it comes. Ctrl+C here ends it there first, and the call
    /// then returns with the code that gives.
    ///
    /// # Errors
    ///
    /// If it cannot be started, or the machine is gone.
    fn run(&self, words: &[String], hear: &mut dyn FnMut(Stream, &[u8])) -> Result<i32>;

    /// The file `path` there, of at most `most` bytes.
    ///
    /// # Errors
    ///
    /// If it is not there, is larger, or the machine is gone.
    fn read(&self, path: &str, most: u64) -> Result<Vec<u8>>;
}

/// The machine that is `wanted`, started and signed in to.
///
/// # Errors
///
/// If there is none of that name, or it cannot be reached.
pub fn open(env: &Env, wanted: &Wanted) -> Result<Box<dyn Machine>> {
    let _ = env;
    Err(app_build::Error::new(format!("there is no machine for SDK {}", wanted.sdk)))
}
