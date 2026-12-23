// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A start of an app as a row: counted by all the CPU time it takes, or
//! timed from before the program is started to the commit of the frame the
//! row waits for.

use std::time::{Duration, Instant};

use dukui::measure::Frame;
use wire_times::SILENCE;

use super::Way;
use crate::cost::{self, Reading};
use crate::frames::Spread;
use crate::machine;
use crate::report::{Amount, Report};
use crate::stage::{Program, Stage};

/// How long a new window rests before anything is read of it.
pub(super) const REST: Duration = Duration::from_secs(2);

/// How long an app may take to draw the frame a timed start waits for.
const PATIENCE: Duration = Duration::from_mins(2);

/// Between two looks for that frame.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// What a timed start is measured up to.
pub(super) struct Shown {
    /// What the row calls the time.
    pub name: &'static str,
    /// How often the app is started.
    pub starts: usize,
    /// Whether a frame is the one.
    pub shows: fn(&Frame) -> bool,
}

/// The first frame, whatever it shows.
pub(super) const FIRST_FRAME: Shown = Shown { name: "first_frame", starts: 20, shows: |_| true };

/// Measures a start of `program` with `args`.
pub(super) fn measure(
    stage: &mut Stage,
    way: Way,
    report: &mut Report,
    program: Program,
    args: &[&str],
    shown: &Shown,
) -> Result<(), String> {
    // The first start reads the program from a disk, which another row is
    // for.
    stage.open(program, args)?;
    if way == Way::Counted {
        count(stage, report, program, args)
    } else {
        time(stage, report, program, args, shown)
    }
}

/// All the CPU time of a start and of what it leaves to do.
fn count(
    stage: &mut Stage,
    report: &mut Report,
    program: Program,
    args: &[&str],
) -> Result<(), String> {
    stage.close()?;
    let before = cost::settled(stage)?;
    stage.open(program, args)?;
    let after = cost::settled(stage)?;
    report.say_cost(&after.since(&before), 1);
    let size = std::fs::metadata(stage.file(program)).map_err(|why| why.to_string())?.len();
    report.say("program", Amount::Bytes(size));
    for app in stage.apps() {
        report.say("read", Amount::Bytes(machine::status(app)?.read));
    }
    Ok(())
}

/// The time from before each start to the commit of the frame `shown` names,
/// and the CPU time until the app has drawn nothing more for a moment.
fn time(
    stage: &mut Stage,
    report: &mut Report,
    program: Program,
    args: &[&str],
    shown: &Shown,
) -> Result<(), String> {
    let mut times = Vec::with_capacity(shown.starts);
    let mut cpu = Duration::ZERO;
    for _ in 0..shown.starts {
        stage.close()?;
        std::thread::sleep(REST);
        let before = Reading::take(stage)?;
        let began = sysapi::time::monotonic_ns();
        stage.open(program, args)?;
        let commit = frame(stage, shown)?.record.commit;
        times.push(Duration::from_nanos(commit.saturating_sub(began)));
        silence(stage)?;
        cpu += Reading::take(stage)?.since(&before).window;
    }
    report.say_spread(shown.name, Spread::of(times));
    report.say_cpu(cpu, u32::try_from(shown.starts).map_err(|why| why.to_string())?);
    Ok(())
}

/// Waits until the app has told of no frame for [`SILENCE`], as the other
/// toolkits' rows wait for theirs.
fn silence(stage: &Stage) -> Result<(), String> {
    let until = Instant::now() + PATIENCE;
    while Instant::now() < until {
        std::thread::sleep(SILENCE);
        let mut drew = false;
        for listener in stage.frames() {
            drew |= !listener.take()?.is_empty();
        }
        if !drew {
            return Ok(());
        }
    }
    Err(format!("the app still drew {PATIENCE:?} after its start"))
}

/// The first frame the app tells that `shown` takes.
fn frame(stage: &Stage, shown: &Shown) -> Result<Frame, String> {
    let until = Instant::now() + PATIENCE;
    loop {
        for listener in stage.frames() {
            if let Some(frame) = listener.take()?.into_iter().find(shown.shows) {
                return Ok(frame);
            }
        }
        if Instant::now() >= until {
            return Err(format!("the app drew no {} in {PATIENCE:?}", shown.name));
        }
        std::thread::sleep(LOOK_AGAIN);
    }
}
