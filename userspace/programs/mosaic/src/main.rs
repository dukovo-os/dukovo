// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `mosaic` command: Mine Mosaic, a mine-finding puzzle in a window
//! of the desktop (mosaic(6)).
//!
//! The program reads its command line, loads its records from its own
//! folder, and hands a [`mosaic::desktop::Mosaic`] to
//! `game_kit::window::run`. Standard error holds what went wrong: a
//! records file that was set aside, a save that failed, no desktop. When
//! the program does not start, look there first.

#![forbid(unsafe_code)]

use std::process::ExitCode;
use std::time::Instant;

use game_kit::random::Random;
use game_kit::scores::Store;
use game_kit::window::{self, Failed, Setup};
use mosaic::desktop::{Mosaic, set_aside_words, today};
use mosaic::paint::{LEAST_HEIGHT, LEAST_WIDTH, window_size};
use mosaic::play::Play;
use mosaic::records::{self, Records};

const USAGE: &str = "usage: mosaic [--seed NUMBER]\n       mosaic --version | --help";

/// What the command line asks for.
#[derive(Debug, Eq, PartialEq)]
enum Command {
    /// Play, with boards laid the same way each time if there is a seed.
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
            println!("mosaic {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(Command::Help) => {
            println!(
                "{USAGE}\n\nPlays Mine Mosaic, a mine-finding puzzle, in a window of the desktop.\nSee mosaic(6)."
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
            eprintln!("mosaic: {error}");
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
            eprintln!("mosaic: the times could not be read: {error}");
            Records::default()
        }
    };
    let random = match seed {
        Some(seed) => Random::seeded(seed),
        None => match Random::from_system() {
            Ok(random) => random,
            Err(error) => {
                eprintln!("mosaic: no random numbers: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let mut play = Play::new(records, random, (LEAST_WIDTH, LEAST_HEIGHT), Instant::now(), today());
    // The window opens at the size that fits the board of the last
    // choices, which is known only once the board is made.
    let size = window_size(play.board().shape());
    let setup = Setup {
        app_id: "org.dukovo.mosaic",
        title: "Mine Mosaic",
        size,
        least: (LEAST_WIDTH, LEAST_HEIGHT),
    };
    play.resize(size.0, size.1);
    let mut mosaic = Mosaic::new(play, store);
    match window::run(setup, &mut mosaic) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failed::NoDesktop(why)) => {
            eprintln!("mosaic needs the desktop: {why}");
            ExitCode::FAILURE
        }
        Err(failed) => {
            eprintln!("mosaic: {failed}");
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
