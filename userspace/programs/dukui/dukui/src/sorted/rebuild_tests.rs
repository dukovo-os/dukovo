// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `rebuild_later` through a window on the real CPU pool.

use std::cell::{Cell, RefCell};

use super::Sorted;
use crate::ids::Address;
use crate::runtime::Runtime;
use crate::test_gate::Gate;
use crate::{Attributes, Commands, Component, Cx, Element, Keys, Origin};

thread_local! {
    static TRACE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn trace(line: impl Into<String>) {
    TRACE.with_borrow_mut(|trace| trace.push(line.into()));
}

fn take_trace() -> Vec<String> {
    TRACE.with_borrow_mut(std::mem::take)
}

thread_local! {
    /// The keys the finder's view held at each of its builds.
    static VIEWS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    /// The numbers the finder's view had last, in their order.
    static SHOWN: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// How many commands the finder ran.
    static RUNS: Cell<usize> = const { Cell::new(0) };
}

fn take_views() -> Vec<usize> {
    VIEWS.with_borrow_mut(std::mem::take)
}

/// A window with a list of the numbers below a limit, newest first.
struct Finder {
    visible: Sorted<u32, i64>,
    /// Holds the rebuild's work back until a test opens it.
    gate: Gate,
}

#[derive(Clone, Debug, PartialEq)]
enum FinderCommand {
    /// Rebuilds the list from the numbers below the limit.
    Below(u32),
    /// Rebuilds, and asks for only the newest of such rebuilds.
    LatestBelow(u32),
    /// Rebuilds in the order asked for already, after one that runs.
    AgainBelow(u32),
    /// Rebuilds with no command to send when the order lands.
    Silently(u32),
    /// Turns the order, with the lowest number below the limit first.
    Turn(u32),
    /// Asks again for one number, by the turned order.
    AskTurned(u32),
    /// Says how many keys the list holds.
    Look,
    /// Rebuilds as a rebuild that is not later does.
    Now(u32),
    /// Asks again for one number, which `Below` and `Now` rules leave out
    /// when it is 4.
    Ask(u32),
    /// Takes one number out of the list.
    Drop(u32),
    Landed(Keys<u32>),
}

impl Commands for FinderCommand {
    fn id(&self) -> &'static str {
        "finder.command"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// The sort key of a number in a list that shows the newest first and
/// never shows 4.
fn newest_first() -> impl Fn(&u32) -> Option<i64> {
    |key| (*key != 4).then_some(-i64::from(*key))
}

impl Component for Finder {
    type Command = FinderCommand;

    fn view(&self) -> Element<FinderCommand> {
        VIEWS.with_borrow_mut(|views| views.push(self.visible.len()));
        SHOWN.set(self.visible.keys().to_vec());
        Element::empty()
    }

    fn run(&mut self, command: FinderCommand, cx: &mut Cx<Finder>) {
        RUNS.with(|runs| runs.set(runs.get() + 1));
        match command {
            FinderCommand::Look => trace(format!("{} keys", self.visible.len())),
            FinderCommand::Silently(limit) => {
                let gate = self.gate.clone();
                let key_of = move |key: &u32| {
                    gate.wait();
                    (*key < limit).then(|| -i64::from(*key))
                };
                self.visible.rebuild_later(cx, 0..limit, key_of);
            }
            FinderCommand::Turn(limit) => {
                let gate = self.gate.clone();
                let key_of = move |key: &u32| {
                    gate.wait();
                    Some(i64::from(*key))
                };
                self.visible.rebuild_later(cx, 0..limit, key_of);
            }
            FinderCommand::AskTurned(key) => {
                self.visible.update([key], |key| Some(i64::from(*key)));
            }
            FinderCommand::AgainBelow(limit) => {
                let gate = self.gate.clone();
                let key_of = move |key: &u32| {
                    gate.wait();
                    Some(-i64::from(*key))
                };
                let again = self.visible.rebuild_again(cx, 0..limit, key_of);
                again.latest("rebuild").then(FinderCommand::Landed);
            }
            FinderCommand::Below(limit) | FinderCommand::LatestBelow(limit) => {
                let gate = self.gate.clone();
                let key_of = move |key: &u32| {
                    gate.wait();
                    (*key < limit).then(|| -i64::from(*key))
                };
                let later = self.visible.rebuild_later(cx, 0..limit + 3, key_of);
                if matches!(command, FinderCommand::LatestBelow(_)) {
                    later.latest("rebuild").then(FinderCommand::Landed);
                } else {
                    later.then(FinderCommand::Landed);
                }
            }
            FinderCommand::Now(limit) => {
                self.visible.rebuild(0..limit, newest_first());
            }
            FinderCommand::Ask(key) => self.visible.update([key], newest_first()),
            FinderCommand::Drop(key) => self.visible.update([key], |_| None),
            FinderCommand::Landed(keys) => trace(format!(
                "{} now, the command's keys are the list's: {}",
                self.visible.len(),
                self.visible.keys() == keys
            )),
        }
    }
}

fn open(gate: &Gate) -> (Runtime, crate::ids::InstanceId) {
    let mut runtime = Runtime::for_test("2026-12-12T12:00:00Z");
    let mut visible = Sorted::new();
    visible.rebuild([100, 101], |key: &u32| Some(-i64::from(*key)));
    let window = runtime.open_root(Finder { visible, gate: gate.clone() });
    (runtime, window)
}

fn send(runtime: &mut Runtime, window: crate::ids::InstanceId, command: FinderCommand) {
    runtime.send(Address::Instance(window), Box::new(command), Origin::Person);
}

#[test]
fn a_rebuild_later_lands_as_one_command_and_the_old_order_shows_until_then() {
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    send(&mut runtime, window, FinderCommand::Below(10));
    runtime.run_until_idle();
    send(&mut runtime, window, FinderCommand::Look);
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["2 keys"], "the old order shows while the task is held back");
    gate.open();
    runtime.settle();
    assert_eq!(take_trace(), ["10 now, the command's keys are the list's: true"]);
}

#[test]
fn a_rebuild_later_with_no_command_takes_effect_by_itself_and_builds_the_view_again() {
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    send(&mut runtime, window, FinderCommand::Silently(10));
    runtime.run_until_idle();
    take_views();
    RUNS.with(|runs| runs.set(0));
    gate.open();
    runtime.settle();
    assert_eq!(RUNS.with(Cell::get), 0, "no command ran: the order landed on its own");
    assert_eq!(take_views(), [10], "the view was built once more, with the new order");
    send(&mut runtime, window, FinderCommand::Look);
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["10 keys"]);
}

#[test]
fn a_change_after_a_rebuild_landed_is_made_to_the_order_that_landed() {
    let gate = Gate::default();
    gate.open();
    let (mut runtime, window) = open(&gate);
    send(&mut runtime, window, FinderCommand::Silently(10));
    runtime.settle();
    send(&mut runtime, window, FinderCommand::Drop(5));
    send(&mut runtime, window, FinderCommand::Look);
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["9 keys"]);
}

#[test]
fn a_rebuild_that_has_not_landed_changes_nothing_that_is_read() {
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    send(&mut runtime, window, FinderCommand::Below(10));
    runtime.run_until_idle();
    assert!(take_trace().is_empty(), "the task is held back, so nothing landed");
    send(&mut runtime, window, FinderCommand::Drop(100));
    send(&mut runtime, window, FinderCommand::Look);
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["1 keys"], "the update changed the order shown at once");
    gate.open();
    runtime.settle();
    assert_eq!(take_trace(), ["10 now, the command's keys are the list's: true"]);
}

#[test]
fn an_update_while_a_rebuild_runs_is_applied_to_the_order_that_lands() {
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    send(&mut runtime, window, FinderCommand::Below(10));
    runtime.run_until_idle();
    // The rebuild's answer for 4 was to keep it; this update's is to drop it.
    send(&mut runtime, window, FinderCommand::Ask(4));
    runtime.run_until_idle();
    gate.open();
    runtime.settle();
    assert_eq!(take_trace(), ["9 now, the command's keys are the list's: true"]);
}

#[test]
fn a_rebuild_forgets_the_rebuild_later_that_was_running() {
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    send(&mut runtime, window, FinderCommand::Below(10));
    runtime.run_until_idle();
    send(&mut runtime, window, FinderCommand::Now(3));
    runtime.run_until_idle();
    gate.open();
    runtime.settle();
    assert!(take_trace().is_empty(), "the rebuild that was forgotten sends nothing");
    send(&mut runtime, window, FinderCommand::Look);
    runtime.run_until_idle();
    assert_eq!(take_trace(), ["3 keys"]);
}

#[test]
fn latest_runs_only_the_newest_of_the_rebuilds_asked_for_while_one_runs() {
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    for limit in [10, 20, 30] {
        send(&mut runtime, window, FinderCommand::LatestBelow(limit));
        runtime.run_until_idle();
    }
    gate.open();
    runtime.settle();
    // The first rebuild was running and ends, the second was waiting and
    // never runs, and only the newest one's order lands and sends its
    // command.
    assert_eq!(take_trace(), ["30 now, the command's keys are the list's: true"]);
}

#[test]
fn rows_that_come_faster_than_they_are_sorted_show_with_each_order_that_lands() {
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    for limit in [10, 20, 30] {
        send(&mut runtime, window, FinderCommand::AgainBelow(limit));
        runtime.run_until_idle();
    }
    // What is told meanwhile is true of each of them.
    send(&mut runtime, window, FinderCommand::Drop(5));
    runtime.run_until_idle();
    gate.open();
    runtime.settle();
    let landed = |keys| format!("{keys} now, the command's keys are the list's: true");
    assert_eq!(take_trace(), [landed(9), landed(29)]);
    drop(runtime);
    // Another order that is asked for takes the place of both.
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    for command in [
        FinderCommand::AgainBelow(10),
        FinderCommand::AgainBelow(20),
        FinderCommand::LatestBelow(30),
    ] {
        send(&mut runtime, window, command);
        runtime.run_until_idle();
    }
    gate.open();
    runtime.settle();
    assert_eq!(take_trace(), [landed(30)]);
}

/// A list that is turned while its items change, as a folder is that the
/// person sorts the other way while files are written to it.
#[test]
fn a_list_that_is_being_turned_takes_changes_that_know_the_new_order_only() {
    let gate = Gate::default();
    let (mut runtime, window) = open(&gate);
    send(&mut runtime, window, FinderCommand::Now(10));
    send(&mut runtime, window, FinderCommand::Turn(10));
    for key in [8, 1, 20] {
        send(&mut runtime, window, FinderCommand::AskTurned(key));
    }
    for key in [9, 0, 5] {
        send(&mut runtime, window, FinderCommand::Drop(key));
    }
    runtime.run_until_idle();
    assert_eq!(SHOWN.take(), [8, 7, 6, 3, 2, 1, 20], "the old order, with what is new at its end");
    gate.open();
    runtime.settle();
    assert_eq!(SHOWN.take(), [1, 2, 3, 4, 6, 7, 8, 20]);
}
