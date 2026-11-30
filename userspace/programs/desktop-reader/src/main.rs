// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's screen reader as a program (desktop-reader(8)): the
//! command line, and the connection the window server handed down. What
//! the reader does is the library's.

#![forbid(unsafe_code)]

use std::os::fd::RawFd;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

const USAGE: &str = "usage: desktop-reader DESCRIPTOR";

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    /// The reader, on the connection that is open as this descriptor.
    Read(RawFd),
    /// How the reader is used.
    Help,
    /// Which reader this is.
    Version,
}

/// Reads the command line `words`, the program's name left off.
///
/// # Errors
///
/// What is wrong with it.
fn read(words: &[String]) -> Result<Asked, String> {
    match words {
        [option] if option == "--help" || option == "-h" => Ok(Asked::Help),
        [option] if option == "--version" => Ok(Asked::Version),
        [number] => match number.parse::<RawFd>() {
            Ok(number) => Ok(Asked::Read(number)),
            Err(_) => Err(format!("{number} is no descriptor's number")),
        },
        [] => Err("the window server starts the reader, with its connection".to_owned()),
        _ => Err("too many arguments".to_owned()),
    }
}

/// Reads the desktop on the connection that is open as the descriptor
/// `number`, until the window server ends it.
///
/// # Errors
///
/// Why the reader could not start, or that the window server is gone.
fn run(number: RawFd) -> Result<(), String> {
    let handed = sysapi::fd::handed_down(number)
        .map_err(|error| format!("descriptor {number} is no connection handed down: {error}"))?;
    desktop_reader::read_desktop(UnixStream::from(handed))
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let number = match read(&words) {
        Ok(Asked::Read(number)) => number,
        Ok(Asked::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Version) => {
            println!("desktop-reader {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            eprintln!("desktop-reader: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(number) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("desktop-reader: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_the_number_of_the_connection_handed_down() {
        let words =
            |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        assert_eq!(read(&words(&["5"])), Ok(Asked::Read(5)));
        assert_eq!(read(&words(&["--help"])), Ok(Asked::Help));
        assert_eq!(read(&words(&["-h"])), Ok(Asked::Help));
        assert_eq!(read(&words(&["--version"])), Ok(Asked::Version));
        assert!(read(&words(&[])).is_err());
        assert!(read(&words(&["five"])).is_err());
        assert!(read(&words(&["5", "6"])).is_err());
    }
}
