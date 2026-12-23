// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of the counter: what the smallest app costs to start, to keep
//! and to point at.

use std::time::Duration;

use dukui_driver::command::Button;
use dukui_speed::COUNTER;

use super::start::{self, FIRST_FRAME, REST};
use super::{Pace, Play, Row, Step, Way, rest};
use crate::machine;
use crate::report::{Amount, Report};
use crate::stage::{Program, Stage};

const PROGRAM: Program = Program { file: "speed-counter", app_id: COUNTER };

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "start_counter",
        about: "the counter from the start of its program to its first frame",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: start },
    },
    Row {
        name: "hover",
        about: "the pointer moves from one button to another, whose glow comes and goes",
        play: Play::Steps {
            counted: Some(Pace::counted(50)),
            timed: Some(Pace::timed(200)),
            set: hover,
        },
    },
    Row {
        name: "memory_counter",
        about: "the counter's memory after its start, after a minute at rest and with a menu open",
        play: Play::Own { ways: &[Way::Counted], measure: memory },
    },
    Row {
        name: "memory_japanese",
        about: "the counter's memory with one label in Japanese, which takes a font more",
        play: Play::Own { ways: &[Way::Counted], measure: memory_japanese },
    },
    Row {
        name: "idle",
        about: "a window open and nothing moving, for a minute",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: idle },
    },
];

fn start(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    start::measure(stage, way, report, PROGRAM, &[], &FIRST_FRAME)
}

fn hover(stage: &mut Stage) -> Result<Step, String> {
    let window = stage.open(PROGRAM, &[])?;
    let places =
        [stage.find(window, "button", "Decrement")?, stage.find(window, "button", "Increment")?];
    Ok(Box::new(move |stage, number| stage.point(places[number as usize % places.len()])))
}

fn memory(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    memory_of(stage, report, &[])
}

fn memory_japanese(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    memory_of(stage, report, &["--japanese"])
}

/// The counter's memory, started with `args`.
fn memory_of(stage: &mut Stage, report: &mut Report, args: &[&str]) -> Result<(), String> {
    let window = stage.open(PROGRAM, args)?;
    std::thread::sleep(REST);
    say_memory(stage, report, "")?;
    std::thread::sleep(Duration::from_mins(1));
    say_memory(stage, report, "_idle")?;
    let heading = stage.find(window, "heading", "Count: 0")?;
    stage.click(Button::Right, heading)?;
    stage.find(window, "menu-item", "Increment")?;
    std::thread::sleep(REST);
    say_memory(stage, report, "_menu")
}

/// The app's memory now, each number's name ended with `when`: the pages
/// only it holds, those of its program, which every copy of it shares, and
/// those it shares otherwise, which are its windows' pictures.
fn say_memory(stage: &Stage, report: &mut Report, when: &str) -> Result<(), String> {
    for app in stage.apps() {
        let memory = machine::memory(app)?;
        if memory.program == 0 {
            // A program whose file can be written has pages of its own.
            return Err("the app's program is not shared: its file must have no write bits".into());
        }
        report.say(&format!("private{when}"), Amount::Kib(memory.private + memory.swapped));
        report.say(&format!("program{when}"), Amount::Kib(memory.program));
        report.say(&format!("windows{when}"), Amount::Kib(memory.shared));
    }
    Ok(())
}

fn idle(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    stage.open(PROGRAM, &[])?;
    std::thread::sleep(Duration::from_secs(10));
    let passed = rest(stage, Duration::from_mins(1))?;
    report.say("wakes", Amount::Times(passed.wakes));
    report.say_cost(&passed, 1);
    Ok(())
}
