// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app asked about a command knows which client it is for, and a test runs
//! a command of a model that a window holds.

use std::cell::RefCell;

use serde_json::json;

use super::{Answer, TestApp};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{
    ActsOn, CommandState, Commands, Component, Cx, Model, ModelCx, NoCommands, Shared, Text,
    button, calling_client, col, text,
};

thread_local! {
    /// Whom the board was asked for, each time it was asked whether its
    /// change can be taken back.
    static ASKED_FOR: RefCell<Vec<Option<String>>> = const { RefCell::new(Vec::new()) };
}

/// What was asked since this was called last.
fn asked_for() -> Vec<Option<String>> {
    ASKED_FOR.take()
}

/// A board whose last change the client of the key `by` made.
struct Board {
    by: String,
}

#[derive(Commands)]
#[commands(component = Board, prefix = "taken-board")]
enum BoardCommand {
    /// Takes the last change back.
    #[command(local)]
    TakeBack,
}

impl Component for Board {
    type Command = BoardCommand;

    fn view(&self) -> Element<BoardCommand> {
        button(BoardCommand::TakeBack).into_element()
    }

    fn command_state(&self, _: &BoardCommand) -> CommandState {
        let client = calling_client();
        ASKED_FOR.with_borrow_mut(|asked| {
            asked.push(client.as_ref().map(|client| client.name().to_owned()));
        });
        match client {
            Some(client) if client.key() != Some(&self.by) => {
                CommandState::unavailable(Text::verbatim("Another client changed this."))
            }
            _ => CommandState::available(),
        }
    }

    fn acts_on(&self, _: &BoardCommand, on: &mut ActsOn) {
        let whose = calling_client().map_or("nobody's".to_owned(), |client| client.name().into());
        on.text(Text::verbatim("Whose"), Text::data(&whose));
    }

    fn run(&mut self, _: BoardCommand, _: &mut Cx<Self>) {
        self.by.clear();
    }
}

#[test]
fn an_app_can_refuse_a_client_what_another_client_did_and_not_the_person() {
    let mut app = TestApp::showing(Board { by: "8a".to_owned() });
    let call = app.mcp_call("taken-board.take-back", json!({}));
    assert!(app.card().is_none(), "nobody is asked about what cannot run");
    assert!(call.result().text().contains("Another client changed this."));
    // The person's own press is held to nothing of the kind.
    asked_for();
    app.click(Role::Button, "Take back");
    let asked = asked_for();
    assert!(!asked.is_empty() && asked.iter().all(Option::is_none), "{asked:?}");
}

#[test]
fn an_app_is_asked_for_the_client_that_calls_until_its_command_has_run() {
    let mut app = TestApp::showing(Board { by: "7f".to_owned() });
    let call = app.mcp_call("taken-board.take-back", json!({}));
    let card = app.card().unwrap();
    assert!(format!("{card:?}").contains("Test"), "{card:?}");
    app.settle();
    asked_for();
    app.answer_card(Answer::Allow);
    app.settle();
    assert!(call.result().is_ok(), "{:?}", call.result());
    // It is asked as the words are made again and as the command runs, for
    // the client, and for nobody once the window is drawn anew.
    let asked = asked_for();
    let test = Some("Test".to_owned());
    assert_eq!(asked[..2], [test.clone(), test], "{asked:?}");
    assert_eq!(asked.last(), Some(&None), "{asked:?}");
}

/// A counter, of which each window has its own.
#[derive(Default)]
struct Counter {
    count: u32,
}

#[derive(Commands)]
#[commands(model = Counter, prefix = "own-counter")]
enum CounterCommand {
    /// Adds to the count.
    #[command(internal)]
    Add {
        /// How much.
        more: u32,
    },
    /// Goes back to nothing.
    Clear,
}

impl Model for Counter {
    type Command = CounterCommand;

    fn command_state(&self, command: &CounterCommand) -> CommandState {
        match command {
            CounterCommand::Clear if self.count == 0 => {
                CommandState::unavailable(Text::verbatim("There is nothing to clear."))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: CounterCommand, _: &mut ModelCx<Self>) {
        match command {
            CounterCommand::Add { more } => self.count += more,
            CounterCommand::Clear => self.count = 0,
        }
    }
}

struct Two {
    left: Shared<Counter>,
    right: Shared<Counter>,
}

impl Component for Two {
    type Command = NoCommands;

    fn view(&self) -> Element<NoCommands> {
        let of =
            |model: &Shared<Counter>| text(Text::data(&format!("Count {}", model.get().count)));
        col![of(&self.left), of(&self.right)].into_element()
    }

    fn run(&mut self, command: NoCommands, _: &mut Cx<Self>) {
        match command {}
    }
}

#[test]
fn a_test_runs_a_command_in_the_one_of_two_models_that_it_names() {
    let (left, right) = (Shared::new(Counter::default()), Shared::new(Counter::default()));
    let mut app = TestApp::showing(Two { left: left.clone(), right: right.clone() });
    app.run_in(&right, CounterCommand::Add { more: 3 });
    assert_eq!((left.get().count, right.get().count), (0, 3));
    app.run_in(&right, CounterCommand::Clear);
    assert_eq!(right.get().count, 0);
}

#[test]
#[should_panic(expected = "own-counter.clear is refused by command_state, so it is not run")]
fn a_command_in_a_model_that_refuses_it_is_not_run() {
    let left = Shared::new(Counter::default());
    let mut app = TestApp::showing(Two { left: left.clone(), right: left.clone() });
    app.run_in(&left, CounterCommand::Clear);
}
