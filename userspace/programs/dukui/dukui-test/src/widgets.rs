// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `widgets` mode: one whole DukUI app whose window the
//! `dukui-widgets` boot test drives with keys and the pointer, and what it
//! says of what they did.
//!
//! The app (`org.dukovo.DukuiWidgets`, window title the same) shows a menu
//! bar with one menu, File, and a button, Mark. File holds Stamp, which
//! says it ran, and Delete, which opens a task dialog attached to the
//! window, "Delete the note?", with the buttons Delete (the default one)
//! and DukUI's own Cancel. Each command says one line on the standard
//! output: `ran widgets stamp`, `ran widgets mark`, `ran widgets delete`
//! and `ran widgets cancel`.
//!
//! Like the apps of `input.rs`, it is run through `App::launch`, so the
//! menu's popup and the dialog's window are the platform's surfaces, which
//! the window server places and, for the dialog, attaches. It reads no
//! socket.

use dukui::{
    App, Attributes, Commands, Component, Cx, Dialog, Element, IntoElement, Text, button, col,
    menu, menu_bar, task_dialog,
};

use crate::input::{Say, printing};

/// The app ID, which is also the window's title.
pub const ID: &str = "org.dukovo.DukuiWidgets";

/// Runs the app until its window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    App::new(ID)
        .window(|| Widgets { asking: false, say: printing() })
        .launch()
        .map_err(|error| error.to_string())
}

/// What the app does.
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetsCommand {
    /// File > Stamp.
    Stamp,
    /// The button.
    Mark,
    /// File > Delete: asks.
    Delete,
    /// The dialog's default button.
    Confirm,
    /// The dialog's Cancel, Escape and close button.
    Cancel,
}

impl Commands for WidgetsCommand {
    fn id(&self) -> &'static str {
        match self {
            WidgetsCommand::Stamp => "widgets.stamp",
            WidgetsCommand::Mark => "widgets.mark",
            WidgetsCommand::Delete => "widgets.delete",
            WidgetsCommand::Confirm => "widgets.confirm",
            WidgetsCommand::Cancel => "widgets.cancel",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            WidgetsCommand::Cancel => Attributes::new().internal(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            WidgetsCommand::Stamp => "Stamp",
            WidgetsCommand::Mark => "Mark",
            WidgetsCommand::Delete => "Delete the Note",
            WidgetsCommand::Confirm => "Delete",
            WidgetsCommand::Cancel => return None,
        }))
    }
}

/// The app's window.
struct Widgets {
    /// Whether the dialog is open.
    asking: bool,
    say: Say,
}

impl Widgets {
    fn dialog(&self) -> Option<Dialog<WidgetsCommand>> {
        self.asking.then(|| {
            task_dialog(Text::verbatim("Delete the note?"))
                .button(WidgetsCommand::Confirm)
                .on_cancel(WidgetsCommand::Cancel)
        })
    }
}

impl Component for Widgets {
    type Command = WidgetsCommand;

    fn view(&self) -> Element<WidgetsCommand> {
        let bar = menu_bar![menu![
            Text::verbatim("File"),
            menu::item(WidgetsCommand::Stamp),
            menu::item(WidgetsCommand::Delete),
        ]];
        col![bar, button(WidgetsCommand::Mark)].dialog(self.dialog())
    }

    fn run(&mut self, command: WidgetsCommand, _cx: &mut Cx<Widgets>) {
        match command {
            WidgetsCommand::Stamp => (self.say)("ran widgets stamp"),
            WidgetsCommand::Mark => (self.say)("ran widgets mark"),
            WidgetsCommand::Delete => self.asking = true,
            WidgetsCommand::Confirm => {
                self.asking = false;
                (self.say)("ran widgets delete");
            }
            WidgetsCommand::Cancel => {
                self.asking = false;
                (self.say)("ran widgets cancel");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::*;

    type Lines = Rc<RefCell<Vec<String>>>;

    fn app() -> (TestApp, Lines) {
        let lines = Lines::default();
        let said = Rc::clone(&lines);
        let say: Say = Rc::new(move |line| said.borrow_mut().push(line.to_owned()));
        (TestApp::showing(Widgets { asking: false, say }), lines)
    }

    #[test]
    fn f10_opens_file_and_enter_runs_the_first_item() {
        let (mut app, lines) = app();
        app.press("F10");
        app.expect(Role::MenuItem, "Delete the Note");
        app.press("Enter");
        app.expect_none(Role::MenuItem, "Delete the Note");
        assert_eq!(*lines.borrow(), ["ran widgets stamp"]);
    }

    #[test]
    fn a_press_on_file_opens_it_and_escape_closes_it() {
        let (mut app, lines) = app();
        app.click(Role::MenuItem, "File");
        app.expect(Role::MenuItem, "Stamp");
        app.press("Escape");
        app.expect_none(Role::MenuItem, "Stamp");
        assert!(lines.borrow().is_empty());
    }

    #[test]
    fn delete_asks_and_enter_answers_with_the_default_button() {
        let (mut app, lines) = app();
        app.click(Role::MenuItem, "File");
        app.press("Down");
        app.press("Enter");
        app.expect(Role::Heading, "Delete the note?");
        app.press("Enter");
        app.expect_none(Role::Heading, "Delete the note?");
        assert_eq!(*lines.borrow(), ["ran widgets delete"]);
    }

    #[test]
    fn escape_cancels_the_dialog() {
        let (mut app, lines) = app();
        app.click(Role::MenuItem, "File");
        app.press("Down");
        app.press("Enter");
        app.press("Escape");
        app.expect_none(Role::Heading, "Delete the note?");
        assert_eq!(*lines.borrow(), ["ran widgets cancel"]);
    }
}
