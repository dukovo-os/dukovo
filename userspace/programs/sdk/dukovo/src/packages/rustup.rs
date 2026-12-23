// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Rust an SDK is built with: a nightly that rustup installs beside the
//! person's own toolchains, which stay as they are.
//!
//! What is asked of it is little: rustc, Cargo and the host's standard
//! library of the minimal profile, which have the linker too; Rust's source
//! for an editor's rust-analyzer; and Clippy and rustfmt, for `dukovo
//! check` and `cargo fmt`.

use std::path::Path;
use std::process::{Command, Stdio};

use app_build::toolchain::NO_INSTALL;
use app_build::{Error, Result};

/// The components taken with the minimal profile.
pub(crate) const COMPONENTS: [&str; 3] = ["rust-src", "clippy", "rustfmt"];

/// What a nightly takes to fetch when the index was not read: the archives
/// of the minimal profile and [`COMPONENTS`] for one host.
pub(crate) const DOWNLOAD: u64 = 150_000_000;

/// What a nightly takes on the disk once rustup has unpacked it.
pub(crate) const ROOM: u64 = 1_500_000_000;

/// What rustup has of a nightly.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// The whole of it.
    Ready,
    /// The nightly, without these components.
    Lacks(Vec<&'static str>),
    /// Nothing.
    Missing,
}

/// Whether `channel` is the name of a nightly: it comes from a file the
/// SDK brought, and goes on rustup's command line.
///
/// # Errors
///
/// If it is not.
pub(crate) fn check_name(channel: &str) -> Result<()> {
    let plain = channel.len() <= 64
        && channel.starts_with("nightly")
        && channel
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.".contains(&b));
    if plain {
        Ok(())
    } else {
        Err(Error::new("the SDK names a toolchain of Rust's that is no nightly"))
    }
}

/// What rustup has of `channel`.
///
/// # Errors
///
/// If rustup is not there, or fails.
pub(crate) fn state(rustup: &Path, channel: &str) -> Result<State> {
    let toolchains = run(rustup, &["toolchain", "list"])?;
    // rustup lists what it installed with the host's name behind it.
    let has = toolchains.lines().filter_map(|line| line.split_whitespace().next()).any(|known| {
        known.strip_prefix(channel).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    });
    if !has {
        return Ok(State::Missing);
    }
    let installed = run(rustup, &["component", "list", "--installed", "--toolchain", channel])?;
    let lacking: Vec<&str> = COMPONENTS
        .into_iter()
        .filter(|name| {
            !installed.lines().any(|line| {
                line.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
            })
        })
        .collect();
    Ok(if lacking.is_empty() { State::Ready } else { State::Lacks(lacking) })
}

/// Installs what [`state`] found lacking of `channel`, showing rustup's own
/// progress.
///
/// # Errors
///
/// If rustup fails.
pub(crate) fn install(rustup: &Path, channel: &str, state: &State) -> Result<()> {
    let mut command = Command::new(rustup);
    match state {
        State::Ready => return Ok(()),
        State::Missing => {
            command.args(["toolchain", "install", channel, "--profile", "minimal"]);
            command.args(["--component", &COMPONENTS.join(","), "--no-self-update"]);
        }
        State::Lacks(components) => {
            command.args(["component", "add", "--toolchain", channel]).args(components);
        }
    }
    // What it writes to standard output would be taken for news.
    let status = command.stdout(Stdio::null()).status().map_err(|why| not_run(&why))?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::new(format!("rustup could not install Rust {channel}"))
            .hint("What it wrote above says why."))
    }
}

/// Takes the toolchain or the link `name` away from rustup.
///
/// # Errors
///
/// If rustup is not there, or refuses.
pub(crate) fn uninstall(rustup: &Path, name: &str) -> Result<()> {
    run(rustup, &["toolchain", "uninstall", name]).map(drop)
}

/// What rustup says to `args`, fetching nothing.
fn run(rustup: &Path, args: &[&str]) -> Result<String> {
    let (variable, no) = NO_INSTALL;
    let output =
        Command::new(rustup).args(args).env(variable, no).output().map_err(|why| not_run(&why))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(Error::new(format!("rustup failed:\n{}", said.trim_end())));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Why rustup did not start: it is not there, mostly.
fn not_run(why: &std::io::Error) -> Error {
    if why.kind() != std::io::ErrorKind::NotFound {
        return Error::new(format!("cannot run rustup: {why}"));
    }
    let line = if cfg!(windows) {
        "Get rustup-init.exe from https://win.rustup.rs, or: winget install Rustlang.Rustup"
    } else {
        "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
    };
    Error::new("rustup is not installed, and the SDK takes Rust from it")
        .hint(format!("Install it, then type the command again:\n{line}"))
}
