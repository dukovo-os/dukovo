// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! actions(1): the command through which AI clients, scripts and the person
//! reach actionsd(8).
//!
//! It holds no rule of its own. actionsd names whoever runs it from the
//! kernel's report of the connection (ADR 1045), so what a request may do
//! is decided there. `actions mcp` passes bytes both ways without reading
//! them ([`relay`]), `actions call` makes one call ([`call`]), `actions data`
//! asks for a run of bundle(1)'s ([`data`]), `actions box` makes a box and
//! hands it to bundle(1), which builds it ([`boxed`]), and the rest are the
//! person's own requests ([`person`]).

#![forbid(unsafe_code)]

mod args;
mod boxed;
mod call;
mod data;
mod desktop;
mod person;
mod relay;

use std::fs::File;
use std::io::{self, IsTerminal as _, Write as _};
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

use actions::Greeting;
use sysapi::fd::{Standard, take_standard};

use crate::args::{Asked, USAGE};

fn main() -> ExitCode {
    let asked = match args::read(std::env::args_os().skip(1)) {
        Ok(asked) => asked,
        Err(why) => {
            eprintln!("actions: {why}\nTry 'actions --help' for more information.");
            return ExitCode::from(2);
        }
    };
    match run(asked) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("actions: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(asked: Asked) -> Result<ExitCode, String> {
    match asked {
        Asked::Help => write_out(USAGE),
        Asked::Version => write_out(&format!("actions {}\n", env!("CARGO_PKG_VERSION"))),
        Asked::Mcp { plugin } => mcp(plugin),
        Asked::Call { tool, arguments, text } => {
            let stream = greeted(&Greeting::Call)?;
            let answer = call::call(stream, &tool, arguments)?;
            let terminal = io::stdout().is_terminal();
            match call::shown(&answer, text, terminal) {
                Ok(said) => write_out(&said),
                Err(why) => Err(why),
            }
        }
        Asked::Data { run } => {
            // The reason goes to whoever asked, who has no use for where
            // the desktop would be.
            let stream = greeted(&Greeting::Data(run)).map_err(|_| actions::NO_CARD)?;
            data::answer(stream, io::stdin()).map(|()| ExitCode::SUCCESS)
        }
        Asked::Box(asked) => boxed::run(asked),
        Asked::Person { request, json, wait } => {
            let asked = greeted(&Greeting::Manage).and_then(|stream| {
                let out = io::stdout();
                let terminal = out.is_terminal();
                person::ask(stream, &request, json, terminal, &mut out.lock())
            });
            if !wait {
                return asked.map(|()| ExitCode::SUCCESS);
            }
            // The window goes with this program, so why it failed is said
            // before the wait too.
            if let Err(why) = &asked {
                eprintln!("actions: {why}");
            }
            eprintln!("Press any key to close.");
            person::wait_for_key(io::stdin())
                .map_err(|err| format!("cannot wait for a key: {err}"))?;
            Ok(if asked.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
        }
    }
}

/// Writes `text` to standard output. A reader that went away, as `head`
/// does, is no failure.
fn write_out(text: &str) -> Result<ExitCode, String> {
    match io::stdout().write_all(text.as_bytes()) {
        Err(err) if err.kind() != io::ErrorKind::BrokenPipe => Err(format!("cannot write: {err}")),
        _ => Ok(ExitCode::SUCCESS),
    }
}

/// A connection to the desktop's actionsd that has said what it is.
fn greeted(greeting: &Greeting) -> Result<UnixStream, String> {
    let mut stream = desktop::connect()?;
    stream
        .write_all(greeting.line().as_bytes())
        .map_err(|err| format!("actionsd does not take the connection: {err}"))?;
    Ok(stream)
}

/// `actions mcp`.
fn mcp(plugin: Option<String>) -> Result<ExitCode, String> {
    let stream = greeted(&plugin.map_or(Greeting::Mcp, Greeting::Plugin))?;
    let take = |which| {
        take_standard(which).map(File::from).map_err(|err| format!("no standard stream: {err}"))
    };
    let (input, output) = (take(Standard::Input)?, take(Standard::Output)?);
    match relay::relay(input, output, &stream) {
        Ok(relay::Ended::Client) => Ok(ExitCode::SUCCESS),
        Ok(relay::Ended::Service) => Err("actionsd closed the connection".into()),
        Err(err) => Err(format!("the connection failed: {err}")),
    }
}
