// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! This program as the Cargo of an SDK's toolchain.
//!
//! `dukovo` tells the Cargo it starts where DukUI is ([`crate::given`]). An
//! editor starts Cargo itself, to read the app and to check it as it is
//! typed, and so does a developer who types `cargo clippy`. An app's
//! `rust-toolchain.toml` has rustup start the Cargo of the SDK's toolchain
//! then, which is this program under that name
//! ([`crate::toolchain::make`]). It starts Rust's own, which is beside it,
//! with the crates the app takes and with the arguments as they were typed.
//!
//! Rust's Cargo is told that this one is Cargo, so what it starts, as
//! `cargo clippy` does a program of its own, comes back here for the crates.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use crate::cargo::GIVEN;
use crate::error::not_run;
use crate::given::{self, Workspace};
use crate::kit::Kit;
use crate::patches::{self, Patch};
use crate::toolchain::{cargo_name, package_of, rusts_cargo_name};
use crate::{Context, Error, Result};

/// The variable that says to Cargo which program Cargo is.
const CARGO: &str = "CARGO";

/// The subcommands that take no crate of the app at hand.
const TAKES_NONE: [&str; 11] = [
    "fmt",
    "help",
    "init",
    "install",
    "locate-project",
    "login",
    "logout",
    "new",
    "search",
    "uninstall",
    "version",
];
/// Cargo's options before a subcommand that have a word behind them.
const WITH_A_WORD: [&str; 5] = ["--color", "--config", "--manifest-path", "-C", "-Z"];

/// Whether `program`, the name this program was started by, is Cargo's.
#[must_use]
pub fn is_cargo(program: &OsStr) -> bool {
    Path::new(program).file_name().is_some_and(|name| *name == *cargo_name() || name == "cargo")
}

/// Runs Rust's Cargo with `arguments`, and with the SDK's crates that the
/// app at hand takes.
pub fn run(arguments: &[OsString]) -> ExitCode {
    let started = std::env::current_exe()
        .context(|| "finding the SDK's toolchain".to_string())
        .and_then(|me| in_place_of_this(command(&me, arguments)));
    started.unwrap_or_else(|error| {
        eprintln!("error: starting Cargo: {error}");
        ExitCode::FAILURE
    })
}

/// Rust's Cargo as `me`, the Cargo of a toolchain of the SDK's, starts it
/// with `arguments`.
fn command(me: &Path, arguments: &[OsString]) -> Command {
    let cargo = || {
        let mut cargo = Command::new(me.with_file_name(rusts_cargo_name()));
        cargo.env(CARGO, me).env_remove(GIVEN);
        cargo
    };
    let mut cmd = cargo();
    if std::env::var_os(GIVEN).is_none() && takes_crates(arguments) {
        cmd.args(patches::configs(&crates(me, arguments, &cargo)));
    }
    cmd.args(arguments);
    cmd
}

/// The SDK's crates for the workspace at hand; none where there is no
/// workspace, which Cargo says itself.
fn crates(me: &Path, arguments: &[OsString], cargo: &dyn Fn() -> Command) -> Vec<Patch> {
    let cargo = |subcommand: &str| {
        let mut cmd = cargo();
        cmd.arg(subcommand);
        if let Some(manifest) = manifest(arguments) {
            cmd.arg("--manifest-path").arg(manifest);
        }
        if has(arguments, "--offline") {
            cmd.arg("--offline");
        }
        cmd
    };
    let toolchain = me.parent().and_then(Path::parent).unwrap_or(Path::new(""));
    let kit = package_of(toolchain).and_then(|package| Kit::open(&package));
    let (Ok(kit), Ok(workspace)) = (kit, Workspace::of(cargo("metadata"))) else {
        return Vec::new();
    };
    let settles = !has(arguments, "--locked") && !has(arguments, "--frozen");
    given::given(&kit, &workspace.folder, settles, cargo)
}

/// Whether Cargo looks for the crates of an app when it is given
/// `arguments`.
fn takes_crates(arguments: &[OsString]) -> bool {
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        if WITH_A_WORD.iter().any(|option| word == option) {
            words.next();
        } else if !word.to_string_lossy().starts_with('-') {
            let takes_none = TAKES_NONE.iter().any(|subcommand| word == subcommand);
            return !takes_none && !has(arguments, "--no-deps");
        }
    }
    false
}

/// Those of `arguments` that are Cargo's, and not of a program it runs.
fn of_cargo(arguments: &[OsString]) -> impl Iterator<Item = &OsString> {
    arguments.iter().take_while(|word| *word != "--")
}

fn has(arguments: &[OsString], option: &str) -> bool {
    of_cargo(arguments).any(|word| word == option)
}

/// The `Cargo.toml` that `arguments` name.
fn manifest(arguments: &[OsString]) -> Option<PathBuf> {
    let mut words = of_cargo(arguments);
    while let Some(word) = words.next() {
        if word == "--manifest-path" {
            return words.next().map(PathBuf::from);
        }
        if let Some(path) = word.to_str().and_then(|word| word.strip_prefix("--manifest-path=")) {
            return Some(PathBuf::from(path));
        }
    }
    None
}

/// Runs `cargo` in the place of this process, so that who stops this one,
/// as an editor does, stops Cargo.
#[cfg(unix)]
fn in_place_of_this(mut cargo: Command) -> Result<ExitCode> {
    use std::os::unix::process::CommandExt as _;

    let why = cargo.exec();
    Err(did_not_start(&cargo, &why))
}

/// Runs `cargo` and waits for it: Windows has no other way.
#[cfg(not(unix))]
fn in_place_of_this(mut cargo: Command) -> Result<ExitCode> {
    let status = cargo.status().map_err(|why| did_not_start(&cargo, &why))?;
    let code = status.code().and_then(|code| u8::try_from(code).ok());
    Ok(code.map_or(ExitCode::FAILURE, ExitCode::from))
}

fn did_not_start(cargo: &Command, why: &std::io::Error) -> Error {
    not_run(&cargo.get_program().to_string_lossy(), why)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn the_program_is_cargo_by_its_name_alone() {
        for name in ["cargo".into(), cargo_name(), format!("/t/bin/{}", cargo_name())] {
            assert!(is_cargo(OsStr::new(&name)), "{name}");
        }
        for name in ["dukovo", "/home/cargo/dukovo", &rusts_cargo_name(), "cargo-clippy", ""] {
            assert!(!is_cargo(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn what_reads_the_app_is_given_its_crates_and_nothing_else_is() {
        for line in [
            "check --workspace --message-format=json",
            "--config net.offline=true test -- --no-deps",
            "-Z unstable-options clippy",
            "metadata --format-version 1",
        ] {
            assert!(takes_crates(&words(line)), "{line}");
        }
        for line in [
            "",
            "--version",
            "--config check",
            "install ripgrep",
            "--color always fmt --check",
            "metadata --no-deps --format-version 1",
        ] {
            assert!(!takes_crates(&words(line)), "{line}");
        }
    }

    #[test]
    fn the_manifest_that_is_named_is_the_one_that_is_read() {
        let named = |line: &str| manifest(&words(line));
        let app = Some(PathBuf::from("/a/Cargo.toml"));
        assert_eq!(named("check --manifest-path /a/Cargo.toml --offline"), app);
        assert_eq!(named("--manifest-path=/a/Cargo.toml check"), app);
        assert_eq!(named("run -- --manifest-path /a/Cargo.toml"), None);
        assert_eq!(named("check"), None);
    }
}
