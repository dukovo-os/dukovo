// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The question a `confirm` command asks (section 20.3): one at a time, in
//! the order asked, and a yes sends the command to the control it came
//! from, which a menu item's command reaches too.

use std::cell::RefCell;

use crate::access::Role;
use crate::testing::TestApp;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Text, button, col, menu, menu_bar,
};

thread_local! {
    /// The commands that ran, in order.
    static RAN: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<&'static str> {
    RAN.with_borrow(Clone::clone)
}

#[derive(Clone, Debug, PartialEq)]
enum Ask {
    Erase,
    Wipe,
}

impl Commands for Ask {
    fn id(&self) -> &'static str {
        match self {
            Ask::Erase => "ask.erase",
            Ask::Wipe => "ask.wipe",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Ask::Erase => Attributes::new().confirm(),
            Ask::Wipe => Attributes::new().confirm().global_shortcut("Ctrl+Alt+W"),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Ask::Erase => Text::message_in(
                "test-ask-erase",
                "test-ask-erase = Erase\n    .confirm = Erase the disk?\n",
            ),
            Ask::Wipe => Text::message_in(
                "test-ask-wipe",
                "test-ask-wipe = Wipe\n    .confirm = Wipe the disk?\n",
            ),
        })
    }
}

struct Asker;

impl Component for Asker {
    type Command = Ask;

    fn start(&self, cx: &mut Cx<Asker>) {
        cx.global_shortcut(Ask::Wipe);
    }

    fn view(&self) -> Element<Ask> {
        col![
            menu_bar![crate::menu![Text::verbatim("Disk"), menu::item(Ask::Wipe),]],
            button(Ask::Erase),
        ]
        .into_element()
    }

    fn run(&mut self, command: Ask, _cx: &mut Cx<Asker>) {
        RAN.with_borrow_mut(|ran| ran.push(command.id()));
    }
}

fn app() -> TestApp {
    RAN.with_borrow_mut(Vec::clear);
    TestApp::showing(Asker)
}

#[test]
fn a_confirm_command_run_from_a_menu_item_asks_and_runs_on_yes() {
    let mut app = app();
    app.click(Role::MenuItem, "Disk");
    app.click(Role::MenuItem, "Wipe");
    assert!(ran().is_empty(), "nothing runs before the answer");
    app.find(Role::Heading, "Wipe the disk?");
    app.click(Role::Button, "Cancel");
    assert!(ran().is_empty());
    app.click(Role::MenuItem, "Disk");
    app.click(Role::MenuItem, "Wipe");
    app.click(Role::Button, "Wipe");
    assert_eq!(ran(), ["ask.wipe"]);
}

#[test]
fn a_question_asked_while_another_is_open_waits_for_its_turn() {
    let mut app = app();
    app.click(Role::Button, "Erase");
    app.find(Role::Heading, "Erase the disk?");
    // The question is modal, so only a global shortcut reaches the app
    // while it shows.
    app.press_global("Ctrl+Alt+W");
    app.find(Role::Heading, "Erase the disk?");
    app.click(Role::Button, "Cancel");
    app.find(Role::Heading, "Wipe the disk?");
    assert!(ran().is_empty());
    app.press("Tab");
    app.press("Enter");
    assert_eq!(ran(), ["ask.wipe"], "the first was refused, the second answered yes");
    assert!(app.surfaces().is_empty());
}
