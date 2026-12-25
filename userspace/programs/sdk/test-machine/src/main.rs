// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the SDK's test machine has and no other Dukovo does (ADR 1243).
//!
//! `./ob sdk --machine` puts this program in the image that `dukovo
//! machine` starts, and in no other: whoever may reach it can sign a person
//! in with no password. It is three programs, told apart by the name it is
//! started as:
//!
//! - `test-machine`, a service that runs as root ([`service`]). At the
//!   start of the system it puts the SSH key that the developer's computer
//!   gives the machine on a disk ([`setup`]) into `developer`'s
//!   `authorized_keys`, and signs `developer` in at the screen. After that
//!   it does the one thing that takes root, as `machine-awake` asks it.
//! - `machine-ready`, which waits until everything a developer uses on the
//!   machine is up ([`ready`]). `dukovo` takes its snapshot after it.
//! - `machine-awake SECONDS SEED`, which brings a machine taken up from
//!   that snapshot into the present ([`awake`]).
//!
//! `developer` runs the last two over SSH.

#![forbid(unsafe_code)]

mod awake;
mod exchange;
mod patience;
mod ready;
mod service;
mod setup;

use std::path::Path;
use std::process::ExitCode;

/// The person the machine belongs to: an administrator with no password,
/// whom SSH lets in by the key of [`setup`] alone.
const DEVELOPER: &str = "developer";

fn main() -> ExitCode {
    let mut args = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned());
    let started_as = args.next().unwrap_or_default();
    let name = Path::new(&started_as)
        .file_name()
        .map_or("test-machine".into(), |name| name.to_string_lossy().into_owned());
    let words: Vec<String> = args.collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let done = match (name.as_str(), &words[..]) {
        ("machine-ready", []) => ready::wait_for_all(),
        ("machine-ready", _) => return usage("machine-ready"),
        ("machine-awake", &[seconds, seed]) => awake::ask(seconds, seed),
        ("machine-awake", _) => return usage("machine-awake SECONDS SEED"),
        (_, []) => service::run(),
        _ => return usage("test-machine"),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{name}: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Says how the program is run, for arguments it does not take.
fn usage(line: &str) -> ExitCode {
    eprintln!("usage: {line}");
    ExitCode::from(2)
}
