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
//! `cargo add` of a crate that Dukovo changes writes the version it changes
//! where none is asked for. Cargo alone would write the newest there is,
//! which may be one that a build for Dukovo cannot take.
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

/// The options of `cargo add` that have a word behind them, besides those.
const OF_ADD_WITH_A_WORD: [&str; 14] = [
    "-F",
    "-p",
    "--branch",
    "--features",
    "--git",
    "--lockfile-path",
    "--package",
    "--path",
    "--registry",
    "--rename",
    "--rev",
    "--tag",
    "--target",
    "--target-dir",
];
/// The options that say where a crate that is added is from.
const FROM_ELSEWHERE: [&str; 3] = ["--git", "--path", "--registry"];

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
    if std::env::var_os(GIVEN).is_some() || !takes_crates(arguments) {
        cmd.args(arguments);
        return cmd;
    }
    let toolchain = me.parent().and_then(Path::parent).unwrap_or(Path::new(""));
    // What is wrong with the SDK is said by `dukovo`, and the app may need
    // nothing of it.
    let Ok(kit) = package_of(toolchain).and_then(|package| Kit::open(&package)) else {
        cmd.args(arguments);
        return cmd;
    };
    cmd.args(patches::configs(&crates(&kit, arguments, &cargo)));
    cmd.args(with_versions(arguments, &kit.changed()));
    cmd
}

/// `arguments` with the version of each crate of `changed` that they have
/// Cargo add and name no version of.
fn with_versions(arguments: &[OsString], changed: &[Patch]) -> Vec<OsString> {
    let from_elsewhere = of_cargo(arguments).filter_map(|word| word.to_str()).any(|word| {
        let option = word.split_once('=').map_or(word, |(option, _)| option);
        FROM_ELSEWHERE.contains(&option)
    });
    if from_elsewhere || subcommand(arguments).is_none_or(|word| word != "add") {
        return arguments.to_vec();
    }
    let mut is_value = false;
    let mut version = |word: &OsString| {
        let with_a_word = WITH_A_WORD.iter().chain(&OF_ADD_WITH_A_WORD);
        let was_value =
            std::mem::replace(&mut is_value, with_a_word.into_iter().any(|option| word == option));
        let name = word.to_str().filter(|_| !was_value)?;
        patches::best(changed, name).map(|version| OsString::from(format!("{name}@{version}")))
    };
    arguments.iter().map(|word| version(word).unwrap_or_else(|| word.clone())).collect()
}

/// The SDK's crates for the workspace at hand; none where there is no
/// workspace, which Cargo says itself.
fn crates(kit: &Kit, arguments: &[OsString], cargo: &dyn Fn() -> Command) -> Vec<Patch> {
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
    let Ok(workspace) = Workspace::of(cargo("metadata")) else {
        return Vec::new();
    };
    let settles = !has(arguments, "--locked") && !has(arguments, "--frozen");
    given::given(kit, &workspace.folder, settles, cargo)
}

/// Whether Cargo looks for the crates of an app when it is given
/// `arguments`.
fn takes_crates(arguments: &[OsString]) -> bool {
    subcommand(arguments).is_some_and(|word| {
        let takes_none = TAKES_NONE.iter().any(|subcommand| word == subcommand);
        !takes_none && !has(arguments, "--no-deps")
    })
}

/// The subcommand that `arguments` name: the first that is neither an option
/// nor the word behind one.
fn subcommand(arguments: &[OsString]) -> Option<&OsString> {
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        if WITH_A_WORD.iter().any(|option| word == option) {
            words.next();
        } else if !word.to_string_lossy().starts_with('-') {
            return Some(word);
        }
    }
    None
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
    fn a_crate_that_dukovo_changes_is_added_at_its_version() {
        let patch = |name: &str, version: &str| Patch {
            name: name.to_string(),
            version: version.to_string(),
            dir: None,
        };
        let changed = [patch("tokio", "1.54.1"), patch("nix", "0.30.1"), patch("nix", "0.31.3")];
        for (line, added) in [
            ("add tokio serde", "add tokio@1.54.1 serde"),
            ("add nix --features tokio -F nix", "add nix@0.31.3 --features tokio -F nix"),
            ("--color always add --dev tokio", "--color always add --dev tokio@1.54.1"),
            // What is said is left as it is.
            ("add tokio@1.50", "add tokio@1.50"),
            ("add tokio --path ../tokio", "add tokio --path ../tokio"),
            ("add tokio --git=https://example.org/t", "add tokio --git=https://example.org/t"),
            ("remove tokio", "remove tokio"),
            ("test tokio", "test tokio"),
        ] {
            assert_eq!(with_versions(&words(line), &changed), words(added), "{line}");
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
