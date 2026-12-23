// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `wire-times`: starts a program with a relay between it and the window
//! server, and when it ends says how long each kind of input it got took to
//! be answered, in the form of `dukui-speed`'s reports:
//!
//! ```text
//! SPEED key wire_p50 1200000 ns
//! SPEED key wire_p99 2500000 ns
//! SPEED key answered 40 times
//! SPEED key unanswered 0 times
//! SPEED key dropped 1 times
//! ```
//!
//! A mistake in the command line ends with status 2, a failure to start with
//! status 1, and otherwise the program's own status is the one of
//! `wire-times`.
#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use wire_times::{Answers, Input, Passed, Relay, answers, sizes};

const USAGE: &str = "\
Usage: wire-times [--server PATH] -- PROGRAM [ARGUMENT...]

Runs PROGRAM with a relay between it and the window server, and when it ends
prints how long its keys, pointer motions, wheel steps and new sizes took to
be answered by a frame.

  --server PATH  the window server's socket; without it, the one
                 WAYLAND_DISPLAY names";

/// How long the program's connections have to close after it ended, when
/// something it started holds one.
const CLOSING: Duration = Duration::from_secs(2);

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Help,
    Run { server: Option<PathBuf>, program: OsString, arguments: Vec<OsString> },
}

/// Reads the command line, without the program's name.
fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Asked, String> {
    let mut server = None;
    loop {
        let Some(arg) = args.next() else {
            return Err("give the program to run, after `--`".into());
        };
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(Asked::Help),
            Some("--server") => {
                server = Some(args.next().ok_or("--server needs the socket's path")?.into());
            }
            Some("--") => break,
            _ => return Err(format!("`{}` is not expected before `--`", arg.display())),
        }
    }
    let program = args.next().ok_or("`--` needs a program after it")?;
    Ok(Asked::Run { server, program, arguments: args.collect() })
}

/// The window server's socket as libwayland finds it, from the values of
/// `WAYLAND_DISPLAY` and `XDG_RUNTIME_DIR`.
fn server_socket(display: Option<OsString>, runtime: Option<OsString>) -> Result<PathBuf, String> {
    let display = PathBuf::from(display.unwrap_or_else(|| "wayland-0".into()));
    if display.is_absolute() {
        return Ok(display);
    }
    let runtime = runtime.ok_or("XDG_RUNTIME_DIR is not set; give --server")?;
    Ok(Path::new(&runtime).join(display))
}

/// The lines for what passed: each kind of input that was seen.
fn report(passed: &[Passed]) -> Vec<String> {
    let kinds = [
        ("key", answers(passed, Input::Key)),
        ("motion", answers(passed, Input::Motion)),
        ("wheel", answers(passed, Input::Wheel)),
        ("size", sizes(passed)),
    ];
    let mut lines = Vec::new();
    for (kind, answers) in kinds {
        if answers == Answers::default() {
            continue;
        }
        if let Some(spread) = answers.spread() {
            lines.push(format!("SPEED {kind} wire_p50 {} ns", spread.median.as_nanos()));
            lines.push(format!("SPEED {kind} wire_p99 {} ns", spread.p99.as_nanos()));
        }
        lines.push(format!("SPEED {kind} answered {} times", answers.times.len()));
        lines.push(format!("SPEED {kind} unanswered {} times", answers.unanswered));
        lines.push(format!("SPEED {kind} dropped {} times", answers.dropped));
    }
    lines
}

/// Runs the program through a relay to `server`, prints its times and
/// returns its status.
fn run(server: &Path, program: &OsString, arguments: &[OsString]) -> Result<u8, String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    // A relative path, as an empty value gives, would be read by the app
    // against XDG_RUNTIME_DIR.
    let folder = runtime.filter(|folder| folder.is_absolute()).unwrap_or_else(std::env::temp_dir);
    let socket = folder.join(format!("wire-times-{}", std::process::id()));
    let relay = Relay::start(&socket, server)
        .map_err(|why| format!("cannot listen at {}: {why}", socket.display()))?;
    let status = Command::new(program)
        .args(arguments)
        .env("WAYLAND_DISPLAY", &socket)
        // A connection handed down would go around the relay.
        .env_remove("WAYLAND_SOCKET")
        .status()
        .map_err(|why| format!("cannot run {}: {why}", program.display()))?;
    relay.wait_gone(CLOSING);
    let mut out = io::stdout().lock();
    for line in report(&relay.take()) {
        writeln!(out, "{line}").map_err(|why| format!("cannot write the times: {why}"))?;
    }
    // A program that a signal ended has no status of its own.
    Ok(status.code().and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

fn main() -> ExitCode {
    let (server, program, arguments) = match parse(std::env::args_os().skip(1)) {
        Ok(Asked::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Run { server, program, arguments }) => (server, program, arguments),
        Err(why) => {
            eprintln!("wire-times: {why}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let env = std::env::var_os;
    let ran = server
        .map_or_else(|| server_socket(env("WAYLAND_DISPLAY"), env("XDG_RUNTIME_DIR")), Ok)
        .and_then(|server| run(&server, &program, &arguments));
    match ran {
        Ok(status) => ExitCode::from(status),
        Err(why) => {
            eprintln!("wire-times: {why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire_times::What;

    fn words(line: &str) -> impl Iterator<Item = OsString> {
        line.split_whitespace().map(OsString::from)
    }

    #[test]
    fn the_command_line_names_the_program_after_two_dashes() {
        assert_eq!(parse(words("--help")), Ok(Asked::Help));
        let run = |server: Option<&str>| Asked::Run {
            server: server.map(PathBuf::from),
            program: "app".into(),
            arguments: vec!["--server".into(), "--".into()],
        };
        assert_eq!(parse(words("-- app --server --")), Ok(run(None)));
        assert_eq!(parse(words("--server /w -- app --server --")), Ok(run(Some("/w"))));
        for wrong in ["", "app", "--", "--server", "--server /w app"] {
            assert!(parse(words(wrong)).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn the_window_servers_socket_is_found_as_libwayland_does() {
        let some = |text: &str| Some(OsString::from(text));
        assert_eq!(server_socket(None, some("/run/u")), Ok("/run/u/wayland-0".into()));
        assert_eq!(server_socket(some("w-1"), some("/run/u")), Ok("/run/u/w-1".into()));
        assert_eq!(server_socket(some("/s/w"), None), Ok("/s/w".into()));
        assert!(server_socket(some("w-1"), None).is_err());
    }

    #[test]
    fn a_line_is_printed_for_each_kind_of_input_seen() {
        let at = |ms: u64, what| Passed { at_ns: ms * 1_000_000, app: 1, what };
        let drew = What::Commit { surface: 1, pixels: true, acked: None };
        let passed = [
            at(1000, What::Key { code: 30, pressed: true }),
            at(1002, drew),
            at(2000, What::Wheel),
        ];
        assert_eq!(
            report(&passed),
            [
                "SPEED key wire_p50 2000000 ns",
                "SPEED key wire_p99 2000000 ns",
                "SPEED key answered 1 times",
                "SPEED key unanswered 0 times",
                "SPEED key dropped 0 times",
                "SPEED wheel answered 0 times",
                "SPEED wheel unanswered 1 times",
                "SPEED wheel dropped 0 times",
            ]
        );
        assert_eq!(report(&[]), [""; 0]);
    }
}
