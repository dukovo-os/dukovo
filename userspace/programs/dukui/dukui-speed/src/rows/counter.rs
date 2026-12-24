// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of the counter: what the smallest app costs to start, to keep
//! and to point at.

use std::time::Duration;

use dukui_driver::command::Button;
use dukui_speed::COUNTER;
use wire_times::Input;

use super::start::{self, FIRST_FRAME, REST};
use super::{Asks, Pace, Play, Row, Step, Way, rest};
use crate::machine;
use crate::report::{Amount, Report};
use crate::stage::{Place, Program, Stage};

const PROGRAM: Program = Program { file: "speed-counter", app_id: COUNTER };

/// How often the pointer moves before the row rests.
const MOVES: u32 = 50;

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
            counted: Some(Pace::counted(MOVES)),
            timed: Some(Pace::timed(200)),
            wire: Some(Asks::Input(Input::Motion)),
            set: hover,
        },
    },
    Row {
        name: "tips",
        about: "the pointer moves from one button to another, whose tips follow at once",
        play: Play::Steps {
            counted: Some(Pace::counted(MOVES)),
            timed: None,
            wire: None,
            set: tips,
        },
    },
    Row {
        name: "memory_counter",
        about: "the counter's memory after its start, after a minute at rest and with a menu open",
        play: Play::Own { ways: &[Way::Counted], measure: memory },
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

/// Opens the counter and finds its two buttons.
fn buttons(stage: &mut Stage) -> Result<(u32, [Place; 2]), String> {
    let window = stage.open(PROGRAM, &[])?;
    let decrement = stage.find(window, "button", "Decrement")?;
    Ok((window, [decrement, stage.find(window, "button", "Increment")?]))
}

/// The row rests with the pointer on the count, which has no tip: a button's
/// would show there, and the next button's at once.
fn hover(stage: &mut Stage) -> Result<Step, String> {
    let (window, places) = buttons(stage)?;
    let count = stage.find(window, "heading", "Count: 0")?;
    Ok(Box::new(move |stage, number| {
        let rests = number % MOVES == MOVES - 1;
        stage.point(if rests { count } else { places[number as usize % places.len()] })
    }))
}

fn tips(stage: &mut Stage) -> Result<Step, String> {
    let (_, places) = buttons(stage)?;
    Ok(Box::new(move |stage, number| stage.point(places[number as usize % places.len()])))
}

fn memory(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    let window = stage.open(PROGRAM, &[])?;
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
pub(super) fn say_memory(stage: &Stage, report: &mut Report, when: &str) -> Result<(), String> {
    for app in stage.apps() {
        let shared = say_own_memory(app, report, when)?;
        report.say(&format!("windows{when}"), Amount::Kib(shared));
    }
    Ok(())
}

/// The first two of these of the process `of`. Returns the third.
pub(super) fn say_own_memory(of: u32, report: &mut Report, when: &str) -> Result<u64, String> {
    let memory = machine::memory(of)?;
    if memory.program == 0 {
        // A program whose file can be written has pages of its own.
        return Err("the app's program is not shared: its file must have no write bits".into());
    }
    report.say(&format!("private{when}"), Amount::Kib(memory.private + memory.swapped));
    report.say(&format!("program{when}"), Amount::Kib(memory.program));
    Ok(memory.shared)
}

fn idle(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    stage.open(PROGRAM, &[])?;
    std::thread::sleep(Duration::from_secs(10));
    let passed = rest(stage, Duration::from_mins(1))?;
    report.say("wakes", Amount::Times(passed.wakes));
    if way == Way::Timed {
        report.say_cpu(passed.window, 1);
    }
    report.say_cost(&passed, 1);
    Ok(())
}
