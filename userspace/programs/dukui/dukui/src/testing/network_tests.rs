// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app hears of the machine's network, and sending what waited for
//! one.

use super::{TestApp, TestNetwork};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{
    Attributes, Commands, Component, Cx, Subscriptions, SystemEvent, Text, button, col,
    subscriptions, system, text,
};

#[derive(Clone, Debug, PartialEq)]
enum LetterCommand {
    Write,
    Heard(SystemEvent),
}

impl Commands for LetterCommand {
    fn id(&self) -> &'static str {
        match self {
            LetterCommand::Write => "letter.write",
            LetterCommand::Heard(_) => "letter.heard",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        matches!(self, LetterCommand::Write).then(|| Text::verbatim("Write"))
    }
}

/// Keeps each letter until the network takes it.
#[derive(Default)]
struct Letters {
    waiting: u32,
    sent: u32,
    changes: u32,
}

impl Letters {
    fn send(&mut self) {
        if system::network().online() {
            self.sent += std::mem::take(&mut self.waiting);
        }
    }
}

impl Component for Letters {
    type Command = LetterCommand;

    fn view(&self) -> Element<LetterCommand> {
        let network = system::network();
        col![
            text(format!("{:?}, metered {}", network.connectivity(), network.metered())),
            text(format!("Waiting {}, sent {}", self.waiting, self.sent)),
            text(format!("Changes {}", self.changes)),
            button(LetterCommand::Write),
        ]
        .into_element()
    }

    fn subscriptions(&self) -> Subscriptions<LetterCommand> {
        subscriptions![system::events(LetterCommand::Heard)]
    }

    fn run(&mut self, command: LetterCommand, _cx: &mut Cx<Letters>) {
        match command {
            LetterCommand::Write => {
                self.waiting += 1;
                self.send();
            }
            LetterCommand::Heard(SystemEvent::Network) => {
                self.changes += 1;
                self.send();
            }
            LetterCommand::Heard(_) => {}
        }
    }
}

#[test]
fn a_view_follows_the_network_and_the_same_state_again_is_no_news() {
    let mut app = TestApp::showing(Letters::default());
    app.expect(Role::Label, "Online, metered false");
    app.set_network(TestNetwork::online());
    app.expect(Role::Label, "Changes 0");
    for (network, says) in [
        (TestNetwork::metered(), "Online, metered true"),
        (TestNetwork::captive_portal(), "CaptivePortal, metered false"),
        (TestNetwork::local(), "Local, metered false"),
        (TestNetwork::offline(), "Offline, metered false"),
    ] {
        app.set_network(network);
        app.expect(Role::Label, says);
    }
    app.expect(Role::Label, "Changes 4");
}

#[test]
fn what_was_written_without_a_network_is_sent_as_it_returns() {
    let mut app = TestApp::showing(Letters::default());
    app.set_network(TestNetwork::offline());
    app.click(Role::Button, "Write");
    app.click(Role::Button, "Write");
    app.expect(Role::Label, "Waiting 2, sent 0");
    app.set_network(TestNetwork::captive_portal());
    app.expect(Role::Label, "Waiting 2, sent 0");
    app.set_network(TestNetwork::online());
    app.expect(Role::Label, "Waiting 0, sent 2");
}
