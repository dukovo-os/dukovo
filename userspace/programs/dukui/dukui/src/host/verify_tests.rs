// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.verify_person` asks the window server for the person's own command
//! alone, and sends what came of it.

use std::cell::RefCell;
use std::time::Duration;

use self::Vault::{Open, Reveal, Said};
use crate::access::Role;
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Origin, Text, Verified,
    VerifyRequest, button, col,
};

thread_local! {
    static SAID: RefCell<Vec<Verified>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Vault {
    Reveal,
    Open,
    Said(Verified),
}

impl Commands for Vault {
    fn id(&self) -> &'static str {
        match self {
            Reveal => "vault.reveal",
            Open => "vault.open",
            Said(_) => "vault.said",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Reveal"))
    }
}

struct Safe {
    within: Duration,
}

impl Component for Safe {
    type Command = Vault;

    fn view(&self) -> Element<Vault> {
        col![button(Reveal)].into_element()
    }

    fn run(&mut self, command: Vault, cx: &mut Cx<Safe>) {
        match command {
            Reveal | Open => {
                let reason = Text::verbatim("Show the password\nof the bank");
                cx.verify_person(VerifyRequest::new(reason).within(self.within), Said);
            }
            Said(said) => SAID.with_borrow_mut(|all| all.push(said)),
        }
    }
}

fn app(within: Duration) -> TestApp {
    TestApp::showing(Safe { within })
}

fn asked(app: &mut TestApp) -> Vec<(String, u32)> {
    app.verifications()
}

#[test]
fn the_prompt_gets_one_line_and_at_most_five_minutes_and_the_app_gets_the_answer() {
    let mut app = app(Duration::from_hours(1));
    app.click(Role::Button, "Reveal");
    assert_eq!(asked(&mut app), [("Show the password of the bank".to_owned(), 300_000)]);
    assert_eq!(SAID.take(), []);
    app.answer_verify(Verified::Yes);
    assert_eq!(SAID.take(), [Verified::Yes]);
    app.click(Role::Button, "Reveal");
    app.answer_verify(Verified::Canceled);
    assert_eq!(SAID.take(), [Verified::Canceled]);
}

#[test]
fn a_command_that_is_not_the_persons_is_canceled_and_shows_no_prompt() {
    for origin in [Origin::App, Origin::client("Terminal")] {
        let mut app = app(Duration::ZERO);
        app.send_as(Open, origin.clone());
        assert_eq!(asked(&mut app), [], "{origin:?}");
        assert_eq!(SAID.take(), [Verified::Canceled], "{origin:?}");
    }
}

#[test]
fn a_request_that_the_window_server_ended_before_answering_is_canceled_and_frees_its_place() {
    let mut app = app(Duration::ZERO);
    for _ in 0..10 {
        app.click(Role::Button, "Reveal");
        app.end_window_server();
        app.start_window_server();
        assert_eq!(SAID.take(), [Verified::Canceled]);
    }
    app.click(Role::Button, "Reveal");
    assert_eq!(asked(&mut app).len(), 1, "a place is free");
}

#[test]
fn the_reason_a_test_gives_for_nobody_to_ask_reaches_the_app() {
    let mut app = app(Duration::ZERO);
    app.click(Role::Button, "Reveal");
    let why = Text::verbatim("The reader is broken.");
    app.answer_verify(Verified::Unavailable(why.clone()));
    assert_eq!(SAID.take(), [Verified::Unavailable(why)]);
}
