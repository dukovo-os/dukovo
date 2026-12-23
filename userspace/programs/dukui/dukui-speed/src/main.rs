// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukui-speed`: how fast DukUI's apps are on the machine it runs on
//! (ADR 1050). It is for test machines and the lab, and is in no image.
//!
//! ```text
//! dukui-speed list
//! dukui-speed desktop [timed | frames] [ROW..]
//! dukui-speed run [timed | frames] [ROW..]
//! ```
//!
//! `run` measures the rows named, or every row there is, inside a desktop
//! whose window server has test input. It starts the apps itself, drives
//! them with keys and the pointer as a person would, and prints the numbers
//! of each row (`report.rs`). A row that cannot be measured says why, the
//! rest go on, and the program ends with 1.
//!
//! Rows are counted unless `timed` comes first. A counted row is the CPU
//! time each step costs, in the apps as they ship: in the virtual machine
//! of `ob bench --dukui`, whose clock counts instructions, it is the same
//! on every run. A timed row is what a person waits for, by the clock, read
//! from the frames the apps of the measuring build tell. With `frames` each
//! frame of a counted row's steps is listed as the app told it, to see what
//! a count that grew is made of.
//!
//! `desktop` does the same from outside a desktop, on the console or as
//! the program a test image starts: it copies its folder to memory and
//! runs that copy inside the window server it finds there. The folder holds
//!
//! - `dukui-speed` and `windowd`, built with test input;
//! - `shipped`: the apps as they ship;
//! - `measured`: the apps of the measuring build (the feature `measure`).

#![forbid(unsafe_code)]

mod cost;
mod desktop;
mod frames;
mod machine;
mod report;
mod rows;
mod stage;

use std::process::ExitCode;

use report::Report;
use rows::{Row, Way};
use stage::Stage;

const USAGE: &str = "usage: dukui-speed list | (desktop | run) [timed | frames] [ROW..]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let passed = match words[..] {
        ["list"] => {
            for row in rows::all() {
                println!("{:20} {}", row.name, row.about);
            }
            Ok(true)
        }
        ["desktop", ref rest @ ..] => asked(rest).and_then(|_| {
            let inside: Vec<&str> = ["run"].into_iter().chain(rest.iter().copied()).collect();
            desktop::run(&inside).map(|status| status.success())
        }),
        ["run", ref rest @ ..] => asked(rest).and_then(|(way, rows)| run(way, &rows)),
        _ => Err(USAGE.to_owned()),
    };
    match passed {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            eprintln!("dukui-speed: {why}");
            ExitCode::FAILURE
        }
    }
}

/// The way and the rows `words` ask for.
fn asked(words: &[&str]) -> Result<(Way, Vec<&'static Row>), String> {
    let (way, names) = match words {
        ["timed", names @ ..] => (Way::Timed, names),
        ["frames", names @ ..] => (Way::Frames, names),
        names => (Way::Counted, names),
    };
    if names.is_empty() {
        return Ok((way, rows::all().filter(|row| row.is_for(way)).collect()));
    }
    let named = names.iter().map(|name| {
        let row = rows::all().find(|row| row.name == *name);
        let row = row.ok_or_else(|| format!("no row is called {name}; `list` names them"))?;
        let is_for = row.is_for(way);
        is_for.then_some(row).ok_or_else(|| format!("{name} is not measured this way"))
    });
    named.collect::<Result<_, _>>().map(|rows| (way, rows))
}

/// Measures `rows` one after another. Returns whether all could be.
fn run(way: Way, rows: &[&Row]) -> Result<bool, String> {
    let itself = std::env::current_exe().map_err(|why| format!("this program's path: {why}"))?;
    let folder = itself.parent().ok_or("this program is in no folder")?;
    let tells = way != Way::Counted;
    let apps = folder.join(if tells { stage::MEASURED } else { "shipped" });
    let mut stage = Stage::new(&apps, tells)?;
    let mut passed = true;
    for row in rows {
        match row.play(&mut stage, way) {
            Ok(report) => report.lines().iter().for_each(|line| println!("{line}")),
            Err(why) => {
                println!("{}", Report::failed(row.name, &why));
                passed = false;
            }
        }
    }
    println!("SPEED-DONE {} rows", rows.len());
    Ok(passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(words: &[&str]) -> Result<(Way, Vec<&'static str>), String> {
        asked(words).map(|(way, rows)| (way, rows.iter().map(|row| row.name).collect()))
    }

    #[test]
    fn rows_are_counted_unless_timed_is_asked_for() {
        assert_eq!(names(&["typing", "idle"]), Ok((Way::Counted, vec!["typing", "idle"])));
        assert_eq!(names(&["timed", "typing"]), Ok((Way::Timed, vec!["typing"])));
        assert_eq!(names(&["frames", "typing"]), Ok((Way::Frames, vec!["typing"])));
    }

    #[test]
    fn no_names_are_every_row_of_the_way() {
        let (way, counted) = names(&[]).unwrap();
        assert_eq!(way, Way::Counted);
        assert!(counted.contains(&"typing") && !counted.contains(&"typing_busy"));
        assert!(names(&["timed"]).unwrap().1.contains(&"typing_busy"));
    }

    #[test]
    fn a_wrong_name_or_way_is_refused() {
        assert!(names(&["typin"]).unwrap_err().starts_with("no row is called typin"));
        assert_eq!(names(&["typing_busy"]).unwrap_err(), "typing_busy is not measured this way");
    }
}
