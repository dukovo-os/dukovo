// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What led to each frame, and which of them missed their time.

use std::collections::HashMap;

use super::{Doing, Frame, Lost, Thing, Time, Timed, Trace};

/// The longest that a screen shows one picture for what a frame says of it
/// to be believed: ten a second.
const REFRESH_MOST: u64 = 100_000_000;

/// How long the screen shows a picture if no frame says so: 60 a second.
const REFRESH: u64 = 16_666_667;

/// How long the screen shows one picture: what most frames say.
fn refresh(frames: &[Frame]) -> u64 {
    let mut said: Vec<u64> = frames
        .iter()
        .map(|frame| frame.refresh_ns)
        .filter(|&refresh| refresh > 0 && refresh <= REFRESH_MOST)
        .collect();
    let middle = said.len() / 2;
    if said.is_empty() { REFRESH } else { *said.select_nth_unstable(middle).1 }
}

/// Has each frame begin with what led to it, and counts the pictures that
/// each missed. `spans` and `frames` of `trace` are in order.
pub(crate) fn join(trace: &mut Trace) {
    trace.refresh_ns = refresh(&trace.frames);
    let process = |thread: u32| trace.threads.get(thread as usize).map(|thread| thread.process);
    // The turns of each process, and when the building of its last frame
    // began: that frame took what came before.
    let mut processes: HashMap<Option<u64>, (Vec<Time>, u64)> = HashMap::new();
    for span in trace.spans.iter().filter(|span| span.doing == Doing::Turn) {
        processes.entry(process(span.thread)).or_default().0.push(span.time());
    }
    let mut frames = std::mem::take(&mut trace.frames);
    for frame in &mut frames {
        let built = frame.built_ns;
        let (turns, taken) = processes.entry(process(frame.thread)).or_default();
        let mut start = built;
        let last = turns.partition_point(|turn| turn.start < built);
        for turn in turns[..last].iter().rev() {
            // A window is built at most a picture's time after its turn:
            // before a longer pause the app did something else.
            if turn.start < *taken || start.saturating_sub(turn.end) > trace.refresh_ns {
                break;
            }
            start = turn.start;
        }
        *taken = built;
        let said = (1..=REFRESH_MOST).contains(&frame.refresh_ns);
        let refresh = if said { frame.refresh_ns } else { trace.refresh_ns };
        let is_shown = frame.due_ns > 0 && frame.shown_ns > 0;
        let late = if is_shown { frame.shown_ns.saturating_sub(frame.due_ns) } else { 0 };
        let missed = (built - start) / refresh + late.saturating_add(refresh / 2) / refresh;
        frame.took_ns = frame.time().end.saturating_sub(start);
        frame.start_ns = start;
        frame.missed = u32::try_from(missed).unwrap_or(u32::MAX);
    }
    frames.sort_by_key(|frame| frame.start_ns);
    trace.frames = frames;
}

/// The stretches of all late frames.
pub(crate) struct LateTimes(Vec<Time>);

impl LateTimes {
    pub(crate) fn of(trace: &Trace) -> LateTimes {
        let mut times: Vec<Time> = Vec::new();
        for frame in trace.frames.iter().filter(|frame| frame.missed > 0) {
            let time = frame.time();
            match times.last_mut() {
                Some(last) if time.start <= last.end => last.end = last.end.max(time.end),
                _ => times.push(time),
            }
        }
        LateTimes(times)
    }

    /// Whether some of `time` is in one.
    pub(crate) fn meets(&self, time: &Time) -> bool {
        let at = self.0.partition_point(|late| late.end <= time.start);
        self.0.get(at).is_some_and(|late| late.start < time.end.max(time.start + 1))
    }
}

impl Trace {
    /// The late frames, in order.
    pub fn late(&self) -> impl Iterator<Item = (Thing, &Frame)> {
        let frames = (0..).map(Thing::Frame).zip(&self.frames);
        frames.filter(|(_, frame)| frame.missed > 0)
    }

    /// How many calls there were at least: those in it and those that are
    /// missing.
    #[must_use]
    pub fn calls_made(&self) -> u64 {
        (self.calls.len() as u64).saturating_add(self.lost(Lost::Calls))
    }
}

#[cfg(test)]
mod tests;
