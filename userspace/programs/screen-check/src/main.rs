// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The check of the screens by eye as a program (screen-check(8)): the
//! command line. What the program does is the library's.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use screen_check::Outcome;
use screen_check::desktop::Desktop;

const USAGE: &str = "usage: screen-check [SCREEN...]\n       screen-check --list";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// The check of the screens named, or of every screen.
    Check(Vec<String>),
    /// The screens' names and sizes.
    List,
    /// How the program is used.
    Help,
    /// Which program this is.
    Version,
}

/// Reads the command line `words`, the program's name left off.
///
/// # Errors
///
/// What is wrong with it.
fn read(words: &[String]) -> Outcome<Asked> {
    match words {
        [option] if option == "--help" || option == "-h" => Ok(Asked::Help),
        [option] if option == "--version" => Ok(Asked::Version),
        [option] if option == "--list" => Ok(Asked::List),
        _ => match words.iter().find(|word| word.starts_with('-')) {
            Some(option) => Err(format!("{option} is no option, or takes nothing with it")),
            None => Ok(Asked::Check(words.to_vec())),
        },
    }
}

/// Lists the screens.
///
/// # Errors
///
/// When there is no desktop.
fn list() -> Outcome {
    for (name, (width, height)) in Desktop::connect()?.screens() {
        println!("{name} {width}x{height}");
    }
    Ok(())
}

/// Checks the screens `named`, or every screen, and prints how each
/// one's check ended.
///
/// # Errors
///
/// When there is no desktop, a screen named is not there, or the
/// window server went away.
fn check(named: &[String]) -> Outcome {
    screen_check::check(&mut Desktop::connect()?, named, |line| println!("{line}"))
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let done = match read(&words) {
        Ok(Asked::Check(named)) => check(&named),
        Ok(Asked::List) => list(),
        Ok(Asked::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Version) => {
            println!("screen-check {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            eprintln!("screen-check: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("screen-check: {why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn the_command_line_names_screens_or_asks_for_their_list() {
        assert_eq!(read(&[]), Ok(Asked::Check(Vec::new())));
        assert_eq!(read(&words("DP-1 HDMI-A-1")), Ok(Asked::Check(words("DP-1 HDMI-A-1"))));
        assert_eq!(read(&words("--list")), Ok(Asked::List));
        assert_eq!(read(&words("--help")), Ok(Asked::Help));
        assert_eq!(read(&words("-h")), Ok(Asked::Help));
        assert_eq!(read(&words("--version")), Ok(Asked::Version));
        assert!(read(&words("--list DP-1")).is_err());
        assert!(read(&words("DP-1 --fast")).unwrap_err().starts_with("--fast is no option"));
    }
}
