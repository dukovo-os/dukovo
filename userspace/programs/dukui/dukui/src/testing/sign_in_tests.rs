// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `cx.authenticate` in a running app (section 22.9): the person's answer,
//! and the chains that get none.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use dukui_platform::Event;
use file_work::apps::{Ask, Refused};
use file_work::sign_in::SignIn;

use super::{DialogKind, TestApp, run, run_as};
use crate::access::Role;
use crate::command::uses;
use crate::element::Element;
use crate::file::service::stand_in::StandIn;
use crate::{App, Attributes, Commands, Component, Cx, Origin, Secret, Text, Url, button, col};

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
    SignedIn(Result<Secret, Text>),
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
            AccountCommand::SignedIn(answer) => {
                let answer = answer.map(|address| address.expose_secret().to_owned());
                GOT.with_borrow_mut(|got| got.push(answer));
            }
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

/// The app, whose sign-ins `docd` has opened.
fn app_of(docd: &StandIn) -> TestApp {
    let mut app = app();
    app.start();
    app.engine_mut().host.runtime_mut().hand_over_by(Some(docd.service.clone()));
    app
}

/// Runs `app` until `done`, as docd answers on a thread of its own.
fn until(app: &mut TestApp, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "docd answers");
        std::thread::sleep(Duration::from_millis(1));
        app.settle();
    }
}

/// What the app is answered next.
fn answered(app: &mut TestApp) -> Result<String, Text> {
    until(app, || GOT.with_borrow(|got| !got.is_empty()));
    got().remove(0)
}

#[test]
fn the_systems_window_opens_over_the_apps_and_its_answer_is_the_apps() {
    let docd = StandIn::new(true);
    let mut app = app_of(&docd);
    app.click(Role::Button, "Sign In Privately");
    app.settle();
    until(&mut app, || !docd.asked().is_empty());
    let expected = SignIn {
        address: "https://id.example.org/authorize".into(),
        callback: CALLBACK.into(),
        private: true,
        window: format!("{:?}", app.engine().window()),
    };
    assert_eq!(docd.asked(), [Ask::SignIn(expected)]);
    docd.choose(Ok(vec!["?code=4".into()]));
    assert_eq!(answered(&mut app), Ok(format!("{CALLBACK}?code=4")));

    app.click(Role::Button, "Sign In");
    docd.choose(Ok(Vec::new()));
    assert_eq!(answered(&mut app), Err(Text::message("dukui-sign-in-canceled")));
    for (why, message) in [
        (Refused::NoDesktop, "dukui-sign-in-no-window"),
        (Refused::NotYours, "dukui-sign-in-no-window"),
        (Refused::Busy, "dukui-sign-in-busy"),
    ] {
        app.click(Role::Button, "Sign In");
        docd.choose(Err(why));
        assert_eq!(answered(&mut app), Err(Text::message(message)));
    }
}

#[test]
fn a_sign_in_closes_with_the_window_that_asked() {
    let docd = StandIn::new(true);
    let mut app = app_of(&docd);
    app.click(Role::Button, "Sign In");
    app.settle();
    until(&mut app, || !docd.asked().is_empty());
    let window = app.engine().window();
    app.engine_mut().host.platform_mut().push(Event::Close(window));
    app.settle();
    until(&mut app, || docd.closed() == 1);
    assert_eq!(got(), []);
}
