// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frame timeline: each recent frame's times, damage and buffers
//! (section 39.4), which `dukui::testing` and the speed rows read.

use std::collections::VecDeque;

/// The frames a timeline keeps.
const KEPT: usize = 256;

/// How far, in nanoseconds, the stamp of a frame that showed at its refresh
/// may lie after the refresh predicted, which is counted from an earlier
/// stamp: some microseconds, and far from the 4 milliseconds between two
/// refreshes of a 240 Hz screen.
const DRIFT: u64 = 1_000_000;

/// One frame, as the render thread drew it. Times are nanoseconds on the
/// monotonic clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Record {
    /// The frame's number.
    pub number: u64,
    /// When the earliest input it answers came.
    pub input: Option<u64>,
    /// When the earliest configure that gave the window another size, and
    /// that this frame is the first to answer, came.
    pub configured: Option<u64>,
    /// When the UI thread started and finished building it; none for a
    /// frame the render thread drew by itself.
    pub build: Option<(u64, u64)>,
    /// When the render thread started drawing it.
    pub render: u64,
    /// When it was committed.
    pub commit: u64,
    /// The refresh it was drawn for.
    pub predicted: u64,
    /// When it showed, once the window server says.
    pub presented: Option<u64>,
    /// Whether it never showed.
    pub discarded: bool,
    /// Whether it shows nothing new but the inspector's own marks.
    pub marks: bool,
    /// The pixels it drew.
    pub damage: u64,
    /// The buffers made for it.
    pub made: u32,
    /// The window's layers with pixels of their own after it.
    pub layers: u32,
}

impl Record {
    /// Whether it showed later than the refresh it was drawn for: a
    /// missed frame.
    #[must_use]
    pub fn missed(&self) -> bool {
        self.presented.is_some_and(|presented| presented > self.predicted + DRIFT)
    }
}

/// A window's recent frames, oldest first.
#[derive(Clone, Debug, Default)]
pub(crate) struct Timeline {
    records: VecDeque<Record>,
}

impl Timeline {
    /// Adds a frame, forgetting the oldest past the kept.
    pub(crate) fn push(&mut self, record: Record) {
        if self.records.len() == KEPT {
            self.records.pop_front();
        }
        self.records.push_back(record);
    }

    /// The frame `number`, if it is kept, showed at `time`.
    pub(crate) fn presented(&mut self, number: u64, time: u64) -> Option<&Record> {
        let record = self.find(number)?;
        record.presented = Some(time);
        Some(record)
    }

    /// The frame `number`, if it is kept, never showed.
    pub(crate) fn discarded(&mut self, number: u64) -> Option<&Record> {
        let record = self.find(number)?;
        record.discarded = true;
        Some(record)
    }

    /// Its frames, oldest first.
    pub(crate) fn records(&self) -> impl DoubleEndedIterator<Item = &Record> {
        self.records.iter()
    }

    /// The frames of which nothing was heard yet, oldest first.
    pub(crate) fn unheard(&self) -> impl Iterator<Item = &Record> {
        self.records.iter().filter(|record| record.presented.is_none() && !record.discarded)
    }

    fn find(&mut self, number: u64) -> Option<&mut Record> {
        self.records.iter_mut().rev().find(|record| record.number == number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timeline_keeps_the_recent_frames_and_hears_how_they_showed() {
        let mut timeline = Timeline::default();
        let refresh = 4_000_000;
        for number in 0..300 {
            timeline.push(Record { number, predicted: number * refresh, ..Record::default() });
        }
        assert_eq!(timeline.records().count(), KEPT);
        assert_eq!(timeline.records().next().map(|record| record.number), Some(44));
        timeline.presented(299, 299 * refresh + 5_000);
        timeline.presented(298, 299 * refresh);
        timeline.discarded(297);
        timeline.presented(1, 5);
        let last: Vec<&Record> = timeline.records().rev().take(3).collect();
        assert!(!last[0].missed() && last[1].missed() && last[2].discarded);
        assert_eq!(timeline.unheard().last().map(|record| record.number), Some(296));
        assert_eq!(timeline.unheard().count(), KEPT - 3);
    }
}
