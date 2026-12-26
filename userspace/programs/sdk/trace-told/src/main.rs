// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `trace-told FILE NAME`: what is in the trace of an app, in lines that a
//! boot test can wait for. FILE is what `bundle develop --trace` wrote, news
//! and all, as `dukovo trace` gets it from the computer the app runs on.
//!
//! It is in no image's programs: a test carries it on a disk. It says, each
//! in a line of its own:
//!
//! - `late after COMMAND`: a frame that was late, and the command that it
//!   was late for;
//! - `CALL NAME: N bytes, no data`: a call that went to a file whose path
//!   ends with NAME and moved some bytes, or `data "TEXT"` with the first
//!   of them, as Rust writes a string;
//! - `ended C, lost N calls`: the app's exit status, last.
//!
//! It ends with status 1 for a file that holds no whole trace, and with 2
//! for a mistake in the command line.

#![forbid(unsafe_code)]

use std::io;
use std::process::ExitCode;

use dkv::develop::{Said, Told};
use trace_model::{Lost, Trace};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [file, name] = arguments.as_slice() else {
        eprintln!("usage: trace-told FILE NAME");
        return ExitCode::from(2);
    };
    let lines = std::fs::read(file).and_then(|told| lines(&trace_of(&told)?, name));
    match lines {
        Ok(lines) => {
            lines.iter().for_each(|line| println!("{line}"));
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("trace-told: {file}: {why}");
            ExitCode::FAILURE
        }
    }
}

/// The trace between the lines of `told`, what `bundle develop` wrote.
fn trace_of(told: &[u8]) -> io::Result<Trace> {
    let mut file = dkv::trace::HEAD.to_vec();
    Told::default().take(told, |said| {
        if let Said::Trace(piece) = said {
            file.extend_from_slice(piece);
        }
    });
    trace_model::read(&file[..])
}

/// What `trace` has of late frames and of the files that end with `name`.
fn lines(trace: &Trace, name: &str) -> io::Result<Vec<String>> {
    let ended = trace.ended.ok_or_else(|| io::Error::other("the trace has no end"))?;
    let late = trace.late().filter_map(|(frame, _)| trace.command_of(frame));
    let late = late.filter_map(|command| trace.span(command));
    let mut lines: Vec<String> =
        late.map(|command| format!("late after {}", trace.text(command.name))).collect();
    let calls = (0..).zip(&trace.calls).filter(|(_, call)| call.amount > 0);
    lines.extend(calls.filter(|(_, call)| trace.text(call.subject).ends_with(name)).map(
        |(at, call)| {
            let data = trace.data(at).map(|(input, output)| [input, output].concat());
            let data = data.map_or("no data".to_string(), |data| {
                format!("data {:?}", String::from_utf8_lossy(&data))
            });
            format!("{} {name}: {} bytes, {data}", trace.text(call.name), call.amount)
        },
    ));
    lines.push(format!("ended {}, lost {} calls", ended.code, trace.lost(Lost::Calls)));
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use trace_model::sample;

    use super::*;

    /// What the program says of the bytes of the trace `file`, as `bundle
    /// develop` writes them between its news.
    fn said(file: &[u8], name: &str) -> io::Result<Vec<String>> {
        let rest = file.strip_prefix(dkv::trace::HEAD).unwrap();
        let mut told = b"{\"news\":\"started\"}\n".to_vec();
        // A piece holds whole parts, and what is read is cut anywhere.
        told.extend(dkv::develop::between_lines(rest));
        told.extend(b"{\"news\":\"ended\"}\n");
        lines(&trace_of(&told)?, name)
    }

    #[test]
    fn a_late_frame_is_told_with_its_command_and_a_read_with_its_file() {
        let lines = said(&sample::bytes()[..], "/notes.db").unwrap();
        assert_eq!(lines[0], "late after Library: Sort");
        let read = "file.read /notes.db: 217088 bytes, no data";
        assert!(lines.iter().any(|line| line == read), "{lines:?}");
        assert_eq!(lines.last().unwrap(), "ended 0, lost 0 calls");
        assert_eq!(lines.len(), 6, "{lines:?}");
    }

    #[test]
    fn the_data_of_a_read_is_told_when_the_trace_has_it() {
        let lines = said(&sample::data(), "notes.db").unwrap();
        assert!(lines[0].starts_with("file.read notes.db: 34 bytes, data \"SQLite"), "{lines:?}");
        assert_eq!(said(&sample::data(), "other").unwrap(), ["ended 0, lost 0 calls"]);
    }

    #[test]
    fn a_trace_that_breaks_off_is_an_error() {
        let whole = sample::data();
        assert!(said(&whole[..whole.len() - 1], "notes.db").is_err());
        assert!(trace_of(b"no trace").and_then(|trace| lines(&trace, "x")).is_err());
    }
}
