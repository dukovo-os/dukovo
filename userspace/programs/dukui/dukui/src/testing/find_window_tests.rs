// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that says which program is in the way and shows it.

use std::collections::BTreeMap;
use std::time::Duration;

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{
    Attributes, Commands, Component, Cx, Subscriptions, Text, button, col, every, subscriptions,
    text,
};

/// The process of a shell in a terminal, with more than 32 bits, and one
/// that shows no window.
const SHELL: u64 = 0x1_0000_0029;
const DAEMON: u64 = 7;

/// What is said of a drive that cannot be taken out.
#[derive(Default)]
struct InUse {
    /// By the process, since answers come in any order.
    has: BTreeMap<u64, bool>,
}

#[derive(Clone, Debug, PartialEq)]
enum InUseCommand {
    Ask,
    Found(u64, bool),
    Show(u64),
    Late,
}

impl Commands for InUseCommand {
    fn id(&self) -> &'static str {
        match self {
            InUseCommand::Ask => "in-use.ask",
            InUseCommand::Found(..) => "in-use.found",
            InUseCommand::Show(_) => "in-use.show",
            InUseCommand::Late => "in-use.late",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            InUseCommand::Ask => Some(Text::verbatim("Ask")),
            InUseCommand::Show(SHELL) => Some(Text::verbatim("Show the shell")),
            InUseCommand::Show(_) => Some(Text::verbatim("Show the daemon")),
            InUseCommand::Found(..) | InUseCommand::Late => None,
        }
    }
}

impl Component for InUse {
    type Command = InUseCommand;

    fn view(&self) -> Element<InUseCommand> {
        col![
            text(format!("Has {:?}", self.has)),
            button(InUseCommand::Ask),
            button(InUseCommand::Show(SHELL)),
            button(InUseCommand::Show(DAEMON)),
        ]
        .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<InUseCommand> {
        subscriptions![every(Duration::from_mins(1), |_| InUseCommand::Late)]
    }

    fn run(&mut self, command: InUseCommand, cx: &mut Cx<InUse>) {
        match command {
            InUseCommand::Ask => {
                for process in [SHELL, DAEMON] {
                    cx.find_window_of(process, move |has| InUseCommand::Found(process, has));
                }
            }
            InUseCommand::Found(process, has) => {
                self.has.insert(process, has);
            }
            InUseCommand::Show(process) => cx.show_window_of(process),
            InUseCommand::Late => cx.show_window_of(SHELL),
        }
    }
}

#[test]
fn an_app_is_told_which_process_has_a_window_and_shows_the_person_that() {
    let mut app = TestApp::showing(InUse::default());
    app.click(Role::Button, "Ask");
    app.settle();
    app.expect(Role::Label, &format!("Has {{{DAEMON}: false, {SHELL}: false}}"));
    app.give_windows_to([SHELL]);
    app.click(Role::Button, "Ask");
    app.settle();
    app.expect(Role::Label, &format!("Has {{{DAEMON}: false, {SHELL}: true}}"));
    app.click(Role::Button, "Show the daemon");
    app.click(Role::Button, "Show the shell");
    assert_eq!(app.windows_shown(), [SHELL]);
}

#[test]
fn a_timer_shows_no_window_of_another_program() {
    let mut app = TestApp::showing(InUse::default());
    app.give_windows_to([SHELL]);
    app.advance(Duration::from_mins(3));
    assert!(app.windows_shown().is_empty());
}
