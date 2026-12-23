// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! desktopd as a program (desktopd(8)): the connection that the window
//! server starts it with, whose desktop it is, and where their things are.
//! What the desktop shows and does is the library's.
//!
//! It ends when its connection does. When a desktop has no taskbar, look
//! first at the system's log: `log desktop windowd desktopd` shows when the
//! window server started it, and what it said.

#![forbid(unsafe_code)]

use std::os::fd::RawFd;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use desktopd::desk::{Desk, Follows};
use desktopd::person::{Person, Places};
use desktopd::{log, panels};
use sysapi::numbered;

const USAGE: &str = "usage: desktopd CONNECTION [plain]";

/// The argument after the connection for a desktop that ended twice at once:
/// what it shows of others may be what ended it.
const PLAIN: &str = "plain";

/// The connection's number and whether the desktop is to do without what
/// may have ended it.
///
/// # Errors
///
/// What is wrong with the command line.
fn arguments(words: &[String]) -> Result<(RawFd, bool), String> {
    let (connection, plain) = match words {
        [connection] => (connection, false),
        [connection, plain] if plain == PLAIN => (connection, true),
        _ => return Err("the window server starts it, with its connection".into()),
    };
    let number = connection.parse();
    Ok((number.map_err(|_| format!("{connection:?} is no descriptor"))?, plain))
}

/// The connection to the window server, and the desktop of the person
/// whose session this is.
fn prepared(connection: RawFd, plain: bool) -> Result<(UnixStream, Desk), String> {
    let connection = numbered::take(connection).map_err(|why| format!("its connection: {why}"))?;
    let (person, home) = Person::mine()?;
    let desk = Desk::new(person, Places::of_the_system(home), Follows::TheSystem);
    Ok((UnixStream::from(connection), if plain { desk.plain() } else { desk }))
}

fn main() -> ExitCode {
    log::keep_faults();
    let words: Vec<String> = std::env::args().skip(1).collect();
    let (connection, plain) = match arguments(&words) {
        Ok(given) => given,
        Err(why) => {
            eprintln!("desktopd: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (connection, desk) = match prepared(connection, plain) {
        Ok(prepared) => prepared,
        Err(why) => {
            log::say(&why);
            return ExitCode::FAILURE;
        }
    };
    // It runs until the connection ends.
    match panels::desktop(desk).launch_as_desktop(connection) {
        Ok(()) => ExitCode::SUCCESS,
        // The system's log has it already.
        Err(why) => {
            eprintln!("desktopd: {why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_takes_its_connection_and_whether_it_shows_all() {
        let given = |words: &[&str]| {
            arguments(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>()).ok()
        };
        assert_eq!(given(&["3"]), Some((3, false)));
        assert_eq!(given(&["3", "plain"]), Some((3, true)));
        for wrong in [&[][..], &["x"], &["3", "fancy"], &["3", "plain", "4"]] {
            assert_eq!(given(wrong), None, "{wrong:?}");
        }
    }
}
