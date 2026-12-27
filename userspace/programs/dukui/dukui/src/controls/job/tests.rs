// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Jobs in a window: what they show in each state, their buttons, what the
//! screen reader hears, and their picture.

use std::time::Duration;

use super::{Job, JobState, job_list};
use crate::access::{Politeness, Role};
use crate::element::Element;
use crate::inspector::read::as_read;
use crate::testing::{TestApp, Variants};
use crate::{Commands, Component, Cx, Text};

#[derive(Commands)]
enum CopyCommand {
    /// Pauses the copy.
    Pause,
    /// Has the copy go on.
    GoOn,
    /// Stops the copy.
    Stop,
    /// Shows what was copied.
    Show,
    /// Moves the copy on by a quarter.
    Step,
    /// Moves the copy back by a quarter.
    Back,
    /// Ends the copy without its being done.
    Fail,
}

struct Copy {
    done: u64,
    state: JobState,
}

impl Component for Copy {
    type Command = CopyCommand;

    fn view(&self) -> Element<CopyCommand> {
        let job = Job::new("drive-removable-media-usb", Text::verbatim("Writing lake.iso"))
            .state(self.state)
            .bytes(self.done, 4_000_000_000)
            .pause(CopyCommand::Pause)
            .go_on(CopyCommand::GoOn)
            .stop(CopyCommand::Stop);
        let history = Job::new("folder", Text::verbatim("Backed up to attic."))
            .state(JobState::Done)
            .summary(Text::verbatim("212 files, 40 seconds"))
            .show(CopyCommand::Show);
        job_list([(0, job), (1, history)])
    }

    fn run(&mut self, command: CopyCommand, _: &mut Cx<Copy>) {
        match command {
            CopyCommand::Pause => self.state = JobState::Paused,
            CopyCommand::GoOn => self.state = JobState::Running,
            CopyCommand::Stop => self.state = JobState::Stopped,
            CopyCommand::Fail => self.state = JobState::Failed,
            CopyCommand::Show => {}
            CopyCommand::Back => self.done -= 1_000_000_000,
            CopyCommand::Step => {
                self.done += 1_000_000_000;
                if self.done >= 4_000_000_000 {
                    self.state = JobState::Done;
                }
            }
        }
    }
}

fn copy() -> TestApp {
    let mut app = TestApp::showing(Copy { done: 1_000_000_000, state: JobState::Running });
    app.settle();
    app
}

fn said(app: &mut TestApp) -> Vec<(String, Politeness)> {
    app.announcements().into_iter().map(|said| (said.text, said.politeness)).collect()
}

#[test]
fn the_buttons_are_those_of_the_job_s_state() {
    let mut app = copy();
    app.expect_none(Role::Button, "Go on");
    app.click(Role::Button, "Pause");
    app.expect_none(Role::Button, "Pause");
    app.click(Role::Button, "Go on");
    app.click(Role::Button, "Stop");
    app.expect_none(Role::Button, "Stop");
    app.expect_none(Role::Button, "Pause");
    app.expect(Role::Link, "Show");
}

#[test]
fn a_job_that_is_not_done_never_shows_all_of_its_bar() {
    let mut app = TestApp::showing(Copy { done: 4_000_000_000, state: JobState::Running });
    app.settle();
    assert_eq!(app.find(Role::ProgressBar, "").value(), "0.99");
}

#[test]
fn the_reader_hears_the_start_each_quarter_and_the_end() {
    let mut app = copy();
    for _ in 0..3 {
        app.run(CopyCommand::Step);
        app.advance(Duration::from_secs(1));
    }
    let words: Vec<String> = said(&mut app).into_iter().map(|said| said.0).collect();
    assert_eq!(
        words,
        [
            "Writing lake.iso",
            "Writing lake.iso, 50%",
            "Writing lake.iso, 75%",
            "Done: Writing lake.iso",
        ]
    );
}

#[test]
fn an_amount_whose_whole_is_not_known_shows_alone() {
    let figures = |job: Job<CopyCommand>| -> Vec<String> {
        job.figures().iter().map(|figure| as_read(&figure.in_english())).collect()
    };
    let job = || Job::new("folder", Text::verbatim("Counting"));
    assert_eq!(figures(job().bytes(3_000_000, 0)), ["3 MB"]);
    assert_eq!(job().bytes(3_000_000, 0).far(), None);
    assert_eq!(job().fraction(f64::NAN).far(), None);
}

#[test]
fn work_that_goes_back_does_not_have_a_quarter_said_again_and_a_new_try_is_a_start() {
    let mut app = copy();
    app.run(CopyCommand::Step);
    let before = said(&mut app).len();
    app.run(CopyCommand::Back);
    app.run(CopyCommand::Step);
    assert_eq!(said(&mut app).len(), before);
    app.run(CopyCommand::Fail);
    app.run(CopyCommand::GoOn);
    assert_eq!(said(&mut app).last().expect("a start").0, "Writing lake.iso");
}

#[test]
fn a_failure_is_heard_at_once() {
    let mut app = copy();
    app.run(CopyCommand::Fail);
    let last = said(&mut app).pop().expect("something was said");
    assert_eq!(last, ("Failed: Writing lake.iso".to_owned(), Politeness::Assertive));
}

#[test]
fn jobs_under_way_and_done_in_their_variants() {
    let mut app = copy();
    app.snapshot_in("jobs", Variants::ALL | Variants::SIZE_CLASSES);
}
