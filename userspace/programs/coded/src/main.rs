// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! coded as a program (coded(8)): spark(8) starts it at the first connection
//! to its socket, which it hands down as descriptor 3.

#![forbid(unsafe_code)]

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::ExitCode;

use coded::parser::Parser;
use coded::serve::{REST, Service};
use sysapi::fd::{self, handed_down};
use sysapi::signal::{self, Caught};

const USAGE: &str = "usage: coded";

/// What reads the code.
const PARSER: &str = "/system/commands/code-parser";

/// The first descriptor that Spark hands down.
const SOCKET: i32 = 3;

/// Whether SIGTERM came.
static END: Caught = Caught::new();

fn serve() -> io::Result<()> {
    let listener = UnixListener::from(handed_down(SOCKET)?);
    let start = Box::new(|socket: OwnedFd| Parser::start(Path::new(PARSER), &socket));
    Service::new(listener, REST, start)?.until(told_to_end()?).serve()
}

/// What can be read once Spark tells coded to end. The parsers run in domains
/// of their own, so that Spark does not see them: coded ends them first.
fn told_to_end() -> io::Result<OwnedFd> {
    let (told, tells) = fd::pipe()?;
    fd::set_nonblocking(&tells, true)?;
    END.wake_through(tells)?;
    signal::catch(libc::SIGTERM, &END, libc::SA_RESTART)?;
    Ok(told)
}

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("--version") => {
            println!("coded {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Some(_) => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    match serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("coded: {why}: spark(8) starts it, with its socket");
            ExitCode::FAILURE
        }
    }
}
