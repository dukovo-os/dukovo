// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `meander` command: Meander, a snake game in a window of the
//! desktop (meander(6)).
//!
//! The program reads its command line, loads its records from its own
//! folder, and hands a [`meander::desktop::Meander`] to
//! `game_kit::window::run`. Standard error holds what went wrong: a
//! records file that was set aside, a save that failed, no desktop. When
//! the program does not start, look there first.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use game_kit::random::Random;
use game_kit::scores::Store;
use game_kit::window::{self, Failed, Setup};
use meander::desktop::{Meander, set_aside_words};
use meander::paint;
use meander::play::Play;
use meander::records::{self, Records};

const USAGE: &str = "usage: meander [--seed NUMBER]\n       meander --version | --help";

/// What the command line asks for.
#[derive(Debug, Eq, PartialEq)]
enum Command {
    /// Play, with food that falls the same way each time if there is a
    /// seed.
    Play { seed: Option<u64> },
    /// Print the version.
    Version,
    /// Print how to use the command.
    Help,
}

/// Reads the arguments after the command's name; `None` when they are not
/// ones the command takes.
fn parse(args: impl IntoIterator<Item = String>) -> Option<Command> {
    let mut args = args.into_iter();
    let Some(first) = args.next() else { return Some(Command::Play { seed: None }) };
    let command = match first.as_str() {
        "--version" => Command::Version,
        "--help" => Command::Help,
        "--seed" => Command::Play { seed: Some(args.next()?.parse().ok()?) },
        _ => return None,
    };
    args.next().is_none().then_some(command)
}

fn main() -> ExitCode {
    match parse(std::env::args().skip(1)) {
        Some(Command::Play { seed }) => play(seed),
        Some(Command::Version) => {
            println!("meander {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(Command::Help) => {
            println!(
                "{USAGE}\n\nPlays Meander, a snake game, in a window of the desktop.\nSee meander(6)."
            );
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Plays until the window closes.
fn play(seed: Option<u64>) -> ExitCode {
    let store = match Store::at_home(records::FILE_NAME) {
        Ok(store) => store,
        Err(error) => {
            eprintln!("meander: {error}");
            return ExitCode::FAILURE;
        }
    };
    let records = match store.load::<Records>() {
        Ok(loaded) => {
            if let Some(path) = loaded.set_aside {
                eprintln!("{}", set_aside_words(&path));
            }
            loaded.records
        }
        Err(error) => {
            eprintln!("meander: the scores could not be read: {error}");
            Records::default()
        }
    };
    let random = match seed {
        Some(seed) => Random::seeded(seed),
        None => match Random::from_system() {
            Ok(random) => random,
            Err(error) => {
                eprintln!("meander: no random numbers: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let setup = Setup {
        app_id: "org.dukovo.meander",
        title: "Meander",
        size: paint::INITIAL_SIZE,
        least: paint::LEAST_SIZE,
    };
    let mut meander = Meander::new(Play::new(random, records), store);
    match window::run(setup, &mut meander) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failed::NoDesktop(why)) => {
            eprintln!("meander needs the desktop: {why}");
            ExitCode::FAILURE
        }
        Err(failed) => {
            eprintln!("meander: {failed}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> Option<Command> {
        parse(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn no_arguments_play_with_a_random_seed() {
        assert_eq!(parsed(&[]), Some(Command::Play { seed: None }));
    }

    #[test]
    fn a_seed_is_a_number() {
        assert_eq!(parsed(&["--seed", "7"]), Some(Command::Play { seed: Some(7) }));
        assert_eq!(parsed(&["--seed", "seven"]), None);
        assert_eq!(parsed(&["--seed"]), None);
        assert_eq!(parsed(&["--seed", "-1"]), None);
    }

    #[test]
    fn version_and_help_stand_alone() {
        assert_eq!(parsed(&["--version"]), Some(Command::Version));
        assert_eq!(parsed(&["--help"]), Some(Command::Help));
        assert_eq!(parsed(&["--help", "--version"]), None);
    }

    #[test]
    fn anything_else_is_refused() {
        assert_eq!(parsed(&["--text"]), None);
        assert_eq!(parsed(&["play"]), None);
        assert_eq!(parsed(&["--seed", "7", "extra"]), None);
    }
}
