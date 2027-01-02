// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The palette offers what a query lists for a command no control holds,
//! and nothing where the query gives nothing.

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use tokio::sync::Notify;

use crate::access::Role;
use crate::testing::TestApp;
use crate::{
    CommandArg, CommandState, Commands, Component, Cx, Declare, Element, IntoElement, Later, Names,
    Origin, Text, button, col, queries,
};

thread_local! {
    static RAN: RefCell<Vec<(Desk, Origin)>> = const { RefCell::new(Vec::new()) };
    /// How many files a name was asked for.
    static NAMED: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, CommandArg)]
pub(crate) struct FileId(u64);

#[derive(Commands)]
#[commands(component = Counter, prefix = "desk")]
pub(crate) enum Desk {
    /// Empties the desk.
    Clear,
    /// Opens a file used lately.
    Open(#[arg(choices = recent)] FileId),
    /// Goes to a page.
    Page(#[arg(choices = pages)] u32),
    /// Cannot run for any file.
    Burn(#[arg(choices = recent)] FileId),
    /// Its query lists every file there is.
    Find(#[arg(choices = all)] FileId),
    /// Its query fails.
    Join(#[arg(choices = accounts)] u32),
    /// Its query answers nothing.
    Forget(#[arg(choices = none)] u32),
    /// Its query shows only after a card.
    Visit(#[arg(choices = places)] u32),
    /// Its choices come later.
    Sync(#[arg(choices = later)] u32),
    /// Takes two fields.
    Move {
        #[arg(choices = recent)]
        file: FileId,
        copy: bool,
    },
}

#[derive(Default)]
struct Counter {
    gate: Arc<Notify>,
}

impl Names<FileId> for Counter {
    fn name(&self, file: &FileId) -> Option<Text> {
        NAMED.set(NAMED.get() + 1);
        Some(Text::data(match file.0 {
            1 => "Budget",
            2 => "Letter",
            _ => "Notes\nof May",
        }))
    }
}

#[allow(clippy::unused_self)]
#[queries]
impl Counter {
    /// The files used lately.
    fn recent(&self) -> Vec<FileId> {
        vec![FileId(1), FileId(2), FileId(3)]
    }

    /// Every file.
    fn all(&self) -> Vec<FileId> {
        (0..100_000).map(FileId).collect()
    }

    /// The pages there are.
    fn pages(&self) -> Vec<u32> {
        (101..113).collect()
    }

    /// The accounts.
    fn accounts(&self) -> Result<Vec<u32>, Text> {
        Err(Text::data("Locked."))
    }

    /// Nothing.
    fn none(&self) -> Vec<u32> {
        Vec::new()
    }

    /// Where the person has been.
    #[query(sensitive)]
    fn places(&self) -> Vec<u32> {
        vec![5]
    }

    /// What a sync may take.
    fn later(&self) -> Later<Vec<u32>> {
        let gate = Arc::clone(&self.gate);
        Later::spawn(async move {
            gate.notified().await;
            vec![7]
        })
    }
}

impl Component for Counter {
    type Command = Desk;

    fn declare(d: &mut Declare<Counter>) {
        d.queries();
        d.names::<FileId>();
    }

    fn view(&self) -> Element<Desk> {
        col![button(Desk::Clear)].into_element()
    }

    fn command_state(&self, command: &Desk) -> CommandState {
        match command {
            Desk::Burn(_) => CommandState::unavailable(Text::verbatim("It is wet.")),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Desk, cx: &mut Cx<Counter>) {
        let origin = cx.origin().clone();
        RAN.with_borrow_mut(|ran| ran.push((command, origin)));
    }
}

fn open(app: &mut TestApp, words: &str) {
    app.press("Ctrl+Shift+P");
    for letter in words.chars() {
        match letter {
            ' ' => app.press("Space"),
            _ => app.press(&letter.to_string()),
        }
    }
}

#[test]
fn a_listed_value_reads_by_its_name_and_runs_as_the_persons() {
    let mut app = TestApp::showing(Counter::default());
    open(&mut app, "open");
    app.expect(Role::ListItem, "Open: Budget");
    app.expect(Role::ListItem, "Open: Letter");
    for letter in [" ", "l", "e", "t"] {
        app.press(if letter == " " { "Space" } else { letter });
    }
    app.press("Enter");
    assert_eq!(RAN.take(), [(Desk::Open(FileId(2)), Origin::Person)]);
}

#[test]
fn a_name_of_two_lines_is_one_row() {
    let mut app = TestApp::showing(Counter::default());
    open(&mut app, "open");
    app.expect(Role::ListItem, "Open: Notes of May");
}

#[test]
fn a_query_that_lists_everything_is_left_to_a_control_and_names_nothing() {
    let mut app = TestApp::showing(Counter::default());
    NAMED.set(0);
    open(&mut app, "find budget");
    app.expect_none(Role::ListItem, "Find: Budget");
    // The three commands on the files used lately.
    assert!(NAMED.get() < 100, "{} names were asked for", NAMED.get());
}

#[test]
fn many_values_wait_for_a_search() {
    let mut app = TestApp::showing(Counter::default());
    open(&mut app, "");
    app.expect_none(Role::ListItem, "Page: 101");
    for letter in ["1", "0", "7"] {
        app.press(letter);
    }
    app.expect(Role::ListItem, "Page: 107");
}

#[test]
fn a_value_of_a_command_that_cannot_run_says_why_and_does_nothing() {
    let mut app = TestApp::showing(Counter::default());
    open(&mut app, "burn budget");
    let burn = app.find(Role::ListItem, "Burn: Budget");
    assert_eq!(burn.description(), "It is wet.");
    app.press("Enter");
    assert!(RAN.take().is_empty());
}

#[test]
fn a_query_that_gives_nothing_or_may_not_be_read_lists_nothing() {
    for words in ["join", "forget", "visit", "move"] {
        let mut app = TestApp::showing(Counter::default());
        open(&mut app, words);
        app.expect(Role::Dialog, "Command Palette");
        app.press("Enter");
        assert!(RAN.take().is_empty(), "{words} is not offered");
    }
}

#[test]
fn choices_that_come_later_show_when_they_come_and_hold_nothing_up() {
    let gate = Arc::new(Notify::new());
    let mut app = TestApp::showing(Counter { gate: Arc::clone(&gate) });
    open(&mut app, "sync");
    app.expect_none(Role::ListItem, "Sync: 7");
    gate.notify_one();
    app.settle();
    app.expect(Role::ListItem, "Sync: 7");
    app.press("Enter");
    assert_eq!(RAN.take(), [(Desk::Sync(7), Origin::Person)]);
}

#[test]
fn a_query_that_never_answers_ends_with_the_palette() {
    let gate = Arc::new(Notify::new());
    let mut app = TestApp::showing(Counter { gate: Arc::clone(&gate) });
    let idle = Arc::strong_count(&gate);
    open(&mut app, "sync");
    assert_eq!(Arc::strong_count(&gate), idle + 1, "the query waits");
    app.press("Escape");
    app.settle();
    // The query is called off at once, and the pool's thread lets go of it.
    let deadline = Instant::now() + Duration::from_secs(30);
    while Arc::strong_count(&gate) > idle {
        assert!(Instant::now() < deadline, "the query still waits");
        thread::yield_now();
    }
}
