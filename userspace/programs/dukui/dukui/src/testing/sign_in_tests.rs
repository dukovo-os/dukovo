// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.authenticate` in a running app (section 22.9): the person's answer,
//! and the chains that get none.

use std::cell::RefCell;

use super::{DialogKind, TestApp, run, run_as};
use crate::access::Role;
use crate::command::uses;
use crate::element::Element;
use crate::{App, Attributes, Commands, Component, Cx, Origin, Text, Url, button, col};

thread_local! {
    /// The answers the component got, in order.
    static GOT: RefCell<Vec<Result<String, Text>>> = const { RefCell::new(Vec::new()) };
}

fn got() -> Vec<Result<String, Text>> {
    GOT.with_borrow_mut(std::mem::take)
}

const CALLBACK: &str = "org.example.course:/signed-in";

#[derive(Clone, Debug, PartialEq)]
enum AccountCommand {
    SignIn { private: bool },
    SignedIn(Result<String, Text>),
}

impl Commands for AccountCommand {
    fn id(&self) -> &'static str {
        match self {
            AccountCommand::SignIn { .. } => "account.sign-in",
            AccountCommand::SignedIn(_) => "account.signed-in",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            AccountCommand::SignIn { .. } => Attributes::new().uses(&[uses::NETWORK_OUTBOUND]),
            AccountCommand::SignedIn(_) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::data(match self {
            AccountCommand::SignIn { private: false } => "Sign In",
            AccountCommand::SignIn { private: true } => "Sign In Privately",
            AccountCommand::SignedIn(_) => "Signed In",
        }))
    }
}

struct Account;

impl Component for Account {
    type Command = AccountCommand;

    fn view(&self) -> Element<AccountCommand> {
        col![
            button(AccountCommand::SignIn { private: false }),
            button(AccountCommand::SignIn { private: true }),
        ]
    }

    fn run(&mut self, command: AccountCommand, cx: &mut Cx<Account>) {
        match command {
            AccountCommand::SignIn { private } => {
                let url = Url::parse("https://id.example.org/authorize").expect("an address");
                let asked = cx.authenticate(url, CALLBACK, AccountCommand::SignedIn);
                if private {
                    asked.private();
                }
            }
            AccountCommand::SignedIn(answer) => GOT.with_borrow_mut(|got| got.push(answer)),
        }
    }
}

fn app() -> TestApp {
    got();
    TestApp::new(App::new("org.dukovo.test").window(|| Account))
}

#[test]
fn the_person_s_answer_reaches_the_command() {
    let mut app = app();
    app.click(Role::Button, "Sign In");
    assert_eq!(app.open_dialog(), Some(DialogKind::SignIn));
    let pending = app.pending_authentication().expect("a sign-in waits");
    assert_eq!(pending.url().to_string(), "https://id.example.org/authorize");
    assert_eq!(pending.callback(), CALLBACK);
    assert!(!pending.is_private());
    app.answer_authenticate(Ok("org.example.course:/signed-in?code=4"));
    assert_eq!(got(), [Ok("org.example.course:/signed-in?code=4".to_owned())]);
    assert_eq!(app.open_dialog(), None);
    assert_eq!(app.last_chain().map(|chain| chain.origin.clone()), Some(Origin::Person));
}

#[test]
fn a_sign_in_the_app_asked_for_by_itself_is_answered_in_its_chain() {
    let mut app = app();
    app.send_as(AccountCommand::SignIn { private: false }, Origin::App);
    app.answer_authenticate(Err(Text::data("No browser")));
    assert_eq!(got(), [Err(Text::data("No browser"))]);
    let chain = app.last_chain().expect("the app's chain");
    assert_eq!((chain.origin, chain.first), (Origin::App, "account.sign-in"));
}

#[test]
fn a_canceled_sign_in_is_told_why() {
    let mut app = app();
    app.click(Role::Button, "Sign In Privately");
    assert!(app.pending_authentication().expect("a sign-in waits").is_private());
    app.answer_authenticate(Err(Text::data("Closed")));
    assert_eq!(got(), [Err(Text::data("Closed"))]);
}

#[test]
fn a_second_sign_in_is_refused_while_one_waits() {
    let mut app = app();
    app.click(Role::Button, "Sign In");
    app.click(Role::Button, "Sign In");
    assert_eq!(got(), [Err(Text::message("dukui-sign-in-busy"))]);
}

#[test]
fn the_effects_of_one_command_have_the_sign_in_it_asked_for() {
    let sign_in = AccountCommand::SignIn { private: false };
    assert_eq!(run(&mut Account, sign_in.clone()).permissions(), [uses::NETWORK_OUTBOUND]);
    let client = run_as(Origin::client("Terminal"), &mut Account, sign_in);
    assert!(client.permissions().is_empty(), "none opens, so it sends nothing");
}

#[test]
fn a_client_s_chain_opens_no_sign_in() {
    let mut app = app();
    app.send_as(AccountCommand::SignIn { private: false }, Origin::client("Terminal"));
    app.settle();
    assert!(app.pending_authentication().is_none());
    assert_eq!(got(), [Err(Text::message("dukui-sign-in-canceled"))]);
    let chain = app.last_chain().expect("the client's chain");
    assert_eq!(chain.canceled_dialogs, [DialogKind::SignIn]);
}
