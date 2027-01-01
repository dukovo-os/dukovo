// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Work that goes on and a ruler of time, by a program that makes a backup.

use std::ops::RangeInclusive;
use std::time::{Duration, UNIX_EPOCH};

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

struct Copying {
    pace: Pace,
    done: u64,
    paused: bool,
}

#[derive(Commands)]
enum CopyingCommand {
    /// Pauses the copy.
    Pause,
    /// Has the copy go on.
    GoOn,
    /// Takes what the copy has done by now.
    Done(u64),
}

/// The bytes to copy.
const ALL: u64 = 2_100_000_000;

impl Component for Copying {
    type Command = CopyingCommand;

    fn view(&self) -> Element<CopyingCommand> {
        let state = if self.paused { JobState::Paused } else { JobState::Running };
        // ANCHOR: JobState
        // ANCHOR: job_view
        // ANCHOR: Job
        let writing = Job::new("drive-removable-media-usb", t!("copying-writing"))
            .state(state)
            .bytes(self.done, ALL)
            .pace(&self.pace)
            .pause(CopyingCommand::Pause)
            .go_on(CopyingCommand::GoOn);
        // ANCHOR_END: Job
        // ANCHOR_END: JobState
        job_view(writing)
        // ANCHOR_END: job_view
    }

    fn run(&mut self, command: CopyingCommand, cx: &mut Cx<Self>) {
        match command {
            CopyingCommand::Pause => {
                self.paused = true;
                self.pace.rest();
            }
            CopyingCommand::GoOn => self.paused = false,
            CopyingCommand::Done(done) => {
                self.done = done;
                // ANCHOR: Pace
                self.pace.feed(cx.steady(), done, ALL);
                // ANCHOR_END: Pace
            }
        }
    }
}

fn copying() -> Copying {
    Copying { pace: Pace::new(), done: 1_300_000_000, paused: false }
}

#[dukui::preview]
fn job_view_picture() -> App {
    shown(copying, 520.0, 90.0)
}

#[dukui::preview]
fn job_state_picture() -> App {
    job_view_picture()
}

#[dukui::preview]
fn pace_picture() -> App {
    job_view_picture()
}

struct Jobs;

#[derive(Commands)]
enum JobsCommand {
    /// Shows the backup that was made.
    Open,
}

impl Component for Jobs {
    type Command = JobsCommand;

    fn view(&self) -> Element<JobsCommand> {
        // ANCHOR: job_list
        let done = Job::new("folder", t!("jobs-backed-up"))
            .state(JobState::Done)
            .summary(t!("jobs-summary"))
            .show(JobsCommand::Open);
        job_list([("attic", done)])
        // ANCHOR_END: job_list
    }

    fn run(&mut self, command: JobsCommand, _cx: &mut Cx<Self>) {
        let JobsCommand::Open = command;
    }
}

#[dukui::preview]
fn job_list_picture() -> App {
    shown(|| Jobs, 520.0, 60.0)
}

#[test]
fn a_copy_is_paused_and_goes_on() {
    let mut app = TestApp::showing(copying());
    app.click(Role::Button, "Pause");
    app.click(Role::Button, "Go on");
    app.expect(Role::Button, "Pause");
}

struct Playback {
    start: DateTime,
    at: DateTime,
    keep: RangeInclusive<DateTime>,
}

#[derive(Commands)]
enum PlaybackCommand {
    /// Shows the recording at a time.
    Seek(DateTime),
    /// Sets the part to keep.
    Keep(RangeInclusive<DateTime>),
}

impl Component for Playback {
    type Command = PlaybackCommand;

    fn view(&self) -> Element<PlaybackCommand> {
        let hour = self.start..=self.start.plus(Duration::from_hours(1));
        let door = self.start.plus(Duration::from_mins(20));
        // ANCHOR: time_ruler
        let ruler = time_ruler(hour, self.at, PlaybackCommand::Seek)
            .trim(self.keep.clone(), PlaybackCommand::Keep)
            .moments([(door, t!("playback-door"))]);
        // ANCHOR_END: time_ruler
        col![ruler].padding(Space::Margin)
    }

    fn run(&mut self, command: PlaybackCommand, _cx: &mut Cx<Self>) {
        match command {
            PlaybackCommand::Seek(at) => self.at = at,
            PlaybackCommand::Keep(keep) => self.keep = keep,
        }
    }
}

fn playback() -> Playback {
    let start = DateTime::from(UNIX_EPOCH + Duration::from_secs(1_798_000_000));
    let after = |seconds| start.plus(Duration::from_secs(seconds));
    Playback { start, at: after(900), keep: after(600)..=after(1800) }
}

#[dukui::preview]
fn time_ruler_picture() -> App {
    shown(playback, 520.0, 140.0)
}

#[test]
fn a_recording_is_gone_along_by_the_keys() {
    let mut app = TestApp::showing(playback());
    app.find(Role::Slider, "Chosen time").perform(dukui::access::Action::Focus);
    let before = app.find(Role::Slider, "Chosen time").value();
    app.press("Right");
    assert_ne!(app.find(Role::Slider, "Chosen time").value(), before);
}
