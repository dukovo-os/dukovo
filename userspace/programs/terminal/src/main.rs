// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Dukovo's terminal (terminal(1), ADRs 0860 to 0865).

#![forbid(unsafe_code)]

mod access;
mod boxes;
mod clipboard;
mod desktop;
mod keys;
mod label;
mod lines;
mod mouse;
mod notice;
mod paint;
mod palette;
mod pane;
mod paste;
mod pixels;
mod run;
mod seat;
mod select;
mod shell;
mod strip;
mod tab;
mod text;
mod window;

use std::ffi::OsString;
use std::process::ExitCode;

use crate::run::Terminal;
use crate::shell::Launch;

const USAGE: &str = "usage: terminal [--stay] [COMMAND [ARGUMENT...]]";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// The terminal, whose first tab runs this.
    Run(Launch),
    /// The terminal for a place of an app's window, as the window server has
    /// it started.
    Pane,
    /// How the terminal is used.
    Help,
    /// Which terminal this is.
    Version,
}

/// Reads the command line `words`, the program's name left off: an
/// option of the terminal's own, or the command its first tab runs in
/// place of the shell, with its arguments. `--stay` keeps that tab once
/// the command ended. `--` ends the terminal's options, for a command whose
/// name starts with a dash. `--pane` stands alone: which folder such a
/// terminal opens in comes from the window server.
///
/// # Errors
///
/// The option the terminal does not know, or `--stay` with no command.
fn read(words: Vec<OsString>) -> Result<Asked, String> {
    if words == ["--pane"] {
        return Ok(Asked::Pane);
    }
    let mut command = words;
    let stays = command.first().is_some_and(|word| word == "--stay");
    if stays {
        command.remove(0);
    }
    match command.first().map(|word| word.to_string_lossy().into_owned()).as_deref() {
        Some("--help" | "-h") => return Ok(Asked::Help),
        Some("--version") => return Ok(Asked::Version),
        Some("--") => drop(command.remove(0)),
        Some(option) if option.starts_with('-') => return Err(format!("unknown option {option}")),
        _ => {}
    }
    let command = (!command.is_empty()).then_some(command);
    if stays && command.is_none() {
        return Err("--stay needs a command".to_owned());
    }
    Ok(Asked::Run(Launch { command, folder: None, stays }))
}

fn main() -> ExitCode {
    let started = match read(std::env::args_os().skip(1).collect()) {
        Ok(Asked::Run(launch)) => Terminal::start(&launch),
        Ok(Asked::Pane) => Terminal::start_in_pane(),
        Ok(Asked::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Version) => {
            println!("terminal {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            eprintln!("terminal: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match started.and_then(|mut terminal| terminal.run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("terminal: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_command_line_names_what_the_first_tab_runs() {
        assert_eq!(read(words(&[])), Ok(Asked::Run(Launch::default())));
        let top = Launch { command: Some(words(&["top", "-d", "1"])), ..Launch::default() };
        assert_eq!(read(words(&["top", "-d", "1"])), Ok(Asked::Run(top)));
        // After `--` nothing is the terminal's own.
        let dashed = Launch { command: Some(words(&["--help"])), ..Launch::default() };
        assert_eq!(read(words(&["--", "--help"])), Ok(Asked::Run(dashed)));
        assert_eq!(read(words(&["--"])), Ok(Asked::Run(Launch::default())));
    }

    #[test]
    fn a_command_s_tab_stays_where_that_is_asked() {
        let command = Some(words(&["ls", "--stay"]));
        let stays = Launch { command, stays: true, ..Launch::default() };
        for line in [&["--stay", "ls", "--stay"][..], &["--stay", "--", "ls", "--stay"]] {
            assert_eq!(read(words(line)), Ok(Asked::Run(stays.clone())), "{line:?}");
        }
        let none = Err("--stay needs a command".to_owned());
        assert_eq!(read(words(&["--stay"])), none);
        assert_eq!(read(words(&["--stay", "--"])), none);
    }

    #[test]
    fn the_terminals_own_options_come_first() {
        assert_eq!(read(words(&["--help"])), Ok(Asked::Help));
        assert_eq!(read(words(&["-h", "top"])), Ok(Asked::Help));
        assert_eq!(read(words(&["--version"])), Ok(Asked::Version));
        assert_eq!(read(words(&["--wide"])), Err("unknown option --wide".to_owned()));
        assert_eq!(read(words(&["--pane"])), Ok(Asked::Pane));
        assert_eq!(read(words(&["--pane", "top"])), Err("unknown option --pane".to_owned()));
    }
}
