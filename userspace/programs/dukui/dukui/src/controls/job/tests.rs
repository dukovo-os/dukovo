// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Jobs in a window: what they show in each state, their buttons, what the
//! screen reader hears, and their picture.

use std::cell::RefCell;
use std::time::Duration;

use super::{Job, JobState, job_list};
use crate::access::{Politeness, Role};
use crate::element::{Element, IntoElement};
use crate::inspector::read::as_read;
use crate::testing::{TestApp, Variants};
use crate::{Commands, Component, Cx, Text, disclosure, text};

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
    /// Has the copy go before the others.
    First,
    /// Asks whether to stop the copy.
    AskToStop,
    /// Shows more of the copy.
    More(bool),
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
            CopyCommand::Show
            | CopyCommand::First
            | CopyCommand::AskToStop
            | CopyCommand::More(_) => {}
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

thread_local! {
    static SENT: RefCell<Vec<CopyCommand>> = const { RefCell::new(Vec::new()) };
}

/// Two copies of a list, the second of which waits.
struct Copies {
    states: [JobState; 2],
    more: bool,
    /// Whether it hears of the arrows.
    follows: bool,
}

fn copies() -> TestApp {
    copies_that(false)
}

/// The two copies in a list that `follows` the arrows.
fn copies_that(follows: bool) -> TestApp {
    let states = [JobState::Running, JobState::Waiting];
    let mut app = TestApp::showing(Copies { states, more: false, follows });
    app.settle();
    app
}

impl Component for Copies {
    type Command = CopyCommand;

    fn view(&self) -> Element<CopyCommand> {
        let jobs = self.states.iter().enumerate().map(|(at, &state)| {
            let job = Job::plain(Text::verbatim(["Copying a.iso", "Copying b.iso"][at]));
            let job = job.state(state).fraction(0.3).stop(CopyCommand::Stop);
            let job = job.go_on(CopyCommand::GoOn).retry(CopyCommand::Step);
            let job = job.on_delete(CopyCommand::AskToStop);
            let job = if self.follows { job.on_arrows(CopyCommand::Show) } else { job };
            let job = match state {
                JobState::Waiting => {
                    job.status(Text::verbatim("Waits for the one above")).button(CopyCommand::First)
                }
                JobState::Partly => job.status(Text::verbatim("2 could not be read")),
                _ => job.pause(CopyCommand::Pause),
            };
            let more = disclosure(Text::verbatim("More"), self.more, CopyCommand::More, || {
                text(Text::verbatim("9 of 14 files")).caption().into_element()
            });
            (at, job.below(more))
        });
        job_list(jobs)
    }

    fn run(&mut self, command: CopyCommand, _: &mut Cx<Copies>) {
        match command {
            CopyCommand::Pause => self.states[0] = JobState::Paused,
            CopyCommand::GoOn => self.states[0] = JobState::Running,
            CopyCommand::Fail => self.states[0] = JobState::Partly,
            CopyCommand::More(more) => self.more = more,
            _ => {}
        }
        SENT.with_borrow_mut(|sent| sent.push(command));
    }
}

fn sent() -> Vec<CopyCommand> {
    SENT.with_borrow(Vec::clone)
}

#[test]
fn the_arrows_go_from_job_to_job_and_space_and_delete_act_on_the_one_reached() {
    let mut app = copies();
    assert!(app.find(Role::Group, "Copying a.iso").has_focus());
    app.press("Space");
    app.press("Space");
    app.press("Down");
    assert!(app.find(Role::Group, "Copying b.iso").has_focus());
    app.press("Down");
    app.press("Delete");
    app.press("Up");
    assert!(app.find(Role::Group, "Copying a.iso").has_focus());
    let expected = [CopyCommand::Pause, CopyCommand::GoOn, CopyCommand::AskToStop];
    assert_eq!(sent(), expected);
}

#[test]
fn an_app_hears_that_the_arrows_were_used_and_they_go_on() {
    let mut app = copies_that(true);
    app.press("Down");
    assert!(app.find(Role::Group, "Copying b.iso").has_focus());
    assert_eq!(sent(), [CopyCommand::Show]);
    app.press("Tab");
    app.press("Up");
    assert!(app.find(Role::Group, "Copying a.iso").has_focus());
    assert_eq!(sent(), [CopyCommand::Show, CopyCommand::Show], "from a button too");
}

#[test]
fn delete_is_the_job_s_also_from_one_of_its_buttons() {
    let mut app = copies();
    app.press("Tab");
    assert!(app.find(Role::Button, "Pause").has_focus());
    app.press("Delete");
    app.press("Down");
    assert!(app.find(Role::Group, "Copying b.iso").has_focus());
    assert_eq!(sent(), [CopyCommand::AskToStop]);
}

#[test]
fn a_job_s_own_words_stand_for_the_kit_s_and_its_own_button_acts() {
    let mut app = copies();
    app.expect(Role::Label, "Waits for the one above");
    app.expect_none(Role::Label, "Waiting");
    app.click(Role::Button, "Do this first");
    assert_eq!(sent(), [CopyCommand::First]);
    app.check_accessibility();
}

#[test]
fn work_done_but_for_a_part_can_be_tried_again_and_is_heard_as_that() {
    let mut app = copies();
    app.run(CopyCommand::Fail);
    app.expect(Role::Button, "Step");
    app.expect_none(Role::ProgressBar, "never");
    assert_eq!(said(&mut app).last().expect("the end").0, "Not all done: Copying a.iso");
}

#[test]
fn jobs_with_words_of_their_own_as_drawn() {
    let mut app = copies();
    app.run(CopyCommand::More(true));
    app.press("Down");
    app.resize(480, 260);
    app.snapshot("jobs-own-words");
    app.run(CopyCommand::Fail);
    app.settle();
    app.snapshot("jobs-partly");
}

#[test]
fn jobs_under_way_and_done_in_their_variants() {
    let mut app = copy();
    app.snapshot_in("jobs", Variants::ALL | Variants::SIZE_CLASSES);
}
