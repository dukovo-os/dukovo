// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo`: Dukovo's SDK in one command (dukovo(1), ADR 1240).
//!
//! It writes an app's project, builds it for Dukovo, runs it on a Dukovo,
//! tests, checks and packs it, on Linux, macOS, Windows and Dukovo. What it
//! needs besides Rust it fetches itself, once, after asking.
//!
//! [`commands`] is the table of what can be typed and [`cli`] reads a line
//! by it. A command is a function in the module of its name, which is given
//! an [`Env`]. Three other programs are in this one, since a developer has
//! but the one file: Cargo runs rustc through it ([`app_build::identity`]),
//! and in the SDK's toolchain it goes by two other names: as
//! [`app_build::toolchain::compiler_name`] it compiles C for Dukovo
//! ([`cc`]), and as `cargo` it runs Rust's with the SDK's crates
//! ([`app_build::as_cargo`]).
#![forbid(unsafe_code)]

mod advice;
mod cc;
mod check;
mod cli;
mod commands;
mod completions;
mod docs;
mod doctor;
mod gallery;
mod hash;
mod home;
mod key;
mod machine;
mod mcp;
mod offers;
mod outside;
mod pack;
mod packages;
mod permissions;
mod played;
mod preview;
mod problems;
mod project;
mod publish;
mod replay;
mod report;
mod run;
mod say;
mod test;
mod times;
mod trace;
mod words;
mod work;

use std::path::PathBuf;
use std::process::ExitCode;

use app_build::toolchain::compiler_name;
use app_build::{Context, Error, as_cargo, cargo};
use app_watch::previews::Stop;
use serde_json::json;

use crate::cli::{VERSION, Wrong};
use crate::home::Home;
use crate::say::{Form, Say};

/// What every command works with.
#[derive(Clone, Debug)]
pub struct Env {
    /// Says and asks.
    pub say: Say,
    /// Where things are kept.
    pub home: Home,
    /// The folder the command was typed in.
    pub here: PathBuf,
    /// The app `--package` names.
    pub package: Option<String>,
    /// Set where a client of `dukovo mcp` asks, and nobody is there to say
    /// yes: nothing is fetched, made or changed but in the project's folder
    /// for builds, and what is missing is an error that says what to type.
    /// What the client no longer waits for is stopped through it.
    pub confined: Option<Stop>,
}

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().collect();
    let started_as = arguments.first().map_or_default(PathBuf::from);
    if started_as.file_name().is_some_and(|name| *name == *compiler_name()) {
        return cc::run(&arguments[1..]);
    }
    if as_cargo::is_cargo(started_as.as_os_str()) {
        return as_cargo::run(&arguments[1..]);
    }
    let line: Vec<String> =
        arguments.iter().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    // Not a command of its own: the app in a preview asks it for a picture
    // from the web, as an app on Dukovo asks web-picture(8).
    if line == ["web-picture"] {
        return web_picture();
    }
    if let Some(code) = cargo::run_rustc(&line) {
        return code;
    }
    match typed(&line) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failed::Wrong(error)) => {
            plain(&line).error(&error);
            ExitCode::from(2)
        }
        Err(Failed::Work(error)) => {
            plain(&line).error(&error);
            ExitCode::FAILURE
        }
    }
}

/// Fetches one picture, as web-picture(8) does.
fn web_picture() -> ExitCode {
    match web_picture::answer(std::io::stdin().lock(), std::io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// Why a command ended badly.
enum Failed {
    /// The line cannot be read.
    Wrong(Error),
    /// The work could not be done.
    Work(Error),
}

impl From<Wrong> for Failed {
    fn from(Wrong(error): Wrong) -> Self {
        Failed::Wrong(error)
    }
}

impl From<Error> for Failed {
    fn from(error: Error) -> Self {
        Failed::Work(error)
    }
}

/// Does what `line` asks.
fn typed(line: &[String]) -> Result<(), Failed> {
    // `dukovo help run` is how some commands are asked for help.
    if let Some((first, rest)) = line.split_first()
        && first == "help"
    {
        let asked = rest.iter().cloned().chain(["--help".to_string()]);
        return typed(&asked.collect::<Vec<_>>());
    }
    let (path, given) = cli::read(commands::COMMANDS, line)?;
    let form = if given.has("json") {
        Form::Json
    } else if given.has("quiet") {
        Form::Quiet
    } else {
        Form::Lines
    };
    let say = Say::new(form, given.has("yes") || say::in_a_job());
    if given.has(VERSION.name) {
        let version = env!("CARGO_PKG_VERSION");
        say.lines(&format!("dukovo {version}"));
        say.object(&json!({ "kind": "version", "version": version }));
        return Ok(());
    }
    let run = match path.last() {
        Some(command) if !given.has("help") => command.run,
        _ => None,
    };
    let Some(run) = run else {
        let help = commands::help(say, &path);
        say.lines(&help);
        say.object(&json!({ "kind": "help", "text": help }));
        return Ok(());
    };
    let here = std::env::current_dir().context(|| "finding the folder this is".to_string())?;
    let package = given.value("package").map(ToString::to_string);
    let env = Env { say, home: Home::find()?, here, package, confined: None };
    let name = if let [command] = path.as_slice() { command.name } else { "" };
    report::during(&env, name, || run(&env, &given)).map_err(|mut error| {
        if cli::takes_as_many(&path, &given) {
            return Failed::Work(error);
        }
        let usage = || format!("Usage: {}", commands::usage_line(&path));
        error.hint.get_or_insert_with(usage);
        Failed::Wrong(error)
    })
}

/// What says why a line failed, in the form the line asked for even when
/// the rest of it cannot be read.
fn plain(line: &[String]) -> Say {
    let json = line.iter().take_while(|word| *word != "--").any(|word| word == "--json");
    Say::new(if json { Form::Json } else { Form::Lines }, false)
}
