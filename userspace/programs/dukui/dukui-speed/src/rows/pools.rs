// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The row of DukUI's thread pools under load: how long a frame waits for a
//! CPU while the app's own Background work has them all, and what its pools
//! ran meanwhile.

use std::time::Duration;

use dukui::measure::Frame;

use super::{FIRST, Pace, Play, Row, Way, frames_of, notes};
use crate::frames::Spread;
use crate::report::{Amount, Report};
use crate::stage::Stage;

pub(super) const ROWS: &[Row] = &[Row {
    name: "cores",
    about: "the window redrawn whole, as its edge is dragged, while the app keeps every core busy",
    play: Play::Own { ways: &[Way::Timed], measure: cores },
}];

fn cores(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    let step = notes::set_to_resize(stage, &["--busy"])?;
    let frames = frames_of(stage, FIRST, Pace::timed(200), step)?;
    report.say_spread("waits_build", Spread::of(waits_to_build(&frames)));
    report.say_spread("waits_draw", Spread::of(waits_to_draw(&frames)));
    for (name, jobs) in jobs(&frames) {
        report.say(name, Amount::Times(jobs));
    }
    Ok(())
}

/// From what each frame answers, a new size or an input, to the start of its
/// build.
fn waits_to_build(frames: &[Frame]) -> Vec<Duration> {
    let wait = |frame: &Frame| {
        let asked = frame.record.configured.or(frame.record.input)?;
        let (began, _) = frame.record.build?;
        Some(Duration::from_nanos(began.saturating_sub(asked)))
    };
    frames.iter().filter_map(wait).collect()
}

/// From the end of each frame's build to the render thread's start on it.
fn waits_to_draw(frames: &[Frame]) -> Vec<Duration> {
    let wait = |frame: &Frame| {
        let (_, ended) = frame.record.build?;
        Some(Duration::from_nanos(frame.record.render.saturating_sub(ended)))
    };
    frames.iter().filter_map(wait).collect()
}

/// The jobs each pool started from the first of `frames` to the last, which
/// are one app's. The async runtime's are not counted.
fn jobs(frames: &[Frame]) -> [(&'static str, u64); 4] {
    let of = |frame: Option<&Frame>| {
        let counts = frame.map_or_else(Default::default, |frame| frame.counts);
        [
            counts.urgent_jobs,
            counts.patient_jobs,
            counts.blocking_urgent_jobs,
            counts.blocking_patient_jobs,
        ]
    };
    let (first, last) = (of(frames.first()), of(frames.last()));
    let names = ["jobs_urgent", "jobs_patient", "jobs_blocking_urgent", "jobs_blocking_patient"];
    std::array::from_fn(|pool| (names[pool], last[pool].saturating_sub(first[pool])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frames_waits_are_read_from_its_moments() {
        let mut sized = Frame::default();
        sized.record.configured = Some(100);
        sized.record.build = Some((130, 200));
        sized.record.render = 260;
        // One the render thread drew alone waits for neither.
        let alone = Frame::default();
        let frames = [sized, alone];
        assert_eq!(waits_to_build(&frames), [Duration::from_nanos(30)]);
        assert_eq!(waits_to_draw(&frames), [Duration::from_nanos(60)]);
    }

    #[test]
    fn the_jobs_are_those_between_the_first_and_the_last_frame() {
        let (mut first, mut last) = (Frame::default(), Frame::default());
        first.counts.urgent_jobs = 3;
        (last.counts.urgent_jobs, last.counts.blocking_patient_jobs) = (10, 2);
        assert_eq!(
            jobs(&[first, last]),
            [
                ("jobs_urgent", 7),
                ("jobs_patient", 0),
                ("jobs_blocking_urgent", 0),
                ("jobs_blocking_patient", 2),
            ]
        );
        assert_eq!(jobs(&[]).map(|(_, jobs)| jobs), [0; 4]);
    }
}
