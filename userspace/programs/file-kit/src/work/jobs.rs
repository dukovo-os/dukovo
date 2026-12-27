// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The work that runs, waits or ended, as docd keeps it.
//!
//! One list is for the whole program: every window shows the same work, and
//! so do the desktop and another program that asks docd.

use file_work::ask::{Row, State};
use file_work::plan::Act;

/// A change to the list of jobs, for [`Jobs::hear`].
#[derive(Clone, Debug, PartialEq)]
pub enum JobsNews {
    /// These are all the jobs there are.
    All(Vec<Row>),
    /// This one is new, or is so now.
    Row(Box<Row>),
    /// This one is off the list, which may not have been told of before.
    Off(u64),
    /// docd ended or does not answer: what it did is not known until it is
    /// there again, and a [`JobsNews::All`] comes.
    Away,
}

/// The jobs there are, the oldest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jobs {
    rows: Vec<Row>,
    /// The highest number that a job had which is on the list or was: docd
    /// gives each the next one.
    newest: u64,
}

impl Jobs {
    /// Takes in a change, and tells whether the list is another one now. As
    /// a program begins to follow the list, it hears of one with nothing on
    /// it most of the time.
    pub fn hear(&mut self, news: JobsNews) -> bool {
        match news {
            JobsNews::All(rows) => {
                let newest = rows.iter().map(id).max().unwrap_or(0);
                self.become_these(Jobs { rows, newest })
            }
            JobsNews::Row(row) => {
                self.newest = self.newest.max(id(&row));
                match self.rows.iter_mut().find(|old| id(old) == id(&row)) {
                    Some(old) if *old == *row => return false,
                    Some(old) => *old = *row,
                    None => self.rows.push(*row),
                }
                true
            }
            JobsNews::Off(job) => {
                let is_newest = job > self.newest;
                self.newest = self.newest.max(job);
                let before = self.rows.len();
                self.rows.retain(|row| id(row) != job);
                is_newest || self.rows.len() < before
            }
            JobsNews::Away => self.become_these(Jobs::default()),
        }
    }

    fn become_these(&mut self, jobs: Jobs) -> bool {
        let are_others = *self != jobs;
        *self = jobs;
        are_others
    }

    /// Every job, the oldest first.
    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The job with the number `job`.
    #[must_use]
    pub fn get(&self, job: u64) -> Option<&Row> {
        self.rows.iter().find(|row| id(row) == job)
    }

    /// Whether the job with the number `job` was on the list and is off it:
    /// one that docd began, but that is not told of here yet, is not.
    #[must_use]
    pub fn is_off(&self, job: u64) -> bool {
        job <= self.newest && self.get(job).is_none()
    }

    /// The jobs that are not over: they run, wait or need an answer.
    pub fn under_way(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| !matches!(row.state, State::Ended(_) | State::CutOff))
    }

    /// How far all of them are together, from 0 to 1, for the bar on Atlas's
    /// button; none when nothing is under way.
    #[must_use]
    pub fn progress(&self) -> Option<f32> {
        let (mut done, mut of) = (0.0, 0.0);
        let mut any = false;
        for row in self.under_way() {
            any = true;
            done += f64::from(progress(row).unwrap_or(0.0));
            of += 1.0;
        }
        any.then(|| (done / of) as f32)
    }

    /// Whether the job with the number `job` deletes files for good, whose
    /// rows say so until they are gone.
    #[must_use]
    pub fn is_delete(&self, job: u64) -> bool {
        self.get(job).is_some_and(|row| row.doing.act == Act::Delete && !row.back)
    }
}

/// The number of a job.
fn id(row: &Row) -> u64 {
    row.doing.id
}

/// How far a job is, from 0 to 1: by its bytes if it has any to move, and
/// else by its files.
#[must_use]
pub fn progress(row: &Row) -> Option<f32> {
    let progress = row.progress.as_ref()?;
    let (done, of) = match progress.bytes_of {
        0 => (progress.done, progress.of),
        of => (progress.bytes, of),
    };
    (of > 0).then(|| (done.min(of) as f64 / of as f64) as f32)
}
