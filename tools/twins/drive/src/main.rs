// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `twin-drive`: plays the rows of the toolkit comparison on Linux, in the
//! tree `ob twins` boots, as root and with no desktop running.
//!
//! It makes a keyboard and an absolute pointer through `/dev/uinput`, starts
//! labwc, puts a `wire-times` relay between each twin and labwc, and plays
//! the rows of `dukui-speed` that the twins can show, with its names and
//! steps. A line for each number, the toolkit in the row's name:
//!
//! ```text
//! SPEED typing.gtk wire_median 1200000 ns
//! SPEED memory_counter.qt private 9012 KiB
//! SPEED-FAILED scroll.electron the twin wrote no `TWIN ready 1` in 180s
//! ```
//!
//! Each row starts its twin afresh with a home folder of its own and ends
//! it, so that a row that fails does not stop the next. The last line is
//! `twin-drive: done`. When a row fails, its twin's standard error is shown
//! after the reason, and labwc's log is `/tmp/labwc.log`.
//!
//! ```text
//! twin-drive [--quick] [--rows ROW,...] [--toolkits gtk,qt,electron]
//! ```
//!
//! `--quick` takes a few steps of each row, small files and short rests: it
//! shows that every row runs, and its numbers mean little.
#![forbid(unsafe_code)]

mod desk;
mod hand;
mod procs;
mod rows;
mod twin;

use std::process::ExitCode;

use crate::rows::{Length, ROWS};
use crate::twin::Toolkit;

/// What the command line asks for.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    length: Length,
    rows: Vec<&'static str>,
    toolkits: Vec<Toolkit>,
}

/// Reads the command line, without the program's name.
fn parse(args: impl IntoIterator<Item = String>) -> Result<Asked, String> {
    let mut asked = Asked { length: Length::Full, rows: Vec::new(), toolkits: Vec::new() };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut list = || args.next().ok_or(format!("`{arg}` needs a list"));
        match arg.as_str() {
            "--quick" => asked.length = Length::Quick,
            "--rows" => {
                for name in list()?.split(',') {
                    let row = ROWS.iter().find(|row| row.name == name);
                    asked.rows.push(row.ok_or(format!("no row is named `{name}`"))?.name);
                }
            }
            "--toolkits" => {
                for name in list()?.split(',') {
                    let toolkit = Toolkit::ALL.into_iter().find(|kit| kit.name() == name);
                    asked.toolkits.push(toolkit.ok_or(format!("no toolkit is named `{name}`"))?);
                }
            }
            _ => return Err(format!("`{arg}` is not expected")),
        }
    }
    if asked.rows.is_empty() {
        asked.rows = ROWS.iter().map(|row| row.name).collect();
    }
    if asked.toolkits.is_empty() {
        asked.toolkits = Toolkit::ALL.to_vec();
    }
    Ok(asked)
}

fn main() -> ExitCode {
    let asked = match parse(std::env::args().skip(1)) {
        Ok(asked) => asked,
        Err(why) => {
            eprintln!(
                "twin-drive: {why}\nUsage: twin-drive [--quick] [--rows ROW,...] \
                 [--toolkits gtk,qt,electron]"
            );
            return ExitCode::from(2);
        }
    };
    let mut desk = match desk::Desk::open() {
        Ok(desk) => desk,
        Err(why) => {
            println!("SPEED-FAILED desktop {why}");
            return ExitCode::FAILURE;
        }
    };
    for row in ROWS.iter().filter(|row| asked.rows.contains(&row.name)) {
        for &toolkit in &asked.toolkits {
            rows::play(row, &mut desk, toolkit, asked.length);
        }
    }
    println!("twin-drive: done");
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> impl Iterator<Item = String> {
        line.split_whitespace().map(str::to_owned)
    }

    #[test]
    fn without_a_list_every_row_is_played_for_every_toolkit() {
        let asked = parse(words("")).unwrap();
        assert_eq!(asked.length, Length::Full);
        assert_eq!(asked.rows.len(), ROWS.len());
        assert_eq!(asked.toolkits, Toolkit::ALL);
        let some = parse(words("--quick --rows idle,typing --toolkits qt")).unwrap();
        assert_eq!(some.length, Length::Quick);
        assert_eq!(some.rows, ["idle", "typing"]);
        assert_eq!(some.toolkits, [Toolkit::Qt]);
        for wrong in ["--rows", "--rows x", "--toolkits winui", "idle"] {
            assert!(parse(words(wrong)).is_err(), "{wrong}");
        }
    }
}
