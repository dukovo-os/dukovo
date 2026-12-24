// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Random commands: apps that each break one rule, which a run from a fixed
//! seed finds, shrinks and prints.

use std::cell::Cell;
use std::panic::{self, AssertUnwindSafe};
use std::time::Duration;

use dukui_render::kept::Kind;

use super::explore::steps_of;
use super::{Explore, Step, TestApp, left};
use crate::access::Role;
use crate::element::IntoElement;
use crate::{
    App, CommandState, Commands, Component, Cx, Declare, Element, Recording, Subscriptions, Text,
    Url, button, col, every, queries, subscriptions, text,
};

/// The message a run of `explore` over `app` fails with.
fn failure(app: fn() -> App, explore: Explore) -> String {
    let run = panic::catch_unwind(AssertUnwindSafe(|| {
        TestApp::new(app()).explore(explore.fresh(app));
    }));
    let panic = run.expect_err("the run fails");
    panic.downcast_ref::<String>().cloned().expect("a failure has a message")
}

/// The steps a failure's message prints.
fn printed(message: &str) -> Vec<&str> {
    let steps = message.split_once(".replay([\n").map_or("", |(_, steps)| steps);
    steps.lines().map(str::trim).take_while(|line| !line.starts_with("])")).collect()
}

#[derive(Commands)]
#[commands(prefix = "explore-numbers")]
enum NumberCommand {
    /// Adds a number.
    Add,
    /// Removes the first number.
    Remove,
}

/// Numbers that are to differ, and do not once one was removed.
struct Numbers {
    numbers: Vec<usize>,
}

impl Component for Numbers {
    type Command = NumberCommand;

    fn view(&self) -> Element<NumberCommand> {
        let numbers: Vec<String> = self.numbers.iter().map(usize::to_string).collect();
        let listed = Text::data(&format!("Numbers {}", numbers.join(" ")));
        col![text(listed), button(NumberCommand::Add), button(NumberCommand::Remove)].into_element()
    }

    fn run(&mut self, command: NumberCommand, _: &mut Cx<Numbers>) {
        match command {
            NumberCommand::Add => self.numbers.push(self.numbers.len() + 1),
            NumberCommand::Remove => {
                if !self.numbers.is_empty() {
                    self.numbers.remove(0);
                }
            }
        }
    }
}

fn numbers() -> App {
    App::new("org.example.numbers").window(|| Numbers { numbers: vec![1] })
}

/// The app's own rule: no number is listed twice.
fn no_number_twice(app: &mut TestApp) {
    let tree = app.reader();
    let listed = tree
        .order()
        .into_iter()
        .filter_map(|id| tree.node(id))
        .find_map(|node| node.name.strip_prefix("Numbers "))
        .unwrap_or_default();
    let mut numbers: Vec<&str> = listed.split_whitespace().collect();
    let count = numbers.len();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), count, "a number is listed twice");
}

fn numbers_run() -> Explore {
    Explore::steps(200).seed(3).check(no_number_twice)
}

#[test]
fn a_duplicate_in_a_list_is_found_and_shrunk_to_the_steps_that_make_it() {
    let message = failure(numbers, numbers_run());
    assert!(message.contains("a number is listed twice"), "{message}");
    assert!(message.contains("seed 3 (DUKUI_EXPLORE_SEED=3 runs it again)"), "{message}");
    let add = r#"Step::Client { id: "explore-numbers.add".into(), args: vec![160] } /* {} */,"#;
    let remove = r#"Step::Offer { command: "explore-numbers.remove".into(), nth: 0 },"#;
    assert_eq!(printed(&message), [add, remove, add], "{message}");
}

#[test]
fn the_same_seed_takes_the_same_steps() {
    let run = |seed| {
        let explore = Explore::steps(40).seed(seed);
        steps_of(&mut TestApp::new(numbers()), explore)
    };
    let (first, second) = (run(5), run(5));
    assert_eq!(first.0, None);
    assert_eq!(first.1.len(), 40);
    assert_eq!(first.1, second.1);
    assert_ne!(run(6).1, first.1);
}

#[test]
fn replayed_steps_that_make_the_fault_fail() {
    let add = Step::Offer { command: "explore-numbers.add".into(), nth: 0 };
    let remove = Step::Offer { command: "explore-numbers.remove".into(), nth: 0 };
    let explore = Explore::steps(0).replay([add.clone(), remove, add]).check(no_number_twice);
    let message = failure(numbers, explore);
    assert!(message.contains("a number is listed twice"), "{message}");
}

/// The recording that the failure of the test which runs left.
fn left_recording(message: &str) -> Recording {
    // Two tests at once, and two runs of one, each leave their own.
    let name = left::test().replace("::", "-") + "-1.recording";
    let file = left::folder(Kind::Recordings).join(&name);
    let (_, path) = message.split_once("\n`dukovo replay ").expect("the message names the file");
    let line = path.lines().next().unwrap_or_default();
    assert!(line.ends_with(&format!("{name}` plays its steps.")), "{message}");
    let recording = Recording::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    recording
}

#[test]
fn a_failure_leaves_the_recording_of_its_fewest_steps() {
    let explore = Explore::steps(200).client(0).check(no_number_twice);
    let message = failure(numbers, explore);
    let recording = left_recording(&message);
    assert_eq!(recording.steps(), printed(&message).len(), "{message}");
    let mut app = TestApp::new(numbers());
    let played = app.replay(&recording);
    assert!(played.is_whole(), "{played}");
    let twice = panic::catch_unwind(AssertUnwindSafe(|| no_number_twice(&mut app)));
    assert!(twice.is_err(), "the app is as it was when the check failed");
}

/// An app that breaks when a second number is added.
struct Brittle {
    numbers: usize,
}

impl Component for Brittle {
    type Command = NumberCommand;

    fn view(&self) -> Element<NumberCommand> {
        button(NumberCommand::Add).into_element()
    }

    fn run(&mut self, _: NumberCommand, _: &mut Cx<Brittle>) {
        self.numbers += 1;
        assert!(self.numbers < 2, "two numbers are too many");
    }
}

#[test]
fn the_recording_of_an_app_that_broke_breaks_it_again() {
    let brittle = || App::new("org.example.brittle").window(|| Brittle { numbers: 0 });
    let message = failure(brittle, Explore::steps(50).client(0));
    assert!(message.contains("two numbers are too many"), "{message}");
    let recording = left_recording(&message);
    let mut app = TestApp::new(brittle());
    let played = panic::catch_unwind(AssertUnwindSafe(|| app.replay(&recording)));
    let panic = played.expect_err("the command that broke it is the last of the recording");
    let said = panic.downcast_ref::<String>().map(String::as_str);
    let said = said.or_else(|| panic.downcast_ref::<&str>().copied());
    assert!(said.is_some_and(|said| said.contains("too many")), "{said:?}");
}

#[test]
fn a_skipped_command_is_never_sent() {
    let explore = Explore::steps(60).skip("explore-numbers.remove").check(no_number_twice);
    TestApp::new(numbers()).explore(explore);
}

#[test]
fn a_skip_that_names_no_command_fails_the_test() {
    let explore = Explore::steps(1).skip("explore-numbers.delete");
    let message = failure(numbers, explore);
    assert!(message.contains("`.skip(\"explore-numbers.delete\")` names no command"), "{message}");
}

#[derive(Commands)]
#[commands(prefix = "explore-score")]
enum ScoreCommand {
    /// Adds one point.
    Point,
    #[command(internal)]
    Back(u32),
}

/// A score whose undo puts it back to nothing, not to what it was.
struct Score(u32);

impl Component for Score {
    type Command = ScoreCommand;

    fn view(&self) -> Element<ScoreCommand> {
        col![text(Text::data(&format!("Score {}", self.0))), button(ScoreCommand::Point)]
            .into_element()
    }

    fn run(&mut self, command: ScoreCommand, cx: &mut Cx<Score>) {
        match command {
            ScoreCommand::Point => {
                cx.undo(ScoreCommand::Back(0));
                self.0 += 1;
            }
            ScoreCommand::Back(score) => {
                cx.undo(ScoreCommand::Back(self.0));
                self.0 = score;
            }
        }
    }
}

#[test]
fn an_undo_that_does_not_restore_is_found() {
    let app = || App::new("org.example.score").window(|| Score(5));
    let message = failure(app, Explore::steps(10));
    assert!(message.contains("did not bring the window back"), "{message}");
    assert_eq!(printed(&message).len(), 1, "{message}");
}

#[derive(Commands)]
#[commands(component = Tally, prefix = "explore-tally")]
enum TallyCommand {
    /// Adds one.
    Count,
    #[command(internal)]
    Uncount,
}

/// A tally that its view does not show, and that its undo leaves as it is.
struct Tally(u32);

impl Component for Tally {
    type Command = TallyCommand;

    fn declare(d: &mut Declare<Tally>) {
        d.queries();
    }

    fn view(&self) -> Element<TallyCommand> {
        col![button(TallyCommand::Count)].into_element()
    }

    fn run(&mut self, command: TallyCommand, cx: &mut Cx<Tally>) {
        match command {
            TallyCommand::Count => {
                cx.undo(TallyCommand::Uncount);
                self.0 += 1;
            }
            TallyCommand::Uncount => cx.undo(TallyCommand::Count),
        }
    }
}

#[queries]
impl Tally {
    /// How many were counted.
    fn counted(&self) -> u32 {
        self.0
    }
}

#[test]
fn an_undo_that_does_not_restore_what_a_query_answers_is_found() {
    let app = || App::new("org.example.tally").window(|| Tally(0));
    let message = failure(app, Explore::steps(10));
    assert!(message.contains("changed the window"), "{message}");
    assert!(message.contains("explore-tally.counted"), "{message}");
}

#[derive(Commands)]
#[commands(prefix = "explore-faults")]
enum FaultCommand {
    /// Counts, and never says how many.
    #[command(returns = u32)]
    Count,
    /// Opens a page, and leaves that out of its `uses`.
    Visit,
    /// Puts the notes away.
    Archive,
    #[command(destructive)]
    /// Deletes them for good.
    Purge,
    /// Keeps words to send.
    Write(String),
    #[command(internal, uses("link.open"))]
    Send,
    /// Says it can run, and then that it cannot.
    Once,
}

/// An app with the one fault that the button or the client's command of its
/// `fault` reaches.
struct Faulty {
    fault: &'static str,
    draft: Option<String>,
    asked: Cell<u32>,
}

impl Component for Faulty {
    type Command = FaultCommand;

    fn view(&self) -> Element<FaultCommand> {
        let control = match self.fault {
            "count" => button(FaultCommand::Count).into_element(),
            "visit" => button(FaultCommand::Visit).into_element(),
            _ => text(Text::data("Faulty")).into_element(),
        };
        col![control].into_element()
    }

    fn command_state(&self, command: &FaultCommand) -> CommandState {
        let not_now = || CommandState::unavailable(Text::data("Not now."));
        match command {
            FaultCommand::Once if self.fault == "once" => {
                self.asked.set(self.asked.get() + 1);
                // Two answers one way, then two the other, so the answer
                // before a send is never the one the send gets.
                if (self.asked.get() / 2).is_multiple_of(2) {
                    CommandState::available()
                } else {
                    not_now()
                }
            }
            FaultCommand::Count if self.fault == "count" => CommandState::available(),
            FaultCommand::Visit if self.fault == "visit" => CommandState::available(),
            FaultCommand::Archive | FaultCommand::Purge if self.fault == "archive" => {
                CommandState::available()
            }
            FaultCommand::Write(_) if self.fault == "write" => CommandState::available(),
            _ => not_now(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<FaultCommand> {
        subscriptions![
            self.draft
                .is_some()
                .then(|| every(Duration::from_secs(60), |_| { FaultCommand::Send }))
        ]
    }

    fn run(&mut self, command: FaultCommand, cx: &mut Cx<Faulty>) {
        match command {
            FaultCommand::Count | FaultCommand::Purge | FaultCommand::Once => {}
            FaultCommand::Visit | FaultCommand::Send => {
                cx.open_url(&Url::parse("https://example.org/").expect("an address"));
            }
            FaultCommand::Archive => cx.run_next(FaultCommand::Purge),
            FaultCommand::Write(words) => self.draft = Some(words),
        }
    }
}

fn faulty(fault: &'static str) -> App {
    App::new("org.example.faulty").window(move || Faulty {
        fault,
        draft: None,
        asked: Cell::new(0),
    })
}

/// How a run over the app with `fault` fails within 50 steps.
fn found(fault: &'static str) -> String {
    let app = match fault {
        "count" => || faulty("count"),
        "visit" => || faulty("visit"),
        "archive" => || faulty("archive"),
        "write" => || faulty("write"),
        _ => || faulty("once"),
    };
    failure(app, Explore::steps(50).client(60))
}

#[test]
fn a_returns_command_with_no_reply_is_found() {
    let message = found("count");
    assert!(message.contains("returns u32, but its run neither replied nor failed"), "{message}");
    assert_eq!(printed(&message).len(), 1, "{message}");
}

#[test]
fn a_command_that_leaves_out_of_its_uses_what_it_does_is_found() {
    let message = found("visit");
    assert!(message.contains("leaves \"link.open\" out of its `uses`"), "{message}");
}

#[test]
fn a_client_s_command_that_reaches_a_stricter_mark_is_found() {
    let message = found("archive");
    let said = "explore-faults.archive, which a client can call, reaches explore-faults.purge";
    assert!(message.contains(said), "{message}");
}

#[test]
fn a_client_s_draft_that_a_timer_later_sends_is_found() {
    let message = found("write");
    assert!(message.contains("in a chain of the app's own that met a mark"), "{message}");
    let steps = printed(&message);
    assert!(steps.len() == 1 && steps[0].contains("explore-faults.write"), "{message}");
}

#[test]
fn a_command_said_to_be_available_that_is_refused_is_found() {
    let message = found("once");
    assert!(message.contains("command_state said explore-faults.once is"), "{message}");
    assert_eq!(printed(&message).len(), 1, "{message}");
}

#[test]
fn a_run_drives_an_app_with_nothing_to_do_wrong() {
    let mut app = TestApp::new(faulty("none"));
    app.explore(Explore::steps(20));
    app.expect(Role::Label, "Faulty");
}
