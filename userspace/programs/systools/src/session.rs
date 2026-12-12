// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! session(1): asks sessiond(8), the graphical sign-in, about the screen
//! session it is run from, locks it, switches to another person or signs
//! it out, and lists every screen session or ends one (root). It writes
//! one request line to sessiond's socket and reads one answer line, `ok`
//! with a text or `no` with the reason, as the authd clients do.
//!
//! `session guest on` and `off` (root) ask authd(8) itself, which makes
//! and removes the guest's account and erases its sessions (ADR 1126),
//! so that they work whether sessiond runs or not.
//!
//! When it fails, `service status sessiond` says whether sessiond runs
//! and what its log says.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

use accounts::request::{Answer, Request};
use serde::Serialize;

use crate::args::Args;
use crate::util::{self, Fail, fail, usage};

/// Where sessiond answers.
const SOCKET: &str = "/system/live/sessiond/socket";

/// What the usage line says.
const USAGE: &str = "usage: session [lock | switch | sign-out | list [--json] | end NUMBER | guest \
                     on | guest off [--now] | settings ...]";

/// How a time is written in the table, in local time.
const TIME_FORMAT: &str = "%Y-%m-%d %H:%M";

/// What a person asked of sessiond.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    /// The state of the session it is run from.
    State,
    /// Lock that session.
    Lock,
    /// Switch to another person.
    Switch,
    /// Sign that session out.
    SignOut,
    /// List every screen session, as JSON if `json`.
    List { json: bool },
    /// End the screen session with this number.
    End(u64),
}

impl Command {
    /// The command in `words`, the arguments after `session`.
    fn parse(words: &[String]) -> Result<Command, String> {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        match words[..] {
            [] => Ok(Command::State),
            ["lock"] => Ok(Command::Lock),
            ["switch"] => Ok(Command::Switch),
            ["sign-out"] => Ok(Command::SignOut),
            ["list"] => Ok(Command::List { json: false }),
            ["list", "--json"] => Ok(Command::List { json: true }),
            // Plain digits only: `+3` and `007` parse as numbers but are no
            // number sessiond prints.
            ["end", number] => match number.parse::<u64>() {
                Ok(parsed) if parsed.to_string() == number => Ok(Command::End(parsed)),
                _ => Err(format!("not a session's number: {number}")),
            },
            ["end"] => Err("end needs the session's number".to_string()),
            [other, ..] => Err(format!("unexpected argument '{other}'")),
        }
    }

    /// The line it sends sessiond.
    fn request(&self) -> String {
        match self {
            Command::State => "state".to_string(),
            Command::Lock => "lock".to_string(),
            Command::Switch => "switch".to_string(),
            Command::SignOut => "sign-out".to_string(),
            Command::List { .. } => "list".to_string(),
            Command::End(number) => format!("end {number}"),
        }
    }
}

/// The request `words`, the arguments after `session guest`, make of
/// authd: the guest on, or off, `--now` ending a guest session that runs.
fn guest_change(words: &[String]) -> Result<Request, String> {
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        ["on"] => Ok(Request::Guest { on: true, now: false }),
        ["off"] => Ok(Request::Guest { on: false, now: false }),
        ["off", "--now"] => Ok(Request::Guest { on: false, now: true }),
        [] => Err("guest needs on or off".to_string()),
        ["off", "--now", other, ..] | ["on" | "off", other, ..] | [other, ..] => {
            Err(format!("unexpected argument '{other}'"))
        }
    }
}

/// Asks authd `request` and gives the text of its `ok`.
fn ask_authd(request: &Request) -> Result<String, Fail> {
    match crate::account::ask(request)? {
        Answer::Done(text) => Ok(text),
        Answer::Refused(why) => Err(fail(why)),
    }
}

/// One line of sessiond's list.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Entry {
    /// The login session's number.
    session: u64,
    /// The person it belongs to.
    name: String,
    /// `front`, `locked` or `behind`.
    state: String,
    /// When it began, in seconds since the epoch, if sessiond knows.
    since: Option<i64>,
}

/// The entries in the text of a `list` answer: `N NAME STATE SINCE`
/// separated by tabs, with `-` for a time not known. A malformed entry
/// is an error naming it.
fn entries(text: &str) -> Result<Vec<Entry>, String> {
    text.split('\t').filter(|entry| !entry.is_empty()).map(entry).collect()
}

/// The entry in `text`, one `N NAME STATE SINCE`.
fn entry(text: &str) -> Result<Entry, String> {
    let malformed = || format!("sessiond listed `{text}`, which is no session");
    let (number, rest) = text.split_once(' ').ok_or_else(malformed)?;
    let (rest, since) = rest.rsplit_once(' ').ok_or_else(malformed)?;
    let (name, state) = rest.rsplit_once(' ').ok_or_else(malformed)?;
    let since = match since {
        "-" => None,
        seconds => Some(seconds.parse().map_err(|_| malformed())?),
    };
    Ok(Entry {
        session: number.parse().map_err(|_| malformed())?,
        name: name.to_string(),
        state: state.to_string(),
        since,
    })
}

/// The table of `entries`, its times written by `time`.
fn table(entries: &[Entry], time: impl Fn(i64) -> String) -> String {
    let rows: Vec<[String; 4]> = entries
        .iter()
        .map(|e| {
            [
                e.session.to_string(),
                e.name.clone(),
                e.state.clone(),
                e.since.map_or_else(|| "-".to_string(), &time),
            ]
        })
        .collect();
    let header = ["SESSION", "NAME", "STATE", "SINCE"].map(String::from);
    let mut widths = [0; 4];
    for row in std::iter::once(&header).chain(&rows) {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut text = String::new();
    for row in std::iter::once(&header).chain(&rows) {
        let line: Vec<String> =
            row.iter().zip(widths).map(|(cell, width)| format!("{cell:width$}")).collect();
        text.push_str(line.join("  ").trim_end());
        text.push('\n');
    }
    text
}

/// The JSON array of `entries`, on one line.
fn json(entries: &[Entry]) -> Result<String, Fail> {
    serde_json::to_string(entries).map_err(|why| fail(format!("cannot write JSON: {why}")))
}

/// Asks sessiond `request` and gives the text of its `ok`.
fn ask(request: &str) -> Result<String, Fail> {
    let not_running = |err: &io::Error| {
        matches!(err.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused).then(
            || fail("sessiond is not running (service status sessiond tells why)".to_string()),
        )
    };
    let mut stream = UnixStream::connect(SOCKET)
        .map_err(|err| not_running(&err).unwrap_or_else(|| util::failed(&SOCKET, err)))?;
    stream
        .write_all(format!("{request}\n").as_bytes())
        .map_err(|err| not_running(&err).unwrap_or_else(|| util::failed(&"sessiond", err)))?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|err| fail(format!("sessiond did not answer: {}", util::strip_os_error(&err))))?;
    match Answer::decode(&line) {
        Answer::Done(text) => Ok(text),
        Answer::Refused(why) => Err(fail(why)),
    }
}

/// session(1).
pub fn main(args: &mut Args) -> Result<i32, Fail> {
    let words: Vec<String> = args.rest().iter().map(|a| a.to_string_lossy().into_owned()).collect();
    if words.iter().any(|word| word == "--help" || word == "-h") {
        println!("{USAGE}");
        return Ok(0);
    }
    if let Some(("settings", rest)) =
        words.split_first().map(|(first, rest)| (first.as_str(), rest))
    {
        let rest = rest.iter().map(std::ffi::OsString::from).collect();
        return crate::session_settings::main(&mut Args::new("session", rest));
    }
    if let Some(("guest", rest)) = words.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        let request = guest_change(rest).map_err(|why| usage(format!("{why}\n{USAGE}")))?;
        println!("{}", ask_authd(&request)?);
        return Ok(0);
    }
    let command = Command::parse(&words).map_err(|why| usage(format!("{why}\n{USAGE}")))?;
    let text = ask(&command.request())?;
    match command {
        Command::State => println!("{text}"),
        Command::List { json: true } => println!("{}", json(&entries(&text).map_err(fail)?)?),
        Command::List { json: false } => {
            let entries = entries(&text).map_err(fail)?;
            print!("{}", table(&entries, |seconds| util::local_time(seconds, TIME_FORMAT)));
        }
        Command::Lock | Command::Switch | Command::SignOut | Command::End(_) => {
            if !text.is_empty() {
                println!("{text}");
            }
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn commands_and_their_requests() {
        let request = |line: &str| Command::parse(&words(line)).unwrap().request();
        assert_eq!(request(""), "state");
        assert_eq!(request("lock"), "lock");
        assert_eq!(request("switch"), "switch");
        assert_eq!(request("sign-out"), "sign-out");
        assert_eq!(request("list"), "list");
        assert_eq!(request("list --json"), "list");
        assert_eq!(request("end 12"), "end 12");
        assert_eq!(Command::parse(&words("list --json")), Ok(Command::List { json: true }));
    }

    #[test]
    fn wrong_arguments_are_refused() {
        for line in ["lock now", "list -j", "end", "end x", "end -1", "end 1 2", "end +3", "stop"] {
            assert!(Command::parse(&words(line)).is_err(), "{line}");
        }
        assert!(Command::parse(&words("end 007")).is_err());
    }

    #[test]
    fn the_guest_is_turned_on_and_off() {
        let change = |line: &str| guest_change(&words(line));
        assert_eq!(change("on"), Ok(Request::Guest { on: true, now: false }));
        assert_eq!(change("off"), Ok(Request::Guest { on: false, now: false }));
        assert_eq!(change("off --now"), Ok(Request::Guest { on: false, now: true }));
        assert_eq!(change(""), Err("guest needs on or off".into()));
        assert_eq!(change("on --now"), Err("unexpected argument '--now'".into()));
        assert_eq!(change("maybe"), Err("unexpected argument 'maybe'".into()));
        assert_eq!(change("off --now again"), Err("unexpected argument 'again'".into()));
    }

    #[test]
    fn a_list_answer_is_read_entry_by_entry() {
        let got = entries("3 ana front 1700000000\t9 bo behind -").unwrap();
        assert_eq!(
            got,
            [
                Entry {
                    session: 3,
                    name: "ana".into(),
                    state: "front".into(),
                    since: Some(1_700_000_000)
                },
                Entry { session: 9, name: "bo".into(), state: "behind".into(), since: None },
            ]
        );
        assert!(entries("").unwrap().is_empty());
        assert!(entries("3 ana front").is_err());
        assert!(entries("x ana front 1").is_err());
        assert!(entries("3 ana front soon").is_err());
    }

    #[test]
    fn the_table_lines_its_columns_up() {
        let got = entries("3 ana front 60\t12 bo locked -").unwrap();
        let text = table(&got, |seconds| format!("t{seconds}"));
        assert_eq!(
            text,
            "SESSION  NAME  STATE   SINCE\n3        ana   front   t60\n12       bo    locked  -\n"
        );
        assert_eq!(table(&[], |_| String::new()), "SESSION  NAME  STATE  SINCE\n");
    }

    #[test]
    fn the_json_is_an_array_of_sessions() {
        let got = entries("3 ana front 60\t12 bo locked -").unwrap();
        assert_eq!(
            json(&got).unwrap(),
            "[{\"session\":3,\"name\":\"ana\",\"state\":\"front\",\"since\":60},\
             {\"session\":12,\"name\":\"bo\",\"state\":\"locked\",\"since\":null}]"
        );
        assert_eq!(json(&[]).unwrap(), "[]");
    }
}
