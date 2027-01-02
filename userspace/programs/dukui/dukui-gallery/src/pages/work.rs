// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Work and Time page: a flow of steps, jobs, and a ruler of time.

use std::ops::RangeInclusive;
use std::time::{Duration, UNIX_EPOCH};

use dukui::prelude::*;

use crate::code::LookCommand;

use super::shown;

pub struct Work {
    path: Vec<u32>,
    paused: bool,
    at: DateTime,
    keep: RangeInclusive<DateTime>,
}

/// A time of the recording, `seconds` after its start.
fn after(seconds: u64) -> DateTime {
    DateTime::from(UNIX_EPOCH + Duration::from_secs(1_798_000_000 + seconds))
}

impl Default for Work {
    fn default() -> Work {
        Work { path: vec![0, 1], paused: false, at: after(900), keep: after(600)..=after(1800) }
    }
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum WorkCommand {
    /// Moves between the steps.
    Path(Vec<u32>),
    /// Goes to the next step.
    Next,
    /// Begins the steps again.
    Finish,
    /// Pauses the job.
    Pause,
    /// Has the job go on.
    GoOn,
    /// Shows what the job made.
    Open,
    /// Shows the recording at a time.
    Seek(DateTime),
    /// Sets the part to keep.
    Keep(RangeInclusive<DateTime>),
}

#[allow(
    clippy::unused_self,
    clippy::trivially_copy_pass_by_ref,
    reason = "a stack of pages takes methods of this shape"
)]
impl Work {
    fn page(&self, step: &u32) -> Page<WorkCommand> {
        match step {
            0 => {
                Page::new(t!("work-where"), text(t!("work-where"))).step_buttons(WorkCommand::Next)
            }
            1 => Page::new(t!("work-what"), text(t!("work-what"))).step_buttons(WorkCommand::Next),
            _ => {
                Page::new(t!("work-done"), text(t!("work-done"))).step_buttons(WorkCommand::Finish)
            }
        }
    }
}

impl Component for Work {
    type Command = WorkCommand;

    fn view(&self) -> Element<WorkCommand> {
        let state = if self.paused { JobState::Paused } else { JobState::Running };
        let writing = Job::new("drive-removable-media-usb", t!("work-writing"))
            .state(state)
            .bytes(1_300_000_000, 2_100_000_000)
            .pause(WorkCommand::Pause)
            .go_on(WorkCommand::GoOn);
        let backed_up = Job::new("folder", t!("work-backed-up"))
            .state(JobState::Done)
            .summary(t!("work-summary"))
            .show(WorkCommand::Open);
        col![
            shown(
                t!("caption-steps"),
                pages(&self.path, WorkCommand::Path, Work::page)
                    .steps([t!("work-where"), t!("work-what"), t!("work-done")])
                    .into_element()
                    .height(Length::Fixed(170.0)),
            ),
            shown(
                t!("caption-job"),
                job_view(
                    Job::new("drive-harddisk", t!("work-checking"))
                        .state(JobState::Running)
                        .bytes(700_000_000, 2_100_000_000)
                ),
            ),
            shown(t!("caption-jobs"), job_list([(0, writing), (1, backed_up)])),
            shown(
                t!("caption-ruler"),
                time_ruler(after(0)..=after(3600), self.at, WorkCommand::Seek)
                    .trim(self.keep.clone(), WorkCommand::Keep)
                    .moments([(after(1200), t!("work-door"))])
                    .gaps([after(3000)..=after(3300)]),
            ),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: WorkCommand, _cx: &mut Cx<Work>) {
        match command {
            WorkCommand::Path(path) => self.path = path,
            WorkCommand::Next => self.path.push(self.path.len() as u32),
            WorkCommand::Finish => self.path = vec![0],
            WorkCommand::Pause => self.paused = true,
            WorkCommand::GoOn => self.paused = false,
            WorkCommand::Open => {}
            WorkCommand::Seek(at) => self.at = at,
            WorkCommand::Keep(keep) => self.keep = keep,
        }
    }
}
