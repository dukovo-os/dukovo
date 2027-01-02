// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tasks as the runtime runs them, on the real pools and async runtime.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::thread::{self, ThreadId};

use dukui_actions_protocol::Client;
use futures_core::Stream;

use super::shared::MOST_UNTAKEN;
use crate::chain::Chain;
use crate::command::uses;
use crate::ids::Address;
use crate::outbound::{OutboundError, outbound};
use crate::runtime::{MOST_STEPS, Runtime, Undone};
use crate::test_gate::Gate;
use crate::{
    App, Attributes, Commands, Component, Cx, Element, Model, ModelCommands, ModelCx, Origin,
    Priority, Report, Sender, Shared, Subscriptions, TaskEnd, Text, Url, pool, subscription,
    subscriptions,
};

thread_local! {
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn trace(line: impl Into<String>) {
    TRACE.with_borrow_mut(|trace| trace.push(line.into()));
}

fn take_trace() -> Vec<String> {
    TRACE.with_borrow_mut(std::mem::take)
}

/// Notes the thread it is dropped on.
struct Probe(Arc<Mutex<Vec<ThreadId>>>);

impl Drop for Probe {
    fn drop(&mut self) {
        self.0.lock().unwrap().push(thread::current().id());
    }
}

#[derive(Default)]
struct Jobs {
    /// The key of the client each command came from, if from one's call.
    clients: Vec<Option<String>>,
    gate: Gate,
    dropped: Arc<Mutex<Vec<ThreadId>>>,
    given: Arc<AtomicU64>,
    items: BTreeSet<u64>,
    sender: Option<Sender<JobCommand>>,
}

#[derive(Clone, Debug, PartialEq)]
enum JobCommand {
    Fetch(u64),
    Fetched(u64),
    Search(u64),
    Found(u64),
    Ended(TaskEnd),
    Save(u64),
    Saved(u64),
    Import,
    Progressed(Report),
    Imported(u64),
    Delete(u64),
    DeleteBoth(u64, u64),
    Trashed(u64),
    PutBack(u64),
    /// Puts an item in, recording nothing.
    Stock(u64),
    Restored(u64),
    Which(Option<Priority>),
    Ran(Priority),
    Panic,
    Hold,
    Note(u64),
    Reach(&'static str),
    ReachDeclared(&'static str),
    Reached(Result<(), OutboundError>),
    StopSearch,
    StopThenSearch(u64),
    /// Reads numbers without end.
    Flood,
    /// Searches in a stream that finds 0 and 1, and then looks on.
    SearchOn,
}

impl Commands for JobCommand {
    fn id(&self) -> &'static str {
        match self {
            JobCommand::Fetch(_) => "jobs.fetch",
            JobCommand::Fetched(_) => "jobs.fetched",
            JobCommand::Search(_) => "jobs.search",
            JobCommand::Found(_) => "jobs.found",
            JobCommand::Ended(_) => "jobs.ended",
            JobCommand::Save(_) => "jobs.save",
            JobCommand::Saved(_) => "jobs.saved",
            JobCommand::Import => "jobs.import",
            JobCommand::Progressed(_) => "jobs.progressed",
            JobCommand::Imported(_) => "jobs.imported",
            JobCommand::Delete(_) => "jobs.delete",
            JobCommand::Trashed(_) => "jobs.trashed",
            JobCommand::PutBack(_) => "jobs.put-back",
            JobCommand::Stock(_) => "jobs.stock",
            JobCommand::Restored(_) => "jobs.restored",
            JobCommand::Which(_) => "jobs.which",
            JobCommand::Ran(_) => "jobs.ran",
            JobCommand::Panic => "jobs.panic",
            JobCommand::Hold => "jobs.hold",
            JobCommand::Note(_) => "jobs.note",
            JobCommand::Reach(_) => "jobs.reach",
            JobCommand::ReachDeclared(_) => "jobs.reach-declared",
            JobCommand::DeleteBoth(..) => "jobs.delete-both",
            JobCommand::Reached(_) => "jobs.reached",
            JobCommand::StopSearch => "jobs.stop-search",
            JobCommand::StopThenSearch(_) => "jobs.stop-then-search",
            JobCommand::Flood => "jobs.flood",
            JobCommand::SearchOn => "jobs.search-on",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            JobCommand::ReachDeclared(_) => Attributes::new().uses(&[uses::NETWORK_OUTBOUND]),
            _ => Attributes::new(),
        }
    }
}

impl ModelCommands for JobCommand {
    type Model = Jobs;
}

impl Model for Jobs {
    type Command = JobCommand;

    fn run(&mut self, command: JobCommand, cx: &mut ModelCx<Jobs>) {
        match command {
            JobCommand::Fetch(n) => {
                cx.spawn(async move { n * 2 }, JobCommand::Fetched);
            }
            JobCommand::Search(n) => {
                let probe = Probe(Arc::clone(&self.dropped));
                cx.spawn(
                    async move {
                        let _probe = probe;
                        if n == 1 {
                            std::future::pending::<()>().await;
                        }
                        n
                    },
                    JobCommand::Found,
                )
                .replacing("search")
                .on_end(JobCommand::Ended);
            }
            JobCommand::Save(n) => {
                let gate = self.gate.clone();
                cx.spawn_blocking(
                    move || {
                        if n == 1 {
                            gate.wait();
                        }
                        n
                    },
                    JobCommand::Saved,
                )
                .latest("save")
                .on_end(JobCommand::Ended);
            }
            JobCommand::Import => {
                cx.spawn_blocking_with_progress(
                    |progress| {
                        progress.report(0.5, Text::message("importing"));
                        3_u64
                    },
                    JobCommand::Imported,
                )
                .on_progress(JobCommand::Progressed);
            }
            JobCommand::Delete(n) => {
                self.items.remove(&n);
                cx.spawn_compute(move || n, JobCommand::Trashed);
            }
            JobCommand::DeleteBoth(first, second) => {
                self.items.remove(&first);
                self.items.remove(&second);
                cx.spawn_blocking(move || first, JobCommand::Trashed);
                let gate = self.gate.clone();
                cx.spawn_blocking(
                    move || {
                        gate.wait();
                        second
                    },
                    JobCommand::Trashed,
                );
            }
            JobCommand::Trashed(n) => cx.undo(JobCommand::PutBack(n)),
            // Putting back is done in a task too, whose result records
            // the step's undo.
            JobCommand::PutBack(n) => {
                self.items.insert(n);
                cx.spawn_compute(move || n, JobCommand::Restored);
            }
            JobCommand::Restored(n) => cx.undo(JobCommand::Delete(n)),
            JobCommand::Stock(n) => {
                self.items.insert(n);
            }
            JobCommand::Which(asked) => {
                let mut spawning = cx.spawn_compute(pool::priority, JobCommand::Ran);
                if let Some(asked) = asked {
                    spawning.priority(asked);
                }
            }
            JobCommand::Panic => {
                cx.spawn_compute(|| -> u64 { panic!("the task failed") }, JobCommand::Note);
            }
            JobCommand::Hold => self.sender = Some(cx.sender()),
            JobCommand::StopSearch => cx.cancel("search"),
            JobCommand::StopThenSearch(n) => {
                cx.cancel("search");
                cx.spawn(async move { n }, JobCommand::Found).replacing("search");
            }
            JobCommand::Flood => {
                let probe = Probe(Arc::clone(&self.dropped));
                let given = Arc::clone(&self.given);
                let numbers = Numbers { given, until: u64::MAX, _probe: probe };
                cx.stream(numbers, JobCommand::Note);
            }
            JobCommand::SearchOn => {
                let probe = Probe(Arc::clone(&self.dropped));
                let numbers = Numbers { given: Arc::clone(&self.given), until: 2, _probe: probe };
                cx.stream(numbers, JobCommand::Found).replacing("search").on_end(JobCommand::Ended);
            }
            JobCommand::Reach(url) | JobCommand::ReachDeclared(url) => {
                let url = Url::parse(url).unwrap();
                cx.spawn(async move { outbound(&url).await }, JobCommand::Reached);
            }
            JobCommand::Fetched(_)
            | JobCommand::Found(_)
            | JobCommand::Ended(_)
            | JobCommand::Saved(_)
            | JobCommand::Progressed(_)
            | JobCommand::Imported(_)
            | JobCommand::Ran(_)
            | JobCommand::Note(_)
            | JobCommand::Reached(_) => {}
        }
        trace(format!("{command:?} from {:?}", cx.origin()));
        self.clients.push(cx.client_key().map(str::to_owned));
    }
}

fn jobs() -> (Runtime, Shared<Jobs>) {
    let runtime = App::new("org.dukovo.test").model(Jobs::default()).start(
        Box::new(|| "2026-12-12T12:00:00Z".parse().unwrap()),
        crate::rng::Rng::seeded(1),
        crate::app::Folders::nowhere(),
    );
    (runtime, Shared::of_app())
}

fn send(runtime: &mut Runtime, jobs: &Shared<Jobs>, command: JobCommand) {
    runtime.send(Address::Model(jobs.id()), Box::new(command), Origin::Person);
}

#[test]
fn a_task_s_output_comes_back_in_its_chain() {
    let (mut runtime, jobs) = jobs();
    runtime.send(
        Address::Model(jobs.id()),
        Box::new(JobCommand::Fetch(4)),
        Origin::client("Terminal"),
    );
    runtime.settle();
    assert_eq!(
        take_trace(),
        ["Fetch(4) from Client(\"Terminal\")", "Fetched(8) from Client(\"Terminal\")"]
    );
}

#[test]
fn replacing_ends_the_earlier_task_first_and_drops_it_on_the_ui_thread() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Search(1));
    runtime.run_until_idle();
    send(&mut runtime, &jobs, JobCommand::Search(2));
    runtime.settle();
    assert_eq!(
        take_trace(),
        [
            "Search(1) from Person",
            "Search(2) from Person",
            "Ended(Replaced) from Person",
            "Found(2) from Person"
        ]
    );
    // Search 1's future, waiting for good, comes back to be dropped here.
    let dropped = Arc::clone(&jobs.get().dropped);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while dropped.lock().unwrap().len() < 2 {
        assert!(std::time::Instant::now() < deadline, "the canceled future never came back");
        runtime.run_until_idle();
        thread::yield_now();
    }
    assert!(dropped.lock().unwrap().contains(&thread::current().id()));
}

#[test]
fn latest_runs_after_the_running_one_and_replaces_the_one_waiting() {
    let (mut runtime, jobs) = jobs();
    for n in 1..=3 {
        send(&mut runtime, &jobs, JobCommand::Save(n));
        runtime.run_until_idle();
    }
    jobs.get().gate.open();
    runtime.settle();
    assert_eq!(
        take_trace(),
        [
            "Save(1) from Person",
            "Save(2) from Person",
            "Save(3) from Person",
            "Ended(Replaced) from Person",
            "Saved(1) from Person",
            "Saved(3) from Person"
        ]
    );
}

/// Runs `command` as a client's call begins with it, and returns the
/// call's chain.
fn call(runtime: &mut Runtime, jobs: &Shared<Jobs>, command: JobCommand) -> Arc<Chain> {
    let client = Client { number: 1, name: "Terminal".into(), app: None, key: "7f".into() };
    let chain = Arc::new(Chain::called(runtime.client_call(client, 1), &command));
    runtime.run_batch_with(|runtime, _| {
        runtime.run_call(Address::Model(jobs.id()), Box::new(command), &chain, None);
        true
    });
    chain
}

#[test]
fn a_call_that_is_given_up_ends_its_tasks_and_tells_their_owners() {
    let (mut runtime, jobs) = jobs();
    let chain = call(&mut runtime, &jobs, JobCommand::Search(1));
    assert!(runtime.goes_on(&chain));
    runtime.give_up_call(&chain);
    runtime.settle();
    assert!(!runtime.goes_on(&chain));
    assert_eq!(
        take_trace(),
        ["Search(1) from Client(\"Terminal\")", "Ended(CallerCanceled) from Client(\"Terminal\")"]
    );
}

#[test]
fn a_call_that_is_given_up_leaves_its_latest_write_to_finish() {
    let (mut runtime, jobs) = jobs();
    let chain = call(&mut runtime, &jobs, JobCommand::Save(1));
    runtime.give_up_call(&chain);
    runtime.run_until_idle();
    assert_eq!(runtime.tasks_left(), 1);
    jobs.get().gate.open();
    runtime.settle();
    assert_eq!(
        take_trace(),
        ["Save(1) from Client(\"Terminal\")", "Saved(1) from Client(\"Terminal\")"]
    );
    // The answer of the call's task is of the call too, and what the person
    // does next is nobody's.
    let key = Some("7f".to_owned());
    assert_eq!(jobs.get().clients, [key.clone(), key.clone()]);
    runtime.send(Address::Model(jobs.id()), Box::new(JobCommand::Search(2)), Origin::Person);
    runtime.settle();
    assert_eq!(jobs.get().clients, [key.clone(), key, None, None]);
}

#[test]
fn progress_reaches_its_owner_before_the_result() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Import);
    runtime.settle();
    let trace = take_trace();
    assert_eq!(trace[0], "Import from Person");
    assert!(trace[1].starts_with("Progressed(Report { fraction: Some(0.5)"));
    assert_eq!(trace[2], "Imported(3) from Person");
}

#[test]
fn a_task_s_result_records_into_the_step_of_the_command_that_spawned_it() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Stock(5));
    runtime.run_until_idle();
    send(&mut runtime, &jobs, JobCommand::Delete(5));
    runtime.run_until_idle();
    // The step waits on its task, holding nothing yet: undo passes it over.
    assert_eq!(runtime.history_len(), 1);
    runtime.settle();
    assert_eq!(runtime.history_len(), 1);
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.run_until_idle();
    assert!(jobs.get().items.contains(&5));
}

#[test]
fn a_latest_write_holds_no_undo_step_open_where_another_task_does() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Save(1));
    runtime.run_until_idle();
    assert_eq!(runtime.tasks_left(), 1, "the write is still waiting");
    assert_eq!(runtime.history_len(), 0, "and it holds no step");
    jobs.get().gate.open();
    runtime.settle();
    assert_eq!(runtime.history_len(), 0);
}

#[test]
fn the_undo_of_a_step_done_in_a_task_can_be_redone_and_undone_again() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Stock(5));
    send(&mut runtime, &jobs, JobCommand::Delete(5));
    runtime.settle();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.settle();
    assert!(jobs.get().items.contains(&5));
    // The undo's own task recorded the redo.
    assert!(matches!(runtime.redo(None), Undone::Ran));
    runtime.settle();
    assert!(!jobs.get().items.contains(&5));
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.settle();
    assert!(jobs.get().items.contains(&5));
}

/// A window that shows nothing and does nothing.
struct Still;

impl Component for Still {
    type Command = ViewerCommand;

    fn view(&self) -> Element<ViewerCommand> {
        Element::empty()
    }

    fn run(&mut self, _: ViewerCommand, _: &mut Cx<Still>) {}
}

#[test]
fn a_redo_step_waiting_on_its_task_outlives_a_window_closing() {
    let (mut runtime, jobs) = jobs();
    let window = runtime.open_root(Still);
    send(&mut runtime, &jobs, JobCommand::Stock(5));
    send(&mut runtime, &jobs, JobCommand::Delete(5));
    runtime.settle();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    // The undo runs, and its task's result has yet to record the redo
    // when the window closes.
    runtime.run_batch();
    runtime.close_root(window);
    runtime.settle();
    assert!(matches!(runtime.redo(None), Undone::Ran));
    runtime.settle();
    assert!(!jobs.get().items.contains(&5));
}

#[test]
fn a_task_takes_its_chain_s_priority_or_the_one_it_asks() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Which(None));
    runtime.send(Address::Model(jobs.id()), Box::new(JobCommand::Which(None)), Origin::App);
    send(&mut runtime, &jobs, JobCommand::Which(Some(Priority::Background)));
    send(&mut runtime, &jobs, JobCommand::Which(Some(Priority::Interactive)));
    runtime.settle();
    let ran: Vec<String> =
        take_trace().into_iter().filter(|line| line.starts_with("Ran")).collect();
    let mut ran = ran;
    ran.sort();
    assert_eq!(
        ran,
        [
            "Ran(Background) from Person",
            "Ran(UserInitiated) from Person",
            "Ran(UserInitiated) from Person",
            "Ran(Utility) from App"
        ]
    );
}

#[test]
#[should_panic(expected = "the task failed")]
fn a_task_s_panic_ends_the_app() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Panic);
    runtime.settle();
}

#[test]
fn a_sender_delivers_in_order_and_refuses_once_its_owner_ended() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Hold);
    runtime.run_until_idle();
    take_trace();
    let sender = jobs.get().sender.clone().unwrap();
    thread::spawn(move || {
        for n in 1..=3 {
            assert!(sender.send(JobCommand::Note(n)));
        }
    })
    .join()
    .unwrap();
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["Note(1) from App", "Note(2) from App", "Note(3) from App"]);
}

// A window whose tasks end with it.

struct Viewer {
    gate: Gate,
    wrote: Arc<AtomicBool>,
}

#[derive(Clone, Debug, PartialEq)]
enum ViewerCommand {
    Done(u64),
}

impl Commands for ViewerCommand {
    fn id(&self) -> &'static str {
        "viewer.done"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

impl Component for Viewer {
    type Command = ViewerCommand;

    fn view(&self) -> Element<ViewerCommand> {
        Element::empty()
    }

    fn start(&self, cx: &mut Cx<Viewer>) {
        let (first, second) = (self.gate.clone(), self.gate.clone());
        let wrote = Arc::clone(&self.wrote);
        cx.spawn_blocking_with_progress(
            move |progress| {
                first.wait();
                u64::from(progress.is_canceled())
            },
            ViewerCommand::Done,
        );
        cx.spawn_blocking(
            move || {
                second.wait();
                wrote.store(true, Ordering::SeqCst);
                2_u64
            },
            ViewerCommand::Done,
        )
        .latest("write");
    }

    fn run(&mut self, command: ViewerCommand, _: &mut Cx<Viewer>) {
        trace(format!("{command:?}"));
    }
}

/// A window that follows a stream, which asks the app whether it may
/// connect.
struct Follower;

impl Component for Follower {
    type Command = ViewerCommand;

    fn view(&self) -> Element<ViewerCommand> {
        Element::empty()
    }

    fn subscriptions(&self) -> Subscriptions<ViewerCommand> {
        subscriptions![
            subscription::stream("news", || async {
                outbound(&Url::parse("https://news.example").expect("an address")).await?;
                let given = Arc::new(AtomicU64::new(7));
                Ok::<_, OutboundError>(Numbers { given, until: 8, _probe: Probe(Arc::default()) })
            })
            .map(ViewerCommand::Done)
        ]
    }

    fn run(&mut self, command: ViewerCommand, _: &mut Cx<Follower>) {
        trace(format!("{command:?}"));
    }
}

#[test]
fn an_app_is_not_at_rest_while_a_stream_waits_for_its_answer() {
    let mut runtime = Runtime::for_test("2026-12-12T12:00:00Z");
    runtime.open_root(Follower);
    runtime.run_batch();
    wait_until("the stream rests once it has asked", || runtime.tasks_left() == 0);
    assert!(runtime.has_arrivals(), "what it asked waits for a batch");
    runtime.settle();
    assert_eq!(take_trace(), ["Done(7)"]);
    assert!(!runtime.has_arrivals());
}

#[test]
fn a_window_s_end_cancels_its_tasks_but_its_writes_finish() {
    let mut runtime = Runtime::for_test("2026-12-12T12:00:00Z");
    let gate = Gate::default();
    let wrote = Arc::new(AtomicBool::new(false));
    let window = runtime.open_root(Viewer { gate: gate.clone(), wrote: Arc::clone(&wrote) });
    runtime.run_until_idle();
    runtime.close_root(window);
    assert_eq!(runtime.tasks_left(), 1);
    gate.open();
    runtime.settle();
    assert!(wrote.load(Ordering::SeqCst), "the write ran to its end");
    assert!(take_trace().is_empty(), "the window heard nothing");
}

#[test]
fn quit_ends_every_task_but_the_writes_it_waits_for() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Search(1));
    send(&mut runtime, &jobs, JobCommand::Save(1));
    runtime.run_until_idle();
    assert_eq!(runtime.tasks_left(), 2);
    runtime.quit();
    assert_eq!(runtime.tasks_left(), 1);
    jobs.get().gate.open();
    runtime.settle();
    assert_eq!(runtime.tasks_left(), 0);
    assert!(take_trace().contains(&"Saved(1) from Person".to_owned()));
}

#[test]
fn outbound_holds_a_client_to_what_its_first_command_declared() {
    let (mut runtime, jobs) = jobs();
    let to = Address::Model(jobs.id());
    let client = || Origin::client("Terminal");
    // One at a time: each client's command marks the model, and a later
    // chain that meets the mark is asked about (the next test).
    runtime.send(to, Box::new(JobCommand::ReachDeclared("https://example.org/")), client());
    runtime.settle();
    runtime.send(to, Box::new(JobCommand::Reach("https://example.org/")), Origin::Person);
    runtime.settle();
    runtime.send(to, Box::new(JobCommand::Reach("https://example.org/")), client());
    runtime.settle();
    let reached: Vec<String> =
        take_trace().into_iter().filter(|line| line.starts_with("Reached")).collect();
    assert_eq!(reached.len(), 3);
    assert_eq!(reached.iter().filter(|line| line.starts_with("Reached(Ok")).count(), 2);
    assert!(reached[2].contains("Undeclared(\"network.outbound\")"), "{reached:?}");
}

#[test]
fn outbound_in_the_app_s_own_chain_asks_about_the_marks_it_met() {
    let (mut runtime, jobs) = jobs();
    let to = Address::Model(jobs.id());
    // A client's change marks the model...
    runtime.send(to, Box::new(JobCommand::PutBack(1)), Origin::client("Terminal"));
    runtime.run_until_idle();
    // ...so the app's own send from it is asked about on the marks' card,
    // which a test answers with a no until it says otherwise.
    runtime.send(to, Box::new(JobCommand::Reach("https://example.org/")), Origin::App);
    runtime.settle();
    runtime.set_consent(|_| true);
    runtime.send(to, Box::new(JobCommand::Reach("http://printer.local/")), Origin::App);
    runtime.settle();
    let reached: Vec<String> =
        take_trace().into_iter().filter(|line| line.starts_with("Reached")).collect();
    assert_eq!(reached.len(), 2);
    assert!(reached[0].contains("Marked(\"network.outbound\")"), "{reached:?}");
    assert!(reached[1].starts_with("Reached(Ok"), "{reached:?}");
}

#[test]
fn a_cancel_reaches_a_task_spawned_earlier_in_the_same_batch_and_none_after_it() {
    let (mut runtime, jobs) = jobs();
    // Both run in one batch: the search has not begun when the stop runs.
    send(&mut runtime, &jobs, JobCommand::Search(2));
    send(&mut runtime, &jobs, JobCommand::StopSearch);
    runtime.settle();
    let trace = take_trace();
    assert!(!trace.contains(&"Found(2) from Person".to_owned()), "{trace:?}");
    assert!(trace.iter().any(|line| line.starts_with("Ended(Canceled(")), "{trace:?}");

    send(&mut runtime, &jobs, JobCommand::StopThenSearch(5));
    runtime.settle();
    assert!(take_trace().contains(&"Found(5) from Person".to_owned()));
}

#[test]
fn a_result_after_its_step_was_undone_records_a_step_of_its_own() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Stock(5));
    send(&mut runtime, &jobs, JobCommand::Stock(6));
    runtime.run_until_idle();
    // One command whose two tasks each record: the first lands, is undone,
    // and then the second lands.
    send(&mut runtime, &jobs, JobCommand::DeleteBoth(5, 6));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !matches!(runtime.undo(None), Undone::Ran) {
        assert!(std::time::Instant::now() < deadline, "the first result never came");
        runtime.run_until_idle();
        thread::yield_now();
    }
    runtime.run_until_idle();
    assert!(jobs.get().items.contains(&5), "undo put 5 back");
    jobs.get().gate.open();
    runtime.settle();
    assert!(!jobs.get().items.contains(&6), "6 is in the trash");
    assert!(matches!(runtime.undo(None), Undone::Ran), "nothing undoes 6's removal");
    runtime.settle();
    assert!(jobs.get().items.contains(&6), "6 cannot be put back");
}

#[test]
fn a_result_after_the_history_gave_its_step_up_records_a_step_of_its_own() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Stock(5));
    send(&mut runtime, &jobs, JobCommand::Stock(6));
    // One of its two tasks records, and the other waits at the gate while
    // the person goes on.
    send(&mut runtime, &jobs, JobCommand::DeleteBoth(5, 6));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while runtime.steps(None, false).is_empty() {
        assert!(std::time::Instant::now() < deadline, "the first result never came");
        runtime.run_until_idle();
        thread::yield_now();
    }
    for n in 0..MOST_STEPS as u64 {
        send(&mut runtime, &jobs, JobCommand::Trashed(100 + n));
    }
    runtime.run_until_idle();
    assert_eq!(runtime.steps(None, false).len(), MOST_STEPS);
    jobs.get().gate.open();
    runtime.settle();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.settle();
    assert!(jobs.get().items.contains(&6), "6 cannot be put back");
    assert!(!jobs.get().items.contains(&5), "the step that was given up came back");
}

#[test]
fn a_step_that_holds_nothing_yet_takes_no_other_s_place_in_the_history() {
    let (mut runtime, jobs) = jobs();
    for n in 0..MOST_STEPS as u64 {
        send(&mut runtime, &jobs, JobCommand::Trashed(100 + n));
    }
    runtime.run_until_idle();
    assert_eq!(runtime.steps(None, false).len(), MOST_STEPS);
    send(&mut runtime, &jobs, JobCommand::Save(1));
    runtime.run_until_idle();
    assert_eq!(runtime.steps(None, false).len(), MOST_STEPS, "a step was given up for nothing");
    jobs.get().gate.open();
    runtime.settle();
}

#[test]
fn a_command_that_records_nothing_keeps_redo() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Stock(5));
    send(&mut runtime, &jobs, JobCommand::Delete(5));
    runtime.settle();
    assert!(matches!(runtime.undo(None), Undone::Ran));
    runtime.settle();
    assert!(runtime.undo_state(None, true).is_available(), "redo is there");
    send(&mut runtime, &jobs, JobCommand::Fetch(1));
    runtime.settle();
    assert!(runtime.undo_state(None, true).is_available(), "a refresh took redo away");
}

#[test]
fn a_cancel_stops_a_result_that_came_but_has_not_run() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Search(2));
    runtime.run_until_idle();
    come_back(&runtime);
    take_trace();
    send(&mut runtime, &jobs, JobCommand::StopSearch);
    runtime.settle();
    let trace = take_trace();
    assert!(!trace.iter().any(|line| line.starts_with("Found")), "{trace:?}");
    assert!(trace.iter().any(|line| line.starts_with("Ended(Canceled(")), "{trace:?}");

    // A search that replaces it stops its result as well.
    send(&mut runtime, &jobs, JobCommand::Search(3));
    runtime.run_until_idle();
    come_back(&runtime);
    take_trace();
    send(&mut runtime, &jobs, JobCommand::Search(4));
    runtime.settle();
    assert_eq!(
        take_trace(),
        ["Search(4) from Person", "Ended(Replaced) from Person", "Found(4) from Person"]
    );
}

#[test]
fn a_stream_that_is_replaced_runs_none_of_what_it_gave_before() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::SearchOn);
    runtime.run_batch();
    let given = Arc::clone(&jobs.get().given);
    // It looks on once both it found are handed over.
    wait_until("the stream never looked on", || given.load(Ordering::Relaxed) > 2);
    take_trace();
    send(&mut runtime, &jobs, JobCommand::Search(5));
    runtime.settle();
    assert_eq!(
        take_trace(),
        ["Search(5) from Person", "Ended(Replaced) from Person", "Found(5) from Person"]
    );
}

/// Waits until a task hands something back, which the next batch takes.
fn come_back(runtime: &Runtime) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    assert!(runtime.wait_for_tasks(deadline), "no task came back");
}

/// The numbers below `until`, always ready, and then none for good.
struct Numbers {
    given: Arc<AtomicU64>,
    until: u64,
    _probe: Probe,
}

impl Stream for Numbers {
    type Item = u64;

    fn poll_next(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<u64>> {
        let next = self.given.fetch_add(1, Ordering::Relaxed);
        if next < self.until { Poll::Ready(Some(next)) } else { Poll::Pending }
    }
}

/// Waits until `is_so`, for ten seconds at most.
fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !is_so() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        thread::yield_now();
    }
}

#[test]
fn a_stream_that_is_always_ready_waits_for_the_ui_thread_and_ends_with_the_app() {
    let (mut runtime, jobs) = jobs();
    send(&mut runtime, &jobs, JobCommand::Flood);
    runtime.run_batch();
    let given = Arc::clone(&jobs.get().given);
    let given = || given.load(Ordering::Relaxed);
    let room = MOST_UNTAKEN as u64;
    wait_until("the stream never filled its room", || given() == room);
    thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(given(), room, "it went on with nobody taking its items");
    runtime.run_batch();
    wait_until("the stream never went on", || given() > room);
    let dropped = Arc::clone(&jobs.get().dropped);
    drop((runtime, jobs));
    wait_until("the stream outlived its app", || !dropped.lock().unwrap().is_empty());
}
