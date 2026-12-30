// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of motion: a mark that a spring moves, in a window, in a list's row
//! and in a dialog (`dukui_speed::motion`), while the app computes, and in a
//! window that is minimized. What moves is measured for [`SPAN`], not by
//! steps.

use std::time::Duration;

use dukui::measure::Frame;
use dukui_driver::command::Button;
use dukui_speed::MOTION;
use dukui_speed::motion::{COMPUTE_KEYS, DONE, SHOW};

use super::{Play, Row, Way, rest};
use crate::cost;
use crate::frames::Times;
use crate::report::{Amount, Report};
use crate::stage::{Program, Stage};

const PROGRAM: Program = Program { file: "speed-motion", app_id: MOTION };

/// How long motion is measured for.
const SPAN: Duration = Duration::from_secs(10);

/// How long an app is left after what set it moving, past the buffers that
/// are dropped 2 seconds after a window's last frame.
const SETTLE: Duration = Duration::from_secs(3);

/// How long a minimized window is left, past the buffers that are dropped 30
/// seconds after its last frame.
const DROPPED: Duration = Duration::from_secs(35);

/// The fewest frames that what moves draws in [`SPAN`]: half of a screen's
/// 60 a second.
const MOVING: usize = 300;

/// The ways of a row in which something moves by itself.
pub(super) const MOVES: &[Way] = &[Way::Counted, Way::Timed, Way::Frames];

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "motion",
        about: "a mark in a window moves for ten seconds",
        play: Play::Own { ways: MOVES, measure: in_window },
    },
    Row {
        name: "motion_row",
        about: "a mark in a list's row moves for ten seconds",
        play: Play::Own { ways: MOVES, measure: in_row },
    },
    Row {
        name: "motion_dialog",
        about: "a mark in a dialog moves for ten seconds",
        play: Play::Own { ways: MOVES, measure: in_dialog },
    },
    Row {
        name: "motion_busy",
        about: "a mark moves while the app computes on its UI thread for 300 ms each second",
        play: Play::Own { ways: &[Way::Timed, Way::Frames], measure: while_computing },
    },
    Row {
        name: "hidden",
        about: "a window in which a mark moves is minimized for a minute",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: hidden },
    },
];

/// Opens the app and waits until it shows.
fn open(stage: &mut Stage, args: &[&str]) -> Result<u32, String> {
    let window = stage.open(PROGRAM, args)?;
    stage.find(window, "button", SHOW)?;
    Ok(window)
}

fn in_window(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    open(stage, &[])?;
    moving(stage, way, report)
}

fn in_row(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    open(stage, &["--row"])?;
    moving(stage, way, report)
}

fn in_dialog(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let window = open(stage, &[])?;
    let show = stage.find(window, "button", SHOW)?;
    stage.click(Button::Left, show)?;
    let dialog = stage.new_window(PROGRAM, &[window])?;
    stage.find(dialog, "button", DONE)?;
    stage.put_pointer_away()?;
    moving(stage, way, report)
}

/// The cost of a second of the motion that runs, or its frames' times, or
/// its frames.
pub(super) fn moving(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    std::thread::sleep(SETTLE);
    if way == Way::Counted {
        let seconds = u32::try_from(SPAN.as_secs()).map_err(|why| why.to_string())?;
        report.say_cost(&rest(stage, SPAN)?, seconds);
        return Ok(());
    }
    time(stage, way, report, |_| {
        std::thread::sleep(SPAN);
        Ok(())
    })
}

fn while_computing(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let window = open(stage, &[])?;
    stage.wait_active(window)?;
    std::thread::sleep(SETTLE);
    let seconds = u32::try_from(SPAN.as_secs()).map_err(|why| why.to_string())?;
    time(stage, way, report, |stage| {
        cost::pace(seconds, Duration::from_secs(1), |_| stage.press(COMPUTE_KEYS))
    })
}

/// The times of the frames drawn while `meanwhile` runs, which takes
/// [`SPAN`], or each of them for [`Way::Frames`].
fn time(
    stage: &mut Stage,
    way: Way,
    report: &mut Report,
    meanwhile: impl FnOnce(&mut Stage) -> Result<(), String>,
) -> Result<(), String> {
    told(stage)?;
    meanwhile(stage)?;
    let frames = told(stage)?;
    if frames.len() < MOVING {
        return Err(format!("nothing moves: {} frames in {SPAN:?}", frames.len()));
    }
    if way == Way::Frames {
        frames.iter().for_each(|frame| report.say_frame(frame));
    } else {
        report.say_times(&Times::of(&frames));
    }
    Ok(())
}

/// The frames the apps told since the last time.
fn told(stage: &Stage) -> Result<Vec<Frame>, String> {
    let mut frames = Vec::new();
    for listener in stage.frames() {
        frames.extend(listener.take()?);
    }
    Ok(frames)
}

fn hidden(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let window = open(stage, &[])?;
    stage.minimize(window)?;
    std::thread::sleep(DROPPED);
    told(stage)?;
    let passed = rest(stage, Duration::from_mins(1))?;
    report.say("wakes", Amount::Times(passed.wakes));
    if way == Way::Timed {
        let frames = told(stage)?.len();
        report.say("frames", Amount::Times(frames.try_into().unwrap_or(u64::MAX)));
    }
    report.say_cost(&passed, 1);
    Ok(())
}
