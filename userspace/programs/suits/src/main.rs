// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `suits` command: Suit Yourself, four solitaire games in a window of
//! the desktop (suits(6)).
//!
//! The program reads its command line, loads its statistics and the game
//! left under way from its own folder, and hands a
//! [`suits::desktop::Suits`] to `game_kit::window::run`. Standard error
//! holds what went wrong: a file that was set aside, a save that failed, no
//! desktop. When the program does not start, look there first.

#![forbid(unsafe_code)]

use std::process::ExitCode;
use std::time::Instant;

use game_kit::random::Random;
use game_kit::scores::Store;
use game_kit::window::{self, Failed, Setup};
use suits::desktop::{Suits, set_aside_words};
use suits::layout::{MIN_HEIGHT, MIN_WIDTH, WINDOW_HEIGHT, WINDOW_WIDTH};
use suits::play::Play;
use suits::records::{self, Records, Saved};

const USAGE: &str = "usage: suits [--seed NUMBER]\n       suits --version | --help";

/// What the command line asks for.
#[derive(Debug, Eq, PartialEq)]
enum Command {
    /// Play, with the first deal shuffled from a seed if there is one.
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
            println!("suits {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some(Command::Help) => {
            println!(
                "{USAGE}\n\nPlays Suit Yourself, four solitaire games, in a window of the desktop.\nSee suits(6)."
            );
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// Loads what `store` keeps, telling standard error of a file that was set
/// aside or could not be read, and falls back to the defaults.
fn load<R: game_kit::scores::Records>(store: &Store, what: &str) -> R {
    match store.load::<R>() {
        Ok(loaded) => {
            if let Some(path) = loaded.set_aside {
                eprintln!("{}", set_aside_words(&path));
            }
            loaded.records
        }
        Err(error) => {
            eprintln!("suits: the {what} could not be read: {error}");
            R::default()
        }
    }
}

/// Plays until the window closes.
fn play(seed: Option<u64>) -> ExitCode {
    let open = |name| match Store::at_home(name) {
        Ok(store) => Some(store),
        Err(error) => {
            eprintln!("suits: {error}");
            None
        }
    };
    let (Some(stats), Some(games)) = (open(records::STATS_FILE), open(records::GAME_FILE)) else {
        return ExitCode::FAILURE;
    };
    let records: Records = load(&stats, "statistics");
    let saved: Saved = load(&games, "saved game");
    let random = match seed {
        Some(seed) => Random::seeded(seed),
        None => match Random::from_system() {
            Ok(random) => random,
            Err(error) => {
                eprintln!("suits: no random numbers: {error}");
                return ExitCode::FAILURE;
            }
        },
    };
    let setup = Setup {
        app_id: "org.dukovo.suits",
        title: "Suit Yourself",
        size: (WINDOW_WIDTH, WINDOW_HEIGHT),
        least: (MIN_WIDTH, MIN_HEIGHT),
    };
    let opening = (WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32);
    let play = Play::new(records, saved.game, random, seed, opening);
    let mut suits = Suits::new(play, stats, games, Instant::now());
    match window::run(setup, &mut suits) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failed::NoDesktop(why)) => {
            eprintln!("suits needs the desktop: {why}");
            ExitCode::FAILURE
        }
        Err(failed) => {
            eprintln!("suits: {failed}");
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
