// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A container's log as containers(1) gives it (ADR 1156): the lines of
//! Podman's `logs --timestamps`, whose standard output and error are the
//! container's, each cut at [`LINE_MAX`] bytes.

use std::io::{self, BufRead, BufReader, Read};

use serde::Serialize;

use super::output;
use super::podman::{Podman, failure};
use super::read::inspect_one;
use crate::util::{Fail, fail};

/// The most bytes of one line's text.
pub const LINE_MAX: usize = 8 << 10;

/// The most bytes a log takes as JSON. The web console keeps 1 MiB of a
/// command's answer, and a list cut there would not read.
const JSON_MAX: usize = 900 << 10;

/// The bytes of a line kept while it is read: its text, and Podman's
/// timestamp before it.
const RAW_MAX: usize = LINE_MAX + 64;

/// Which of the container's streams a line is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stream {
    Out,
    Err,
}

/// One line of a log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub at: String,
    pub stream: Stream,
    pub text: String,
}

/// The next line of `input` without its newline, at most [`RAW_MAX`]
/// bytes of it, the rest read and dropped; `None` at the end.
pub fn read_cut(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let mut read_any = false;
    loop {
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            return Ok(read_any.then_some(line));
        }
        read_any = true;
        let newline = chunk.iter().position(|&byte| byte == b'\n');
        let text = &chunk[..newline.unwrap_or(chunk.len())];
        let room = RAW_MAX.saturating_sub(line.len());
        line.extend_from_slice(&text[..text.len().min(room)]);
        let used = newline.map_or(chunk.len(), |at| at + 1);
        input.consume(used);
        if newline.is_some() {
            return Ok(Some(line));
        }
    }
}

/// Whether `word` is a timestamp as Go's RFC 3339 writes it.
fn is_timestamp(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() >= 20
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[10] == b'T'
}

/// The line `raw` of `stream`, its text cut at [`LINE_MAX`] bytes; `None`
/// for a line with no timestamp, which is Podman's own message and not
/// the container's.
pub fn line(raw: &[u8], stream: Stream) -> Option<Line> {
    let raw = String::from_utf8_lossy(raw);
    let raw = raw.strip_suffix('\r').unwrap_or(&raw);
    let (at, text) = raw.split_once(' ').unwrap_or((raw, ""));
    if !is_timestamp(at) {
        return None;
    }
    let text = &text[..text.floor_char_boundary(LINE_MAX)];
    Some(Line { at: at.to_string(), stream, text: text.to_string() })
}

/// The lines of `text`, a stream of Podman's `logs`.
fn lines_of(text: &[u8], stream: Stream) -> io::Result<Vec<Line>> {
    let mut input = BufReader::new(text);
    let mut lines = Vec::new();
    while let Some(raw) = read_cut(&mut input)? {
        lines.extend(line(&raw, stream));
    }
    Ok(lines)
}

/// A timestamp with its fraction as nine digits, so that two compare as
/// text: Go drops the zeros at a fraction's end.
fn order(at: &str) -> String {
    let (seconds, rest) = at.split_at(at.len().min(19));
    let Some(fraction) = rest.strip_prefix('.') else { return format!("{seconds}.000000000") };
    let digits: String = fraction.chars().take_while(char::is_ascii_digit).collect();
    format!("{seconds}.{digits:0<9}")
}

/// The newest of `lines` that take at most `most` bytes as a JSON list.
fn newest(lines: &[Line], most: usize) -> Result<&[Line], Fail> {
    // The list's two brackets; each line has a comma or, once, the newline.
    let mut taken = 2;
    for (index, line) in lines.iter().enumerate().rev() {
        taken += output::to_json(line)?.len() + 1;
        if taken > most {
            return Ok(&lines[index + 1..]);
        }
    }
    Ok(lines)
}

/// `containers logs NAME`: the last `count` lines, both streams in the
/// order of their times.
pub fn logs(podman: &Podman, container: &str, count: u32, json: bool) -> Result<(), Fail> {
    podman.streams()?;
    let found = inspect_one(podman, container)?;
    let count = count.to_string();
    let output = podman
        .command(&["logs", "--timestamps", "--tail", &count, &found.id])?
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| fail(format!("cannot run Podman: {error} (CTR-114)")))?;
    if !output.status.success() {
        return Err(failure(&String::from_utf8_lossy(&output.stderr)));
    }
    let read = |text: &[u8], stream| {
        lines_of(text, stream).map_err(|error| fail(format!("cannot read the log: {error}")))
    };
    let mut lines = read(&output.stdout, Stream::Out)?;
    lines.extend(read(&output.stderr, Stream::Err)?);
    lines.sort_by_key(|line| order(&line.at));
    if json {
        return output::line(&output::to_json(newest(&lines, JSON_MAX)?)?);
    }
    output::answer(json, &lines, || {
        let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
        texts.join("\n")
    })
}

/// The lines of `input`, a pipe of Podman's `logs --follow`, given to
/// `send` until it ends or `send` answers no.
pub fn forward(input: impl Read, mut send: impl FnMut(Vec<u8>) -> bool) {
    let mut input = BufReader::new(input);
    // A pipe that fails to read ends the lines, as its end does.
    while let Ok(Some(raw)) = read_cut(&mut input) {
        if !send(raw) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_podmans_time_and_the_containers_text() {
        let line_of = |raw: &str| line(raw.as_bytes(), Stream::Out);
        let shaped = line_of("2026-12-21T10:00:00.5+00:00 GET /probe  200\r").unwrap();
        assert_eq!(shaped.at, "2026-12-21T10:00:00.5+00:00");
        assert_eq!(shaped.text, "GET /probe  200");
        assert_eq!(line_of("2026-12-21T10:00:00Z").unwrap().text, "");
        assert_eq!(line_of("WARN[0000] something"), None);
        assert_eq!(
            serde_json::to_string(&line_of("2026-12-21T10:00:00Z hi").unwrap()).unwrap(),
            r#"{"at":"2026-12-21T10:00:00Z","stream":"out","text":"hi"}"#
        );
    }

    #[test]
    fn a_long_line_is_cut_at_a_character() {
        let long = format!("2026-12-21T10:00:00Z {}é\nnext\n", "x".repeat(LINE_MAX - 1));
        let mut input = BufReader::with_capacity(100, long.as_bytes());
        let raw = read_cut(&mut input).unwrap().unwrap();
        let shaped = line(&raw, Stream::Err).unwrap();
        assert_eq!(shaped.text.len(), LINE_MAX - 1);
        assert_eq!(read_cut(&mut input).unwrap().unwrap(), b"next");
        assert_eq!(read_cut(&mut input).unwrap(), None);
        let endless = vec![b'y'; 3 * RAW_MAX];
        assert_eq!(read_cut(&mut endless.as_slice()).unwrap().unwrap().len(), RAW_MAX);
    }

    #[test]
    fn a_log_too_long_for_its_reader_loses_its_oldest_lines() {
        // Five thousand lines of an access log are 1.4 MB as JSON.
        let access = "x".repeat(196);
        let lines: Vec<Line> = (0..5000)
            .map(|n| line(format!("2026-12-21T10:00:00Z {n} {access}").as_bytes(), Stream::Out))
            .collect::<Option<_>>()
            .unwrap();
        let kept = newest(&lines, JSON_MAX).unwrap();
        let size = |lines: &[Line]| output::to_json(lines).unwrap().len();
        assert_eq!(kept.last(), lines.last());
        assert!(size(kept) < JSON_MAX, "{}", size(kept));
        assert!(size(&lines[lines.len() - kept.len() - 1..]) >= JSON_MAX);
        assert_eq!(newest(&lines[..100], JSON_MAX).unwrap().len(), 100);
        assert!(newest(&lines[..1], 10).unwrap().is_empty());
    }

    #[test]
    fn times_order_whatever_their_fractions() {
        let mut times =
            ["2026-12-21T10:00:00.12Z", "2026-12-21T10:00:00.1Z", "2026-12-21T10:00:00Z"];
        times.sort_by_key(|at| order(at));
        assert_eq!(times[0], "2026-12-21T10:00:00Z");
        assert_eq!(times[1], "2026-12-21T10:00:00.1Z");
    }
}
