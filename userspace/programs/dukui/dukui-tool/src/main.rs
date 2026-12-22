// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui`, the developer's command (section 5 of the DukUI design).
//!
//! `dukui new NAME` writes the counter app as a project of its own, and
//! `dukui run` builds the app in the current folder for Dukovo, bundles it
//! and opens it. Dukovo cannot build Rust programs on itself yet, so `run`
//! works inside a Dukovo source tree and asks the tree's `ob` to do each
//! step (`ob app`); the tree's build is the one place that knows how a
//! program is built for Dukovo.
//!
//! A mistake in the command line ends with status 2 and a message that
//! says what to type instead. A failure of the work itself ends with
//! status 1, or with the status of the `ob` that failed.
#![forbid(unsafe_code)]

mod language;
mod new;
mod run;

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
Usage: dukui new <name> [--lang rust]
       dukui run [--no-open] [--dry-run]

  new   Write the counter app, a first project, in a new folder <name>.
  run   Build the app in this folder for Dukovo, pack its bundle and print
        the bundle's path, then boot the tree's image in QEMU with the
        desktop opening the app. --no-open stops at the bundle; --dry-run
        prints the command it would run and runs nothing. It works inside a
        Dukovo source tree.";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    New { name: String, language: String },
    Run { open: bool, dry_run: bool },
}

/// Why the command line is wrong: the message goes to the person, with the
/// usage after it.
#[derive(Debug, PartialEq, Eq)]
struct UsageError(String);

/// Reads the command line, without the program's name.
fn parse(args: &[String]) -> Result<Command, UsageError> {
    let wrong = |message: String| Err(UsageError(message));
    let Some((command, rest)) = args.split_first() else {
        return wrong("give a command, `new` or `run`".into());
    };
    match command.as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "new" => parse_new(rest),
        "run" => parse_run(rest),
        other => wrong(format!("`{other}` is not a command; use `new` or `run`")),
    }
}

fn parse_new(args: &[String]) -> Result<Command, UsageError> {
    let mut name = None;
    let mut language = String::from("rust");
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        if arg == "--lang" {
            let Some(value) = rest.next() else {
                return Err(UsageError("--lang needs a language, such as `--lang rust`".into()));
            };
            language.clone_from(value);
        } else if let Some(value) = arg.strip_prefix("--lang=") {
            language = value.to_string();
        } else if arg.starts_with('-') {
            return Err(UsageError(format!("`new` has no option `{arg}`")));
        } else if name.replace(arg.clone()).is_some() {
            return Err(UsageError(format!("`new` takes one name; `{arg}` is a second")));
        }
    }
    match name {
        Some(name) => Ok(Command::New { name, language }),
        None => Err(UsageError("`new` needs the app's name, such as `dukui new counter`".into())),
    }
}

fn parse_run(args: &[String]) -> Result<Command, UsageError> {
    let (mut open, mut dry_run) = (true, false);
    for arg in args {
        match arg.as_str() {
            "--no-open" => open = false,
            "--dry-run" => dry_run = true,
            other => return Err(UsageError(format!("`run` has no argument `{other}`"))),
        }
    }
    Ok(Command::Run { open, dry_run })
}

/// Runs `command` from the folder `here`, and gives the status to end with.
fn execute(command: Command, here: &Path) -> ExitCode {
    match command {
        Command::Help => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Command::New { name, language } => match new::command(here, &name, &language) {
            Ok(folder) => {
                println!("Wrote {}. Next: cd {name}; cargo test; dukui run", folder.display());
                ExitCode::SUCCESS
            }
            Err(new::Refusal::Language(message)) => {
                eprintln!("dukui: {message}");
                ExitCode::from(2)
            }
            Err(new::Refusal::Other(message)) => {
                eprintln!("dukui: {message}");
                ExitCode::FAILURE
            }
        },
        Command::Run { open, dry_run } => run::command(here, open, dry_run),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse(&args) {
        Ok(command) => command,
        Err(UsageError(message)) => {
            eprintln!("dukui: {message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match std::env::current_dir() {
        Ok(here) => execute(command, &here),
        Err(err) => {
            eprintln!("dukui: cannot find the current folder: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn new_takes_a_name_and_the_language_rust_unless_told() {
        assert_eq!(
            parse(&words("new counter")),
            Ok(Command::New { name: "counter".into(), language: "rust".into() })
        );
        assert_eq!(
            parse(&words("new --lang python counter")),
            Ok(Command::New { name: "counter".into(), language: "python".into() })
        );
        assert_eq!(
            parse(&words("new counter --lang=go")),
            Ok(Command::New { name: "counter".into(), language: "go".into() })
        );
    }

    #[test]
    fn new_without_a_name_or_with_two_is_a_mistake() {
        assert!(parse(&words("new")).is_err());
        assert!(parse(&words("new --lang rust")).is_err());
        assert!(parse(&words("new one two")).is_err());
        assert!(parse(&words("new one --lang")).is_err());
        assert!(parse(&words("new one --bless")).is_err());
    }

    #[test]
    fn run_opens_the_app_unless_told_not_to() {
        assert_eq!(parse(&words("run")), Ok(Command::Run { open: true, dry_run: false }));
        assert_eq!(
            parse(&words("run --no-open --dry-run")),
            Ok(Command::Run { open: false, dry_run: true })
        );
        assert!(parse(&words("run --watch")).is_err());
        assert!(parse(&words("run counter")).is_err());
    }

    #[test]
    fn a_missing_or_unknown_command_is_a_mistake() {
        assert!(parse(&[]).is_err());
        assert!(parse(&words("build")).is_err());
        assert_eq!(parse(&words("--help")), Ok(Command::Help));
    }
}
