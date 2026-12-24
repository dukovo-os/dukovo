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
//! and what its log says. `session list` on a machine whose graphical
//! sign-in is turned off lists no sessions, without sessiond.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use accounts::request::{Answer, Request};
use manifest::service;
use serde::Serialize;
use sysapi::deadline::Deadline;

use crate::args::Args;
use crate::servicefiles;
use crate::util::{self, Fail, fail, usage};

/// Where sessiond answers.
const SOCKET: &str = "/system/live/sessiond/socket";

/// What a request says when sessiond is not there to answer it.
const NOT_RUNNING: &str = "sessiond is not running (service status sessiond tells why)";

/// What the usage line says.
const USAGE: &str = "usage: session [lock | switch | sign-out | list [--json] | end NUMBER | start \
                     NAME [-- COMMAND...] | auto NAME|off | follow | reader [on|off] | guest on | \
                     guest off [--now] | settings ...]";

/// The longest request sessiond reads, with its newline.
const LINE_MOST: usize = 256;

/// How long bundled(8) waits for sessiond to take `updated`.
const UPDATED_WAIT: Duration = Duration::from_secs(1);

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
    /// Open the account's screen session with no password, its first
    /// program the command when there is one.
    Start { name: String, command: Vec<String> },
    /// Say each change of the sessions as it comes.
    Follow,
    /// Whether the screen reader is on, or turn it on or off.
    Reader(Option<bool>),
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
            ["follow"] => Ok(Command::Follow),
            ["reader"] => Ok(Command::Reader(None)),
            ["reader", "on"] => Ok(Command::Reader(Some(true))),
            ["reader", "off"] => Ok(Command::Reader(Some(false))),
            ["start"] | ["start", "--", ..] => Err("start needs an account's name".to_string()),
            ["start", name] => Command::start(name, &[]),
            ["start", name, "--", ref command @ ..] if !command.is_empty() => {
                Command::start(name, command)
            }
            ["start", _, "--"] => Err("-- needs the command after it".to_string()),
            ["start", _, other, ..] => Err(format!("unexpected argument '{other}'")),
            [other, ..] => Err(format!("unexpected argument '{other}'")),
        }
    }

    /// `start NAME -- COMMAND`, checked as sessiond reads it: an account's
    /// name, words with no control character, on one line it takes.
    fn start(name: &str, command: &[&str]) -> Result<Command, String> {
        accounts::check_name(name)
            .map_err(|why| format!("{name} is not an account's name: {why}"))?;
        if let Some(word) =
            command.iter().find(|word| word.is_empty() || word.contains(char::is_control))
        {
            return Err(format!(
                "the command's word {word:?} is empty or holds a control character"
            ));
        }
        let command: Vec<String> = command.iter().map(|word| (*word).to_string()).collect();
        let start = Command::Start { name: name.to_string(), command };
        if start.request().len() >= LINE_MOST {
            return Err(format!(
                "the command is too long: sessiond reads {} bytes at most",
                LINE_MOST - 1
            ));
        }
        Ok(start)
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
            Command::Start { name, command } => std::iter::once(format!("start {name}"))
                .chain(command.iter().cloned())
                .collect::<Vec<_>>()
                .join("\t"),
            Command::Follow => "follow".to_string(),
            Command::Reader(None) => "reader".to_string(),
            Command::Reader(Some(true)) => "reader on".to_string(),
            Command::Reader(Some(false)) => "reader off".to_string(),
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
pub(crate) fn ask(request: &str) -> Result<String, Fail> {
    let mut reader = send(request)?;
    answer_of(&mut reader)
}

/// Tells sessiond `request`, if it runs: whether it does.
pub(crate) fn tell(request: &str) -> Result<bool, Fail> {
    match try_send(request)? {
        Some(mut reader) => answer_of(&mut reader).map(|_| true),
        None => Ok(false),
    }
}

/// Whether this program runs in a session at the screens. Without sessiond
/// there is none.
pub(crate) fn is_at_the_screens() -> Result<bool, Fail> {
    match try_send("state")? {
        Some(mut reader) => Ok(is_screen(&answer_of(&mut reader)?)),
        None => Ok(false),
    }
}

/// Whether `state`, the text of a `state` answer, names a session.
fn is_screen(state: &str) -> bool {
    state.starts_with("screen ")
}

/// Sends sessiond `request`, and gives the connection to read its answer.
fn send(request: &str) -> Result<BufReader<UnixStream>, Fail> {
    try_send(request)?.ok_or_else(|| fail(NOT_RUNNING.to_string()))
}

/// [`send`], or `None` if sessiond is not running.
fn try_send(request: &str) -> Result<Option<BufReader<UnixStream>>, Fail> {
    let not_running = |err: &io::Error| {
        matches!(err.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused)
    };
    let mut stream = match UnixStream::connect(SOCKET) {
        Ok(stream) => stream,
        Err(err) if not_running(&err) => return Ok(None),
        Err(err) => return Err(util::failed(&SOCKET, err)),
    };
    match stream.write_all(format!("{request}\n").as_bytes()) {
        Ok(()) => Ok(Some(BufReader::new(stream))),
        Err(err) if not_running(&err) => Ok(None),
        Err(err) => Err(util::failed(&"sessiond", err)),
    }
}

/// The sessions at the screens, as sessiond lists them. With sessiond
/// not running, a machine whose graphical sign-in is turned off, as on a
/// Server install, has none; one where it is on says sessiond is not
/// running, as it should be.
fn sessions(request: &str) -> Result<Vec<Entry>, Fail> {
    let answer = match try_send(request)? {
        Some(mut reader) => Some(answer_of(&mut reader)?),
        None => None,
    };
    sessions_of(answer, graphical_sign_in_on)
}

/// [`sessions`] from sessiond's `answer`, or with none, from whether the
/// graphical sign-in is `on`.
fn sessions_of(answer: Option<String>, on: impl FnOnce() -> bool) -> Result<Vec<Entry>, Fail> {
    match answer {
        Some(text) => entries(&text).map_err(fail),
        None if on() => Err(fail(NOT_RUNNING.to_string())),
        None => Ok(Vec::new()),
    }
}

/// Whether sessiond starts at boot. A service file that cannot be read
/// counts as on, so that the failure is not taken for no sessions.
pub(crate) fn graphical_sign_in_on() -> bool {
    servicefiles::text("sessiond")
        .ok()
        .and_then(|text| service::from_toml(&text).ok())
        .is_none_or(|s| s.enabled)
}

/// The text of the `ok` sessiond answers on `reader`.
fn answer_of(reader: &mut impl BufRead) -> Result<String, Fail> {
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|err| fail(format!("sessiond did not answer: {}", util::strip_os_error(&err))))?;
    match Answer::decode(&line) {
        Answer::Done(text) => Ok(text),
        Answer::Refused(why) => Err(fail(why)),
    }
}

/// Prints each line sessiond says on `reader` after its `ok`, until it
/// ends the connection.
fn follow(reader: &mut impl BufRead) -> Result<(), Fail> {
    answer_of(reader)?;
    let mut out = io::stdout().lock();
    for line in reader.lines() {
        let line = line.map_err(|err| fail(format!("sessiond: {}", util::strip_os_error(&err))))?;
        writeln!(out, "{line}")
            .and_then(|()| out.flush())
            .map_err(|err| util::failed(&"standard output", err))?;
    }
    Err(fail("sessiond ended the connection".to_string()))
}

/// Tells sessiond(8), when it runs, that the app of bundle `id` is updated
/// to `version`, so that each screen session's window server tells the
/// app's running copies (`updated` of dukovo-session-v1, version 2).
/// bundled(8) calls it after an update; a machine with no graphical
/// sign-in has no sessiond, and nothing is said. It waits for
/// [`UPDATED_WAIT`] at most.
pub fn tell_updated(id: &str, version: &str) {
    let Ok(stream) = UnixStream::connect(SOCKET) else { return };
    let Ok(mut stream) = Deadline::new(&stream, UPDATED_WAIT) else { return };
    if let Err(err) = stream.write_all(format!("updated {id} {version}\n").as_bytes()) {
        eprintln!("bundled: cannot tell sessiond {id} is updated: {err}");
        return;
    }
    if let Err(why) = answer_of(&mut BufReader::new(stream)) {
        eprintln!("bundled: sessiond did not take {id} {version} as updated: {}", why.message);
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
    if let Some(("auto", rest)) = words.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        let [word] = rest else {
            return Err(usage(format!("auto needs an account's name, or off\n{USAGE}")));
        };
        let rest = vec![std::ffi::OsString::from("--auto-sign-in"), std::ffi::OsString::from(word)];
        return crate::session_settings::main(&mut Args::new("session", rest));
    }
    if let Some(("guest", rest)) = words.split_first().map(|(first, rest)| (first.as_str(), rest)) {
        let request = guest_change(rest).map_err(|why| usage(format!("{why}\n{USAGE}")))?;
        println!("{}", ask_authd(&request)?);
        return Ok(0);
    }
    let command = Command::parse(&words).map_err(|why| usage(format!("{why}\n{USAGE}")))?;
    if command == Command::Follow {
        follow(&mut send(&command.request())?)?;
        return Ok(0);
    }
    match command {
        Command::List { json: as_json } => {
            let entries = sessions(&command.request())?;
            if as_json {
                println!("{}", json(&entries)?);
            } else {
                print!("{}", table(&entries, |seconds| util::local_time(seconds, TIME_FORMAT)));
            }
        }
        Command::State | Command::Reader(_) => println!("{}", ask(&command.request())?),
        Command::Start { .. } => println!("screen session {}", ask(&command.request())?),
        Command::Follow | Command::Lock | Command::Switch | Command::SignOut | Command::End(_) => {
            let text = ask(&command.request())?;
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
    fn only_a_session_at_the_screens_is_one() {
        assert!(is_screen("screen 41 front") && is_screen("screen 41 locked"));
        assert!(!is_screen("not a screen session") && !is_screen(""));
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
        assert_eq!(request("follow"), "follow");
        assert_eq!(request("reader"), "reader");
        assert_eq!(request("reader on"), "reader on");
        assert_eq!(request("reader off"), "reader off");
        assert_eq!(request("start ana"), "start ana");
        assert_eq!(request("start ana -- terminal --title x"), "start ana\tterminal\t--title\tx");
    }

    #[test]
    fn a_started_command_is_one_sessiond_reads() {
        let parse = |words: &[&str]| {
            Command::parse(&words.iter().map(|w| (*w).to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            parse(&["start", "ana", "--", "terminal", "two words"]),
            Ok(Command::Start {
                name: "ana".into(),
                command: vec!["terminal".into(), "two words".into()]
            })
        );
        for wrong in [
            &["start"][..],
            &["start", "--", "terminal"],
            &["start", "../root"],
            &["start", "ana", "--"],
            &["start", "ana", "terminal"],
            &["start", "ana", "--", ""],
            &["start", "ana", "--", "a\tb"],
            &["follow", "now"],
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
        let long = "x".repeat(LINE_MOST);
        assert!(parse(&["start", "ana", "--", &long]).unwrap_err().contains("too long"));
    }

    #[test]
    fn a_follower_prints_each_line_after_the_ok() {
        let mut said = &b"ok\nfront 4\nlocked 4\n"[..];
        assert!(follow(&mut said).unwrap_err().message.contains("ended the connection"));
        let mut refused = &b"no only root may ask that\n"[..];
        assert!(follow(&mut refused).unwrap_err().message.contains("only root"));
    }

    #[test]
    fn wrong_arguments_are_refused() {
        for line in [
            "lock now",
            "list -j",
            "end",
            "end x",
            "end -1",
            "end 1 2",
            "end +3",
            "stop",
            "reader loud",
        ] {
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

    #[test]
    fn without_sessiond_a_machine_whose_graphical_sign_in_is_off_has_no_sessions() {
        let answered = sessions_of(Some("3 ana front 60".to_string()), || unreachable!()).unwrap();
        assert_eq!(answered.len(), 1);
        assert_eq!(sessions_of(None, || false).unwrap().len(), 0);
        let on = sessions_of(None, || true).unwrap_err();
        assert!(on.message.contains("sessiond is not running"), "{}", on.message);
    }
}
