// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's own requests, and the tables their answers print as.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsFd;

use actions::manage::{Grant, REPLY_MAX, Record, Refusal, Reply, Request};
use serde::Serialize;
use sysapi::terminal::{self, When};

use crate::call::{inert, printable};

/// The most grants, and the most refusals, that make one table. The log is
/// printed line by line and has no such bound.
const ROWS_MOST: usize = 10_000;

/// Sends `request` on `stream`, which has greeted, and writes the answer to
/// `out`: as tables, or with `json` as lines of JSON.
///
/// # Errors
///
/// Why the request is not carried out, or why its answer is lost.
pub fn ask(
    mut stream: impl Read + Write,
    request: &Request,
    json: bool,
    terminal: bool,
    out: &mut impl Write,
) -> Result<(), String> {
    let line = serde_json::to_string(request).map_err(|err| err.to_string())?;
    stream
        .write_all(format!("{line}\n").as_bytes())
        .map_err(|err| format!("actionsd does not take the request: {err}"))?;
    let mut input = BufReader::new(stream);
    let (mut grants, mut refusals, mut not_kept) = (Vec::new(), Vec::new(), Vec::new());
    loop {
        let written = match read_reply(&mut input)? {
            Reply::End => break,
            Reply::Error { why } => return Err(printable(&why)),
            Reply::Record(record) if json => print_json(out, &record.record, terminal),
            reply if json => print_json(out, &reply, terminal),
            Reply::Grant(grant) => {
                keep(&mut grants, grant)?;
                Ok(())
            }
            Reply::Refusal(refusal) => {
                keep(&mut refusals, refusal)?;
                Ok(())
            }
            Reply::Record(record) => writeln!(out, "{}", record_line(&record)),
            Reply::Remote { on } => {
                let state = if on { "on" } else { "off" };
                writeln!(out, "Clients from outside the desktop: {state}")
            }
            Reply::Stopped { on: true } => {
                writeln!(out, "Every AI client is stopped. actions stop off lets them go on.")
            }
            Reply::Stopped { on: false } => writeln!(out, "AI clients may go on."),
            Reply::Done { said } => writeln!(out, "{}", printable(&said)),
            Reply::NotKept { what } => {
                not_kept.push(what);
                Ok(())
            }
            // Settings reads these, which asks for JSON.
            reply @ (Reply::Page(_) | Reply::Client(_) | Reply::Did(_)) => {
                print_json(out, &reply, terminal)
            }
        };
        if !wrote(written)? {
            return Ok(());
        }
    }
    if *request == Request::List && !json {
        wrote(write!(out, "{}", lists(&grants, &refusals)))?;
        for what in not_kept {
            let line = format!(
                "Taken back, but not on the disk yet, so back again if the desktop starts anew \
                 before it is: {}",
                printable(&what)
            );
            wrote(writeln!(out, "{line}"))?;
        }
    }
    Ok(())
}

/// The next line of actionsd's answer.
///
/// # Errors
///
/// Why there is none.
pub fn read_reply(input: &mut impl BufRead) -> Result<Reply, String> {
    let mut line = Vec::new();
    let limit = REPLY_MAX as u64 + 1;
    let read = input.by_ref().take(limit).read_until(b'\n', &mut line);
    read.map_err(|err| format!("no answer from actionsd: {err}"))?;
    if line.pop() != Some(b'\n') {
        return Err("actionsd's answer ended before it was whole".into());
    }
    serde_json::from_slice(&line).map_err(|err| format!("actionsd's answer does not read: {err}"))
}

/// Writes `value` as one line of JSON.
fn print_json(out: &mut impl Write, value: &impl Serialize, terminal: bool) -> io::Result<()> {
    let json = serde_json::to_string(value)?;
    let json = if terminal { inert(&json) } else { json };
    writeln!(out, "{json}")
}

/// Waits for a key on `input`: one press, with no Enter, where it is a
/// terminal, whose settings are then as they were. Keys pressed before are
/// dropped, so that the window does not close before it was read.
pub fn wait_for_key(input: impl AsFd) -> io::Result<()> {
    let before = terminal::attributes(&input).ok();
    if let Some(before) = before {
        let mut raw = before;
        terminal::make_raw(&mut raw);
        terminal::set_attributes(&input, When::Flushed, &raw)?;
    }
    let read = sysapi::fd::read(&input, &mut [0]);
    if let Some(before) = before {
        terminal::set_attributes(&input, When::Now, &before)?;
    }
    read.map(drop)
}

fn keep<T>(rows: &mut Vec<T>, row: T) -> Result<(), String> {
    if rows.len() == ROWS_MOST {
        return Err("actionsd's answer is too long".into());
    }
    rows.push(row);
    Ok(())
}

/// Whether there is still a reader of what was written.
fn wrote(written: io::Result<()>) -> Result<bool, String> {
    match written {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(false),
        Err(err) => Err(format!("cannot write: {err}")),
    }
}

/// A word of an app's or a client's, on one line.
fn cell(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The day and minute `seconds` after 1970, in the system's time zone.
fn when(seconds: u64) -> String {
    let format = |at| sysapi::time::format(at, "%Y-%m-%d %H:%M", false).ok();
    i64::try_from(seconds).ok().and_then(format).unwrap_or_else(|| seconds.to_string())
}

/// A record of the log as one line.
fn record_line(record: &Record) -> String {
    let dash = |text: &str| if text.is_empty() { "-".to_owned() } else { cell(text) };
    format!(
        "{}  {}  {}  {}  {}",
        when(record.at),
        cell(&record.client),
        dash(&record.app),
        dash(&record.action),
        cell(&record.result)
    )
}

/// `rows` in columns as wide as their longest cell, the first the header.
fn table(rows: &[Vec<String>]) -> String {
    let mut widths = Vec::new();
    for row in rows {
        widths.resize(widths.len().max(row.len()), 0);
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let mut text = String::new();
    for row in rows {
        let cells: Vec<String> =
            row.iter().zip(&widths).map(|(cell, width)| format!("{cell:width$}")).collect();
        text.push_str(cells.join("  ").trim_end());
        text.push('\n');
    }
    text
}

fn header(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// What `actions` prints.
fn lists(grants: &[Grant], refusals: &[Refusal]) -> String {
    if grants.is_empty() && refusals.is_empty() {
        return "No AI client may use your apps.\n".into();
    }
    let mut text = String::new();
    if !grants.is_empty() {
        let mut rows = vec![header(&["CLIENT", "APP", "GRANTED", "LAST USED", "WITHOUT ASKING"])];
        rows.extend(grants.iter().map(|grant| {
            let app = if grant.app.is_some() { cell(&grant.name) } else { "-".into() };
            let without: Vec<String> =
                grant.relaxed.iter().chain(&grant.always).map(|one| cell(one)).collect();
            let used = grant.used.map_or_else(|| "never".into(), when);
            vec![cell(&grant.client), app, when(grant.granted), used, without.join(", ")]
        }));
        text.push_str(&table(&rows));
    }
    if !refusals.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        let mut rows = vec![header(&["CLIENT", "REFUSED FOR GOOD", "SINCE"])];
        rows.extend(refusals.iter().map(|one| {
            let at = one.at.map_or_else(|| "-".into(), when);
            vec![cell(&one.client), cell(&one.what), at]
        }));
        text.push_str(&table(&rows));
    }
    text
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use serde_json::json;

    use super::*;

    /// The output for `request` when actionsd says `replies`.
    fn answered(request: &Request, json: bool, replies: &[Reply]) -> Result<String, String> {
        let (ours, theirs) = UnixStream::pair().unwrap();
        for reply in replies {
            writeln!(&theirs, "{}", serde_json::to_string(reply).unwrap()).unwrap();
        }
        theirs.shutdown(std::net::Shutdown::Write).unwrap();
        let mut out = Vec::new();
        ask(ours, request, json, false, &mut out)?;
        let mut sent = String::new();
        BufReader::new(theirs).read_line(&mut sent).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&sent).unwrap(), *request);
        Ok(String::from_utf8(out).unwrap())
    }

    fn grant(client: &str, app: Option<&str>) -> Reply {
        Reply::Grant(Grant {
            client: client.into(),
            app: app.map(|name| format!("org.example.{name}")),
            name: app.unwrap_or_default().into(),
            granted: 0,
            used: None,
            relaxed: Vec::new(),
            always: Vec::new(),
        })
    }

    #[test]
    fn grants_and_refusals_make_two_tables() {
        let refusal = Refusal { client: "Terminal".into(), what: "every app".into(), at: None };
        let replies =
            [grant("A\u{1b}\nclient", Some("Notes")), Reply::Refusal(refusal), Reply::End];
        let said = answered(&Request::List, false, &replies).unwrap();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines.len(), 5, "{said}");
        assert!(lines[0].starts_with("CLIENT     APP    GRANTED"), "{said}");
        assert!(lines[1].starts_with("A  client  Notes"), "{said}");
        assert!(lines[4].starts_with("Terminal  every app"), "{said}");
        assert!(!said.contains('\u{1b}'), "{said}");
    }

    #[test]
    fn nothing_granted_is_said_in_words() {
        let said = answered(&Request::List, false, &[Reply::End]).unwrap();
        assert_eq!(said, "No AI client may use your apps.\n");
        assert_eq!(answered(&Request::List, true, &[Reply::End]).unwrap(), "");
    }

    #[test]
    fn json_prints_lines_and_a_record_of_the_log_whole() {
        let record = Record {
            at: 1,
            client: "c".into(),
            app: String::new(),
            action: String::new(),
            result: "done".into(),
            record: json!({ "targets": [] }),
        };
        let log = Request::Log { since: None, app: None, client: None };
        let replies = [Reply::Record(record), Reply::End];
        assert_eq!(answered(&log, true, &replies).unwrap(), "{\"targets\":[]}\n");
        let said = answered(&log, false, &replies).unwrap();
        assert!(said.ends_with("  c  -  -  done\n"), "{said}");
        let remote = Request::Remote { on: None };
        let replies = [Reply::Remote { on: true }, Reply::End];
        assert_eq!(
            answered(&remote, true, &replies).unwrap(),
            "{\"say\":\"remote\",\"on\":true}\n"
        );
    }

    #[test]
    fn a_terminal_gets_the_c1_codes_of_json_as_escapes() {
        let record = Record {
            at: 1,
            client: "c".into(),
            app: String::new(),
            action: String::new(),
            result: "done".into(),
            record: json!({ "name": "\u{9b}" }),
        };
        let log = Request::Log { since: None, app: None, client: None };
        for (terminal, printed) in
            [(true, "{\"name\":\"\\u009b\"}\n"), (false, "{\"name\":\"\u{9b}\"}\n")]
        {
            let (ours, theirs) = UnixStream::pair().unwrap();
            for reply in [Reply::Record(record.clone()), Reply::End] {
                writeln!(&theirs, "{}", serde_json::to_string(&reply).unwrap()).unwrap();
            }
            theirs.shutdown(std::net::Shutdown::Write).unwrap();
            let mut out = Vec::new();
            ask(ours, &log, true, terminal, &mut out).unwrap();
            assert_eq!(String::from_utf8(out).unwrap(), printed);
        }
    }

    #[test]
    fn an_error_or_an_answer_cut_short_fails() {
        let replies = [Reply::Error { why: actions::manage::TYPE_IT.into() }];
        let said = answered(&Request::List, false, &replies);
        assert_eq!(said, Err(actions::manage::TYPE_IT.into()));
        let cut = answered(&Request::List, false, &[grant("c", None)]).unwrap_err();
        assert!(cut.contains("before it was whole"), "{cut}");
    }

    #[test]
    fn one_key_with_no_enter_ends_the_wait_and_the_terminal_is_as_before() {
        let pty = sysapi::terminal::open_pty(None).unwrap();
        let before = terminal::attributes(&pty.terminal).unwrap();
        let waited = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            // Pressed until it is heard: what is there before the wait
            // begins is dropped.
            scope.spawn(|| {
                while !waited.load(std::sync::atomic::Ordering::Relaxed) {
                    sysapi::fd::write(&pty.master, b"q").unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            });
            wait_for_key(&pty.terminal).unwrap();
            waited.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        assert_eq!(terminal::attributes(&pty.terminal).unwrap().c_lflag, before.c_lflag);
    }
}
