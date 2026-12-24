// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of several apps at once: two clocks, five counters as the
//! person's scheme changes, and ten counters of which seven are minimized.

use std::collections::BTreeSet;
use std::time::Duration;

use dukui_speed::{CLOCKS, COUNTERS};
use serde_json::json;

use super::{Pace, Play, Row, Step, Way, count, rest};
use crate::frames::Spread;
use crate::machine;
use crate::report::{Amount, Report};
use crate::settings::Settings;
use crate::stage::{Program, Stage};

/// How long apps that opened are left before they are measured at rest.
const SETTLE: Duration = Duration::from_secs(10);

/// The counters open as the scheme changes.
const THEMED: usize = 5;

/// The counters of the ten that are minimized.
const MINIMIZED: usize = 7;

/// How long after a switch each app has drawn its window anew. As with
/// [`Pace::slow`], the switches come at every moment of a refresh.
const SWITCHED: Duration = Duration::from_millis(503);

/// The switches before those that are timed.
const FIRST_SWITCHES: u32 = 2;

/// The switches that are timed.
const TIMED_SWITCHES: u32 = 40;

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "clocks",
        about: "two clocks with seconds, for a minute",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: clocks },
    },
    Row {
        name: "theme",
        about: "the person's scheme changes between light and dark with five counters open",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: theme },
    },
    Row {
        name: "ten_apps",
        about: "ten counters, seven minimized: their memory, and one of them shown again",
        play: Play::Own { ways: &[Way::Timed], measure: ten_apps },
    },
];

/// Opens the counter `number`, from 0, and waits until it shows.
pub(super) fn open_counter(stage: &mut Stage, number: usize) -> Result<u32, String> {
    let program = Program { file: "speed-counter", app_id: COUNTERS[number] };
    let window = stage.open(program, &[&format!("-{}", number + 1)])?;
    stage.find(window, "button", "Increment")?;
    Ok(window)
}

fn clocks(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    for (number, app_id) in CLOCKS.into_iter().enumerate() {
        let program = Program { file: "speed-clock", app_id };
        stage.open(program, &[&format!("-{}", number + 1)])?;
    }
    std::thread::sleep(SETTLE);
    let sleeps = |stage: &Stage| {
        let of_app = |app| machine::status(app).map(|status| status.sleeps);
        stage.apps().into_iter().map(of_app).collect::<Result<Vec<u64>, String>>()
    };
    // The refreshes in which either was shown since this was last asked.
    let refreshes = |stage: &Stage| {
        let mut shown = BTreeSet::new();
        for listener in stage.frames() {
            shown.extend(listener.take()?.iter().filter_map(|frame| frame.record.presented));
        }
        Ok::<usize, String>(shown.len())
    };
    refreshes(stage)?;
    let before = sleeps(stage)?;
    let passed = rest(stage, Duration::from_mins(1))?;
    for (number, (after, before)) in (1..).zip(sleeps(stage)?.into_iter().zip(before)) {
        report.say(&format!("wakes_{number}"), Amount::Times(after.saturating_sub(before)));
    }
    report.say("wakes", Amount::Times(passed.wakes));
    report.say_cost(&passed, 1);
    if way == Way::Timed {
        let refreshes = refreshes(stage)?.try_into().unwrap_or(u64::MAX);
        report.say("refreshes", Amount::Times(refreshes));
    }
    Ok(())
}

/// The scheme of the switch `number`: light at an even one, else dark.
fn switch(settings: &Settings, number: u32) -> Result<(), String> {
    let theme = if number.is_multiple_of(2) { "light" } else { "dark" };
    settings.set("look", json!({ "theme": theme }))
}

fn theme(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    for number in 0..THEMED {
        open_counter(stage, number)?;
    }
    let settings = Settings::new(stage.server()?)?;
    if way == Way::Counted {
        let step: Step = Box::new(move |_, number| switch(&settings, number));
        return count(stage, Pace::new(20, SWITCHED), step, report);
    }
    let mut times = Vec::new();
    for number in 0..FIRST_SWITCHES + TIMED_SWITCHES {
        let took = switch_time(stage, &settings, number)?;
        if number >= FIRST_SWITCHES {
            times.push(took);
        }
    }
    report.say_spread("switched", Spread::of(times));
    Ok(())
}

/// From a switch of the scheme until the last of the apps shows a frame
/// after it.
fn switch_time(stage: &Stage, settings: &Settings, number: u32) -> Result<Duration, String> {
    for listener in stage.frames() {
        listener.take()?;
    }
    let began = sysapi::time::monotonic_ns();
    switch(settings, number)?;
    std::thread::sleep(SWITCHED);
    let mut last = began;
    for listener in stage.frames() {
        let frames = listener.take()?;
        let shown =
            frames.iter().map(|frame| frame.record.presented.unwrap_or(frame.record.commit));
        let first = shown.filter(|&shown| shown > began).min();
        last = last.max(first.ok_or("a counter drew no frame at a switch")?);
    }
    Ok(Duration::from_nanos(last - began))
}

fn ten_apps(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    // The window server's list is in the order the windows last had the
    // keyboard, so the first one minimized ends up last in it.
    let mut first = None;
    for number in 0..MINIMIZED {
        let window = open_counter(stage, number)?;
        first.get_or_insert(window);
        stage.minimize(window)?;
    }
    for number in MINIMIZED..COUNTERS.len() {
        let window = open_counter(stage, number)?;
        stage.wait_active(window)?;
    }
    std::thread::sleep(Duration::from_mins(1));
    say_memory(stage, report)?;
    show_again(stage, first.ok_or("no window was minimized")?, report)
}

/// The most memory a minimized counter holds: its own pages, and those it
/// shares, which are its window's pictures.
fn say_memory(stage: &Stage, report: &mut Report) -> Result<(), String> {
    let (mut private, mut windows) = (0, 0);
    for app in stage.apps().into_iter().take(MINIMIZED) {
        let memory = machine::memory(app)?;
        if memory.program == 0 {
            return Err("the app's program is not shared: its file must have no write bits".into());
        }
        private = private.max(memory.private + memory.swapped);
        windows = windows.max(memory.shared);
    }
    report.say("private", Amount::Kib(private));
    report.say("windows", Amount::Kib(windows));
    Ok(())
}

/// Alt+Tab held past every other window to `window`, the first one opened,
/// and the time of its first frame from when Alt is let go. A window whose
/// picture was kept and has not changed may draw none.
fn show_again(stage: &mut Stage, window: u32, report: &mut Report) -> Result<(), String> {
    for listener in stage.frames() {
        listener.take()?;
    }
    stage.hold_alt_tab(COUNTERS.len() - 1)?;
    let began = sysapi::time::monotonic_ns();
    stage.let_alt_go()?;
    stage.wait_active(window)?;
    std::thread::sleep(SWITCHED);
    let listener = stage.frames().next().ok_or("the apps tell no frames")?;
    let frames = listener.take()?;
    let after = |at: u64| Amount::Time(Duration::from_nanos(at.saturating_sub(began)));
    let shown = frames.iter().find(|frame| frame.record.commit > began);
    report.say("frames", Amount::Times(frames.len().try_into().unwrap_or(u64::MAX)));
    if let Some(frame) = shown {
        report.say("response", after(frame.record.commit));
        if let Some(presented) = frame.record.presented {
            report.say("seen", after(presented));
        }
    }
    Ok(())
}
