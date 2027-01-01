// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Meander in a terminal, on a console or over SSH: the same rules, choices,
//! results and game under way as in the window.
//!
//! - `text/app.rs` is the state, and what keys and due moves do to it.
//! - `text/draw.rs` draws each page on a `text/screen.rs` of cells, which
//!   tests compare with the files in `text/screens/`.
//! - `text/plain.rs` is the game in lines, for a screen reader.
//! - `text/terminal.rs` alone talks to the terminal, and `text/input.rs` reads
//!   its bytes as keys.
//!
//! When a page looks wrong, draw it in a test. When the terminal does, look
//! at `text/terminal.rs`: what is put back, and on which signal.

mod app;
mod draw;
mod input;
mod plain;
mod screen;
mod terminal;

#[cfg(test)]
mod tests;

use std::io::{self, BufRead, BufReader, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, SystemTime};

use dukui::i18n::Translations;
use dukui::t;

pub use app::{App, Due, Key};
pub use screen::{Glyph, Paint, Screen};

use crate::kept::APP_ID;

/// How often the game looks whether the other place asked for it.
const SECOND: Duration = Duration::from_secs(1);

/// What the arguments ask for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Play { plain: bool, seed: Option<u64> },
    Help,
    Version,
}

fn asked(arguments: impl IntoIterator<Item = String>) -> Result<Asked, dukui::Text> {
    let (mut plain, mut seed) = (false, None);
    let mut arguments = arguments.into_iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--text" => {}
            "--plain" => plain = true,
            "--help" => return Ok(Asked::Help),
            "--version" => return Ok(Asked::Version),
            "--seed" => {
                let number = arguments.next().and_then(|number| number.parse().ok());
                seed = Some(number.ok_or_else(|| t!("term-bad-seed"))?);
            }
            _ => return Err(t!("term-unknown", argument = argument)),
        }
    }
    Ok(Asked::Play { plain, seed })
}

/// Whether `arguments`, without the program's name, are for the game in a
/// terminal: any of them is, since the window takes none.
#[must_use]
pub fn is_asked_for(arguments: &[String]) -> bool {
    !arguments.is_empty()
}

/// Plays in the terminal as `arguments`, without the program's name, ask.
pub fn play(arguments: impl IntoIterator<Item = String>) -> ExitCode {
    let words = Translations::of_person();
    let (plain, seed) = match asked(arguments) {
        Ok(Asked::Play { plain, seed }) => (plain, seed),
        Ok(Asked::Help) => return told(&words.format_plain(&t!("term-usage"))),
        Ok(Asked::Version) => {
            return told(concat!("meander ", env!("CARGO_PKG_VERSION")));
        }
        Err(why) => {
            complain(&words.format_plain(&why));
            return ExitCode::from(2);
        }
    };
    let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    let dumb = std::env::var_os("TERM").is_some_and(|term| term == "dumb");
    if !plain && (!terminal || dumb) {
        complain(&words.format_plain(&t!("term-needs")));
        return ExitCode::FAILURE;
    }
    let folder = match dukui::app::data_folder_of(APP_ID) {
        Ok(folder) => folder,
        Err(error) => return failed(&error),
    };
    // Any number does for a garden nobody asked to see again.
    let seed = seed.unwrap_or_else(|| {
        let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
        since.map_or(0, |since| since.as_nanos() as u64)
    });
    let mut app = App::new(folder, words, dukui::system::today(), seed);
    let played = if plain {
        lines(&mut app, BufReader::new(io::stdin()), &mut io::stdout().lock())
    } else {
        // As https://no-color.org asks: set and not empty.
        let colored = std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty());
        terminal::run(&mut app, colored)
    };
    match played {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => failed(&error),
    }
}

fn told(line: &str) -> ExitCode {
    // A closed pipe wants no more.
    let _ = writeln!(io::stdout(), "{line}");
    ExitCode::SUCCESS
}

fn complain(line: &str) {
    // A terminal that has gone takes no complaint, and nobody is left to
    // tell it to.
    let _ = writeln!(io::stderr(), "{line}");
}

fn failed(error: &dyn std::fmt::Display) -> ExitCode {
    complain(&format!("meander: {error}"));
    ExitCode::FAILURE
}

/// The game in lines, until `quit` or the end of the input, keeping the game
/// either way. Between two lines it still lets go of the game when the window
/// asks for it.
fn lines(
    app: &mut App,
    input: impl BufRead + Send + 'static,
    out: &mut impl Write,
) -> io::Result<()> {
    for line in app.greet() {
        writeln!(out, "{line}")?;
    }
    out.flush()?;
    let (sender, heard) = mpsc::channel();
    thread::spawn(move || {
        for line in input.lines() {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    loop {
        let line = match heard.recv_timeout(SECOND) {
            Ok(line) => line?,
            Err(RecvTimeoutError::Timeout) => {
                if let Some(told) = app.look() {
                    writeln!(out, "{told}")?;
                    out.flush()?;
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let (answer, goes_on) = app.command(&line);
        for line in answer {
            writeln!(out, "{line}")?;
        }
        out.flush()?;
        if !goes_on {
            return Ok(());
        }
    }
    app.keep();
    Ok(())
}
