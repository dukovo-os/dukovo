// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Undo and Redo in a command bar, and a button that runs a standard
//! command where `cx.focus` put the keyboard.

use super::command_tests::Cmd;
use crate::access::Role;
use crate::menu::item;
use crate::testing::TestApp;
use crate::{
    Component, Cx, Edit, Element, IntoElement, Standard, Text, TextDocument, button, code_editor,
    col, command_bar,
};

/// A pin that can be put in and taken out, under a bar that takes it back.
struct Board {
    pinned: bool,
}

impl Component for Board {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        let bar = command_bar![item(Standard::Undo), item(Standard::Redo)];
        col![bar, crate::toggle(self.pinned, Cmd::Pin)].into_element()
    }

    fn run(&mut self, command: Cmd, cx: &mut Cx<Board>) {
        if let Cmd::Pin(pinned) = command {
            cx.undo(Cmd::Pin(std::mem::replace(&mut self.pinned, pinned)));
        }
    }
}

#[test]
fn undo_and_redo_in_a_bar_run_while_there_is_a_step() {
    let mut app = TestApp::showing(Board { pinned: false });
    let undo = app.find(Role::Button, "Undo");
    assert_eq!((undo.is_enabled(), undo.reason()), (false, "There is nothing to undo.".into()));
    app.click(Role::CheckBox, "Pin");
    assert!(app.find(Role::Button, "Undo").is_enabled());
    assert!(!app.find(Role::Button, "Redo").is_enabled());
    app.click(Role::Button, "Undo");
    assert!(!app.find(Role::CheckBox, "Pin").is_checked());
    assert!(!app.find(Role::Button, "Undo").is_enabled());
    app.click(Role::Button, "Redo");
    assert!(app.find(Role::CheckBox, "Pin").is_checked());
}

/// A text with a button that finds in it.
struct Page(TextDocument);

#[derive(Clone, Debug, PartialEq)]
enum PageCommand {
    Edit(Edit),
    Find,
}

impl crate::Commands for PageCommand {
    fn id(&self) -> &'static str {
        match self {
            PageCommand::Edit(_) => "page.edit",
            PageCommand::Find => "page.find",
        }
    }

    fn attributes(&self) -> crate::Attributes {
        crate::Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Find a word"))
    }
}

impl crate::SetsValue<Edit> for PageCommand {
    fn with_value(self, value: Edit) -> PageCommand {
        PageCommand::Edit(value)
    }
}

impl Component for Page {
    type Command = PageCommand;

    fn view(&self) -> Element<PageCommand> {
        let text = code_editor(&self.0, PageCommand::Edit).accessible_name(Text::verbatim("Page"));
        col![button(PageCommand::Find), text.id("text")].into_element()
    }

    fn run(&mut self, command: PageCommand, cx: &mut Cx<Page>) {
        if command == PageCommand::Find {
            cx.focus("text");
            cx.run_standard(Standard::Find);
        }
    }
}

#[test]
fn a_standard_command_runs_where_the_app_put_the_keyboard() {
    let mut app = TestApp::showing(Page(TextDocument::from("one two\n")));
    app.click(Role::Button, "Find a word");
    app.type_text("two");
    app.expect(Role::Label, "1 of 1");
}
