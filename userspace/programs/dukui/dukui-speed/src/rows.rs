// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of the speed report (section 44.1 of DukUI's design), and how
//! one is played.
//!
//! Most rows are steps: something a person does, over and over, on a stage
//! that was set for it. Such a row is counted (the CPU time of a step,
//! `cost.rs`) or timed (the times of its frames, `frames.rs`), by the same
//! steps. The others measure themselves.

mod atlas;
mod counter;
mod desktop;
mod editor;
mod game;
mod hung;
mod many;
mod motion;
mod notes;
mod pictures;
mod pools;
mod redraw;
mod start;
mod window;

use std::time::Duration;

use dukui::measure::Frame;
use sysapi::time::monotonic_ns;
use wire_times::{Input, answers, sizes};

use crate::cost::{self, Reading};
use crate::frames::Times;
use crate::report::Report;
use crate::stage::Stage;

/// How a row is measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// By the CPU time it takes, in the apps as they ship.
    Counted,
    /// By the clock, in the apps of the measuring build.
    Timed,
    /// By every frame of the steps that are counted, in the apps of the
    /// measuring build: what a count that grew is made of.
    Frames,
    /// By the clock too, but read from what passes between the apps as they
    /// ship and the window server, as the apps of other toolkits are timed
    /// (`tools/twins/drive`): no toolkit's own word is taken for it.
    Wire,
}

/// What a step asks of an app, whose answer is read off the wire.
#[derive(Clone, Copy, Debug)]
pub enum Asks {
    /// An input, which the last frame before silence answers. A step comes
    /// once the one before is answered.
    Input(Input),
    /// A size, which the frame that acknowledges it answers.
    Size,
}

/// What a row does each time, given how many times it did before.
type Step = Box<dyn FnMut(&mut Stage, u32) -> Result<(), String>>;

/// How many steps a row has, and how far apart they are.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    steps: u32,
    every: Duration,
}

impl Pace {
    const fn new(steps: u32, every: Duration) -> Pace {
        Pace { steps, every }
    }

    /// The pace of most rows: slow enough that the frame of a step ends before
    /// the next, so that two steps are never drawn as one, and no multiple of
    /// a display's refresh, so that the steps come at every moment between two
    /// of them. What a step costs depends on that moment: at 100 ms every step
    /// of a boot came at the same one, and hovering cost one of two amounts,
    /// 3 percent apart.
    const fn slow(steps: u32) -> Pace {
        Pace::new(steps, Duration::from_millis(103))
    }
}

/// How a row is played.
#[derive(Clone, Copy)]
pub enum Play {
    /// Steps on a stage `set` makes ready.
    Steps {
        /// The steps when the row is counted, if it is.
        counted: Option<Pace>,
        /// The steps when it is timed.
        timed: Option<Pace>,
        /// What a step asks, when it is timed off the wire too, beside the
        /// same row of other toolkits.
        wire: Option<Asks>,
        /// Opens the apps, brings them to where the row starts, and returns
        /// what each step does.
        set: fn(&mut Stage) -> Result<Step, String>,
    },
    /// The row's own way, the same for both builds or for one.
    Own {
        /// Whether it is measured when rows are counted, and when timed.
        ways: &'static [Way],
        /// Measures it.
        measure: fn(&mut Stage, Way, &mut Report) -> Result<(), String>,
    },
}

/// One row of the report.
#[derive(Clone, Copy)]
pub struct Row {
    /// Its name, one word.
    pub name: &'static str,
    /// What it is, for `dukui-speed list`.
    pub about: &'static str,
    /// How it is played.
    pub play: Play,
}

/// Every row, in the order they are played.
pub fn all() -> impl Iterator<Item = &'static Row> {
    let first = [counter::ROWS, notes::ROWS, editor::ROWS, window::ROWS, pictures::ROWS];
    let more = [motion::ROWS, game::ROWS, many::ROWS, hung::ROWS, redraw::ROWS, pools::ROWS];
    let last = [desktop::ROWS, atlas::ROWS, atlas::photos::ROWS, atlas::search::ROWS];
    first.into_iter().chain(more).chain(last).flatten()
}

impl Row {
    /// Whether the row is measured in the way `way`.
    pub fn is_for(&self, way: Way) -> bool {
        match (self.play, way) {
            (Play::Steps { counted, .. }, Way::Counted | Way::Frames) => counted.is_some(),
            (Play::Steps { timed, .. }, Way::Timed) => timed.is_some(),
            (Play::Steps { wire, .. }, Way::Wire) => wire.is_some(),
            (Play::Own { ways, .. }, way) => ways.contains(&way),
        }
    }

    /// Plays the row on `stage`, which has no app open, and closes the apps
    /// it opened. Returns the row's lines.
    ///
    /// # Errors
    ///
    /// Why it could not be measured.
    pub fn play(&self, stage: &mut Stage, way: Way) -> Result<Report, String> {
        let mut report = Report::new(self.name);
        stage.begin(way)?;
        let played = match self.play {
            Play::Steps { counted, timed, wire, set } => {
                set(stage).and_then(|step| match (way, counted, timed, wire) {
                    (Way::Counted, Some(pace), ..) => count(stage, pace, step, &mut report),
                    (Way::Timed, _, Some(pace), _) => time(stage, pace, step, &mut report),
                    (Way::Frames, Some(pace), ..) => list(stage, pace, step, &mut report),
                    (Way::Wire, .., Some(asks)) => watch(stage, asks, step, &mut report),
                    _ => Err("the row has no steps for this way".to_owned()),
                })
            }
            Play::Own { measure, .. } => measure(stage, way, &mut report),
        };
        // The apps end before the next row, also after a failure, which is
        // then the one to tell.
        let closed = stage.close();
        played.and(closed).map(|()| report)
    }
}

/// Counts what each step costs. The steps are done once before, so that what
/// only the first of them makes, such as the pictures of letters, is not
/// spread over the count.
fn count(stage: &mut Stage, pace: Pace, mut step: Step, report: &mut Report) -> Result<(), String> {
    cost::pace(pace.steps, pace.every, |number| step(stage, number))?;
    let before = cost::settled(stage)?;
    cost::pace(pace.steps, pace.every, |number| step(stage, pace.steps + number))?;
    let after = cost::settled_since(stage, &before)?;
    report.say_cost(&after.since(&before), pace.steps);
    Ok(())
}

/// How long a timed row rests before its steps and after them: a frame's
/// line comes once the window server says that it showed.
const REST: Duration = Duration::from_secs(2);

/// The steps before those that are timed: an edge dragged out and back, so
/// that a row that drags one leaves the window as large as it was. The window
/// server opens the app's next window as large as its last one.
const FIRST: u32 = 2 * notes::DRAGS;

/// Times the frames of each step.
fn time(stage: &mut Stage, pace: Pace, step: Step, report: &mut Report) -> Result<(), String> {
    report.say_times(&Times::of(&frames_of(stage, FIRST, pace, step)?));
    Ok(())
}

/// The steps of a row that is timed off the wire, as many as the other
/// toolkits' apps are given.
const WATCHED: u32 = 200;

/// Between two steps that ask for a size, which need no silence.
const BETWEEN_SIZES: Duration = Duration::from_millis(103);

/// Times what answers each step off the wire.
fn watch(stage: &mut Stage, asks: Asks, mut step: Step, report: &mut Report) -> Result<(), String> {
    let wire = stage.wire()?;
    wire.settle();
    wire.forget();
    let before = Reading::take(stage)?;
    for number in 0..WATCHED {
        let sent = monotonic_ns();
        step(stage, number)?;
        match asks {
            Asks::Input(_) => stage.wire()?.settle_after(sent),
            Asks::Size => std::thread::sleep(BETWEEN_SIZES),
        }
    }
    let wire = stage.wire()?;
    wire.settle();
    let answers = match asks {
        Asks::Input(input) => answers(wire.passed(), input),
        Asks::Size => sizes(wire.passed()),
    };
    if answers.times.is_empty() {
        return Err("nothing answered a step on the wire".to_owned());
    }
    report.say_answers(&answers);
    report.say_cpu(Reading::take(stage)?.since(&before).window, WATCHED);
    Ok(())
}

/// Lists the frames of the steps that are counted.
fn list(stage: &mut Stage, pace: Pace, step: Step, report: &mut Report) -> Result<(), String> {
    frames_of(stage, pace.steps, pace, step)?.iter().for_each(|frame| report.say_frame(frame));
    Ok(())
}

/// The frames the apps drew for the steps of `pace`, after `first` steps
/// whose frames are not told.
fn frames_of(
    stage: &mut Stage,
    first: u32,
    pace: Pace,
    mut step: Step,
) -> Result<Vec<Frame>, String> {
    cost::pace(first, pace.every, |number| step(stage, number))?;
    std::thread::sleep(REST);
    for listener in stage.frames() {
        listener.take()?;
    }
    cost::pace(pace.steps, pace.every, |number| step(stage, first + number))?;
    std::thread::sleep(REST);
    let mut frames = Vec::new();
    for listener in stage.frames() {
        frames.extend(listener.take()?);
    }
    if frames.is_empty() { Err("the app drew no frame".to_owned()) } else { Ok(frames) }
}

/// What the machine does in `span` with nothing asked of it.
fn rest(stage: &Stage, span: Duration) -> Result<cost::Passed, String> {
    let before = Reading::take(stage)?;
    std::thread::sleep(span);
    Ok(Reading::take(stage)?.since(&before))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn each_row_has_a_name_of_its_own_that_is_one_word() {
        let mut names = BTreeSet::new();
        for row in all() {
            assert!(names.insert(row.name), "two rows are called {}", row.name);
            let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
            assert!(row.name.chars().all(word), "{}", row.name);
            assert!(!row.about.is_empty(), "{}", row.name);
        }
    }

    #[test]
    fn each_row_is_measured_in_some_way() {
        for row in all() {
            assert!(row.is_for(Way::Counted) || row.is_for(Way::Timed), "{}", row.name);
        }
    }
}
