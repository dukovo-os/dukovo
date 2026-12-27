// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Frames panel: the window's last frames, each with how long its
//! views, its layout, its drawing and the render thread's part took,
//! against the time section 44 of the design gives them.
//!
//! The UI thread's steps come from the [`Recorder`](super::record), and the
//! render thread's from the window's frame timeline, which knows a frame by
//! when it was built. A line's key is the frame's number.

use super::record::Built;
use super::seen::{Chart, Fact, Key, Line, Outline, Steps, message, tenths};
use crate::Text;
use crate::render::Record;

/// How many frames show, and so are in the figures over them.
const MOST: usize = 120;

/// The time building and drawing a frame may take, in milliseconds, for 99
/// frames in 100 (section 44), at 60 Hz and at 120 Hz and over.
const BUDGET: f64 = 12.0;
const BUDGET_FAST: f64 = 7.0;

/// The refresh under which a screen is a fast one, in nanoseconds: between
/// those of 90 and 120 Hz.
const FAST: u64 = 9_500_000;

/// One frame, from what each thread knows of it.
#[derive(Clone, Copy, Debug)]
struct Frame {
    /// In the order they ran, in milliseconds.
    steps: Steps,
    record: Record,
}

impl Frame {
    /// The frame `record` tells of, whose UI thread's part is among
    /// `built`: none is for a frame the render thread drew by itself, nor
    /// for one from before the inspector opened.
    fn of(record: Record, built: &[Built]) -> Frame {
        let ms = |nanoseconds: u64| nanoseconds as f64 / 1e6;
        let drawn = ms(record.commit.saturating_sub(record.render));
        let Some((begun, handed)) = record.build else {
            return Frame { steps: [0.0, 0.0, 0.0, drawn], record };
        };
        let steps = match built.iter().find(|built| built.build == (begun, handed)) {
            Some(built) => [
                built.views.as_secs_f64() * 1e3,
                ms(built.laid_out.saturating_sub(begun)),
                ms(handed.saturating_sub(built.laid_out)),
                drawn,
            ],
            None => [0.0, 0.0, ms(handed.saturating_sub(begun)), drawn],
        };
        Frame { steps, record }
    }

    fn took(&self) -> f64 {
        self.steps.iter().sum()
    }

    /// From the input it answers to when it showed, in milliseconds.
    fn answered(&self) -> Option<f64> {
        let (input, shown) = (self.record.input?, self.record.presented?);
        Some(shown.saturating_sub(input) as f64 / 1e6)
    }
}

/// The panel's content.
pub(crate) struct Frames {
    pub(crate) outline: Outline,
    pub(crate) summary: Vec<Text>,
    pub(crate) facts: Vec<Fact>,
    pub(crate) chart: Chart,
}

/// The window's frames, of which the render thread drew `records`, the
/// oldest first, and the UI thread built `built`, on a screen that
/// refreshes every `refresh` nanoseconds; with what is told of `chosen`.
pub(crate) fn frames(
    records: &[Record],
    built: &[Built],
    refresh: u64,
    chosen: Option<Key>,
) -> Frames {
    let budget = if refresh < FAST { BUDGET_FAST } else { BUDGET };
    // The frames that show only the inspector's marks say nothing of the
    // app's.
    let of_app = records.iter().rev().filter(|record| !record.marks);
    let mut frames: Vec<Frame> =
        of_app.take(MOST).map(|record| Frame::of(*record, built)).collect();
    frames.reverse();
    let mut outline = Outline::default();
    for frame in frames.iter().rev() {
        let slow = frame.took() > budget;
        let how = match () {
            () if frame.record.discarded => "frame-discarded",
            () if frame.record.missed() => "frame-missed",
            () if slow => "frame-slow",
            () => "frame-took",
        };
        let title = message("frame").arg("number", frame.record.number);
        let note = message(how).arg("time", tenths(frame.took()));
        let line = Line::new(title).note(Some(note)).wrong(slow || frame.record.missed());
        outline.add(None, frame.record.number, line);
    }
    let took: Vec<f64> = frames.iter().map(Frame::took).collect();
    let answered: Vec<f64> = frames.iter().filter_map(Frame::answered).collect();
    let figures = |name: &str, times: &[f64]| {
        message(name).arg("median", tenths(part(times, 0.5))).arg("p99", tenths(part(times, 0.99)))
    };
    let missed = frames.iter().filter(|frame| frame.record.missed()).count();
    let mut summary = vec![figures("frames-took", &took).arg("budget", tenths(budget))];
    if !answered.is_empty() {
        summary.push(figures("frames-answered", &answered));
    }
    summary.push(message("frames-missed").arg("missed", missed).arg("count", frames.len()));
    summary.push(message("chart-steps"));
    let chosen = frames.iter().find(|frame| chosen == Some(frame.record.number));
    Frames {
        outline,
        summary,
        facts: chosen.map_or_else(Vec::new, facts_of),
        chart: Chart { frames: frames.iter().map(|frame| frame.steps).collect(), budget },
    }
}

fn facts_of(frame: &Frame) -> Vec<Fact> {
    let ms = |time: f64| message("ms").arg("time", (time * 100.0).round() / 100.0);
    let mut facts: Vec<Fact> = ["views-took", "layout-took", "drawing-took", "render-took"]
        .into_iter()
        .zip(frame.steps)
        .map(|(name, time)| Fact::new(name, ms(time)))
        .collect();
    facts.extend(frame.answered().map(|time| Fact::new("answered", ms(time))));
    let record = &frame.record;
    let count = |name: &str, of: u64| Fact::new(name, Text::data(&of.to_string()));
    facts.push(count("pixels", record.damage));
    facts.push(count("buffers", record.made.into()));
    facts.push(count("layers", record.layers.into()));
    facts
}

/// The time that `share` of `times` are at or under; 0 of none.
fn part(times: &[f64], share: f64) -> f64 {
    let mut times = times.to_vec();
    times.sort_by(f64::total_cmp);
    let at = (times.len() as f64 * share).ceil() as usize;
    times.get(at.saturating_sub(1)).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ids::InstanceId;

    const MS: u64 = 1_000_000;

    fn record(number: u64, build: Option<(u64, u64)>, render: u64, took: u64) -> Record {
        Record { number, build, render, commit: render + took, ..Record::default() }
    }

    #[test]
    fn a_frame_s_steps_come_from_both_threads() {
        let built = Built {
            window: InstanceId::new(),
            build: (10 * MS, 15 * MS),
            laid_out: 12 * MS,
            views: Duration::from_millis(1),
        };
        let records = [
            record(1, Some((10 * MS, 15 * MS)), 16 * MS, 3 * MS),
            record(2, None, 30 * MS, 4 * MS),
            record(3, Some((1, MS + 1)), 40 * MS, 20 * MS),
        ];
        let shown = frames(&records, &[built], 16 * MS, Some(1));
        assert_eq!(
            shown.chart.frames,
            [[1.0, 2.0, 3.0, 3.0], [0.0, 0.0, 0.0, 4.0], [0.0, 0.0, 1.0, 20.0]]
        );
        assert_eq!(shown.outline.roots, [3, 2, 1], "the newest is first");
        assert!(shown.outline.line(3).unwrap().wrong, "over the 12 ms a frame has at 60 Hz");
        assert!(!shown.outline.line(1).unwrap().wrong);
        assert_eq!(shown.facts.len(), 7);
        assert!(frames(&records[..1], &[built], 8 * MS, None).outline.line(1).unwrap().wrong);
    }

    #[test]
    fn a_frame_that_shows_only_the_inspectors_marks_is_none_of_the_apps() {
        let marks = Record { marks: true, ..record(2, Some((1, 2)), 3, 1) };
        let shown = frames(&[record(1, Some((0, 1)), 1, 1), marks], &[], 16 * MS, None);
        assert_eq!(shown.outline.roots, [1]);
    }

    #[test]
    fn a_frame_that_showed_late_is_a_missed_one() {
        let late = Record { predicted: 5, presented: Some(16 * MS), ..record(1, None, 1, 1) };
        let shown = frames(&[late], &[], 16 * MS, None);
        assert!(shown.outline.line(1).unwrap().wrong);
    }

    #[test]
    fn a_part_of_the_times_is_the_one_they_are_at_or_under() {
        let times: Vec<f64> = (1..=100).rev().map(f64::from).collect();
        assert_eq!((part(&times, 0.5), part(&times, 0.99)), (50.0, 99.0));
        assert_eq!(part(&[], 0.5), 0.0);
        assert_eq!(part(&[7.0], 0.99), 7.0);
    }
}
