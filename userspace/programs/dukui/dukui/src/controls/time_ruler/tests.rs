// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A ruler of time in a window: its keys, pointer and reader, and its
//! picture.

use std::ops::RangeInclusive;
use std::time::{Duration, UNIX_EPOCH};

use super::time_ruler;
use crate::access::{Action, Role};
use crate::chart::bar_mark;
use crate::command::CommandState;
use crate::element::{Element, IntoElement};
use crate::testing::{TestApp, Variants};
use crate::time::{Date, DateTime, Time};
use crate::{Commands, Component, Cx, Text, chart, col};

#[derive(Commands)]
enum RecordingCommand {
    /// Shows the recording at a time.
    Go(DateTime),
    /// Sets the part to keep.
    Keep(RangeInclusive<DateTime>),
}

/// An hour of a recording; times are told in seconds from its start.
struct Recording {
    at: u64,
    keep: (u64, u64),
    locked: bool,
}

fn time(seconds: u64) -> DateTime {
    let start = UNIX_EPOCH + Duration::from_secs(1_798_000_000 + seconds);
    DateTime::from(start)
}

impl Component for Recording {
    type Command = RecordingCommand;

    fn view(&self) -> Element<RecordingCommand> {
        let ruler = time_ruler(time(0)..=time(3600), time(self.at), RecordingCommand::Go)
            .trim(time(self.keep.0)..=time(self.keep.1), RecordingCommand::Keep)
            .moments([(time(1200), Text::verbatim("Door")), (time(2400), Text::verbatim("Cat"))])
            .gaps([time(3000)..=time(3300)]);
        col![ruler].into_element()
    }

    fn command_state(&self, _command: &RecordingCommand) -> CommandState {
        if self.locked {
            return CommandState::unavailable(Text::verbatim("Nothing was recorded."));
        }
        CommandState::available()
    }

    fn run(&mut self, command: RecordingCommand, _: &mut Cx<Recording>) {
        match command {
            RecordingCommand::Go(at) => self.at = at.since(time(0)).as_secs(),
            RecordingCommand::Keep(part) => {
                let along = |end: &DateTime| end.since(time(0)).as_secs();
                self.keep = (along(part.start()), along(part.end()));
            }
        }
    }
}

fn recording(locked: bool) -> TestApp {
    let mut app = TestApp::showing(Recording { at: 1000, keep: (600, 1800), locked });
    app.settle();
    app
}

/// The handle called `name`, in seconds from the start.
fn value(app: &mut TestApp, name: &str) -> String {
    app.find(Role::Slider, name).value()
}

#[test]
fn the_keys_move_the_chosen_time_by_steps_and_from_moment_to_moment() {
    let mut app = recording(false);
    app.find(Role::Slider, "Chosen time").perform(Action::Focus);
    let start = value(&mut app, "Chosen time");
    app.press("Right");
    app.press("Left");
    assert_eq!(value(&mut app, "Chosen time"), start);
    app.press("PageUp");
    let door = value(&mut app, "Chosen time");
    app.press("PageUp");
    app.press("PageDown");
    assert_eq!(value(&mut app, "Chosen time"), door);
    app.press("Home");
    app.press("Left");
    let home = value(&mut app, "Chosen time");
    app.press("Shift+Right");
    assert_ne!(value(&mut app, "Chosen time"), home);
}

#[test]
fn the_ends_of_a_trim_never_cross() {
    let mut app = recording(false);
    let end = value(&mut app, "End of the part kept");
    app.find(Role::Slider, "Start of the part kept").perform(Action::Focus);
    app.press("End");
    assert_eq!(value(&mut app, "Start of the part kept"), end);
    app.press("Right");
    assert_eq!(value(&mut app, "Start of the part kept"), end);
}

#[test]
fn a_press_on_the_band_chooses_that_time_and_a_moment_has_its_name() {
    let mut app = recording(false);
    let before = value(&mut app, "Chosen time");
    let [left, top, width, height] = app.find(Role::Group, "Time").place().expect("placed");
    let within = |from: i32, length: i32| f64::from(from) + f64::from(length) * 0.8;
    app.press_at((within(left, width), within(top, height)));
    assert_ne!(value(&mut app, "Chosen time"), before);
    app.find_containing(Role::Label, "Door");
}

/// A year of backups, with a chart of how large each was behind it.
struct Backups {
    at: DateTime,
    made: Vec<(DateTime, f64)>,
}

impl Component for Backups {
    type Command = RecordingCommand;

    fn view(&self) -> Element<RecordingCommand> {
        let ends = self.made[0].0..=self.made[self.made.len() - 1].0;
        let sizes = chart![bar_mark(&self.made, |one| *one)].compact();
        let ruler = time_ruler(ends, self.at, RecordingCommand::Go).behind(sizes);
        col![ruler].into_element()
    }

    fn run(&mut self, command: RecordingCommand, _: &mut Cx<Backups>) {
        if let RecordingCommand::Go(at) = command {
            self.at = at;
        }
    }
}

fn backups() -> TestApp {
    let start = Date::new(2026, 1, 1).expect("a day").at(Time::new(3, 0));
    let week = |week: u32| start.plus(Duration::from_hours(7 * 24) * week);
    let made = (0..53).map(|at| (week(at), f64::from(20 + at * 7 % 11))).collect();
    let mut app = TestApp::showing(Backups { at: week(20), made });
    app.settle();
    app
}

#[test]
fn a_ruler_of_a_year_goes_by_months_and_says_the_day() {
    let mut app = backups();
    assert_eq!(value(&mut app, "Chosen time"), "May 21, 2026, 03:00:00");
    app.find(Role::Slider, "Chosen time").perform(Action::Focus);
    app.press("Home");
    app.press("Shift+Right");
    let ten_on = value(&mut app, "Chosen time");
    // Ten small ticks are ten weeks or ten months, never ten times 30 days.
    assert!(
        ["Mar 12, 2026, 03:00:00", "Nov 1, 2026, 03:00:00"].contains(&ten_on.as_str()),
        "{ten_on}"
    );
}

#[test]
fn what_lies_behind_the_band_is_drawn_under_it_and_takes_no_key() {
    let mut app = backups();
    let [left, top, width, height] =
        app.find_containing(Role::Chart, "Bar chart").place().expect("it is there");
    let [band_left, _, band_width, _] = app.find(Role::Group, "Time").place().expect("placed");
    assert_eq!((left, width, height), (band_left, band_width, 72));
    app.press("Tab");
    assert!(app.find(Role::Slider, "Chosen time").has_focus(), "the chart is no stop");
    let before = value(&mut app, "Chosen time");
    app.press_at((f64::from(left) + 10.0, f64::from(top) + 30.0));
    assert_ne!(value(&mut app, "Chosen time"), before, "the band takes the pointer");
    app.snapshot_in("ruler-behind", Variants::ALL);
}

#[test]
fn two_ends_at_one_place_come_apart() {
    for (keep, to) in [((0, 0), 0.5), ((3600, 3600), 0.5)] {
        let mut app = TestApp::showing(Recording { at: 1000, keep, locked: false });
        app.settle();
        let [left, top, width, height] = app.find(Role::Group, "Time").place().expect("placed");
        let y = f64::from(top) + f64::from(height) * 0.8;
        let at = |part: f64| (f64::from(left) + f64::from(width) * part, y);
        let from = if keep.0 == 0 { 0.002 } else { 0.998 };
        app.press_at(at(from));
        app.drag_to(at(to));
        app.release_at(at(to));
        let (start, end) =
            (value(&mut app, "Start of the part kept"), value(&mut app, "End of the part kept"));
        assert_ne!(start, end, "{keep:?}");
    }
}

#[test]
fn a_ruler_that_cannot_run_says_why() {
    let mut app = recording(true);
    let found = app.find(Role::Slider, "Chosen time").reason();
    assert_eq!(found, "Nothing was recorded.");
}

#[test]
fn a_ruler_with_a_trim_moments_and_a_gap_in_its_variants() {
    let mut app = recording(false);
    app.snapshot_in("ruler", Variants::ALL | Variants::SIZE_CLASSES);
}
