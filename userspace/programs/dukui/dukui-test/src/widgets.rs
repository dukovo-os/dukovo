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
//! Under the button sit two cards. Note drags its text, "Note text", and
//! Shelf takes text. A drop that lands on Shelf says `dropped: Note
//! text`, and the end of the drag tells Note's component, which says
//! `drag done: Move` (or the operation the shelf performed, or `none`
//! when nothing was dropped).
//!
//! Like the apps of `input.rs`, it is run through `App::launch`, so the
//! menu's popup and the dialog's window are the platform's surfaces, which
//! the window server places and, for the dialog, attaches. It reads no
//! socket.

use dukui::prelude::{DataKind, DragData, DropData, DropOperation};
use dukui::{
    App, Attributes, Commands, Component, Cx, Dialog, Element, IntoElement, Text, button, card,
    col, menu, menu_bar, row, task_dialog, text,
};

use crate::input::{Say, printing};

/// What Note's drag carries.
const NOTE_TEXT: &str = "Note text";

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
    /// Text landed on Shelf.
    Dropped(String),
    /// The drag that began on Note ended: with the operation the shelf
    /// performed, or none.
    DragDone(Option<DropOperation>),
}

impl Commands for WidgetsCommand {
    fn id(&self) -> &'static str {
        match self {
            WidgetsCommand::Stamp => "widgets.stamp",
            WidgetsCommand::Mark => "widgets.mark",
            WidgetsCommand::Delete => "widgets.delete",
            WidgetsCommand::Confirm => "widgets.confirm",
            WidgetsCommand::Cancel => "widgets.cancel",
            WidgetsCommand::Dropped(_) => "widgets.dropped",
            WidgetsCommand::DragDone(_) => "widgets.drag-done",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            WidgetsCommand::Cancel | WidgetsCommand::Dropped(_) | WidgetsCommand::DragDone(_) => {
                Attributes::new().internal()
            }
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            WidgetsCommand::Stamp => "Stamp",
            WidgetsCommand::Mark => "Mark",
            WidgetsCommand::Delete => "Delete the Note",
            WidgetsCommand::Confirm => "Delete",
            WidgetsCommand::Cancel | WidgetsCommand::Dropped(_) | WidgetsCommand::DragDone(_) => {
                return None;
            }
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
        let note = card(text(Text::verbatim("Note")))
            .drag(|_: &Widgets| DragData::text(NOTE_TEXT).on_done(WidgetsCommand::DragDone));
        let shelf = card(text(Text::verbatim("Shelf")))
            .drop(&[DataKind::Text], |data: DropData| {
                WidgetsCommand::Dropped(data.text().unwrap_or_default().to_owned())
            });
        col![bar, button(WidgetsCommand::Mark), row![note, shelf]].dialog(self.dialog())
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
            WidgetsCommand::Dropped(words) => (self.say)(&format!("dropped: {words}")),
            WidgetsCommand::DragDone(Some(operation)) => {
                (self.say)(&format!("drag done: {operation:?}"));
            }
            WidgetsCommand::DragDone(None) => (self.say)("drag done: none"),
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
        app.press("Down");
        app.press("Enter");
        app.expect(Role::Heading, "Delete the note?");
        app.press("Enter");
        app.expect_none(Role::Heading, "Delete the note?");
        assert_eq!(*lines.borrow(), ["ran widgets delete"]);
    }

    #[test]
    fn dragging_note_onto_shelf_says_the_text_dropped_and_the_move_done() {
        let (mut app, lines) = app();
        app.drag((Role::Label, "Note"), (Role::Label, "Shelf"));
        assert_eq!(*lines.borrow(), ["dropped: Note text", "drag done: Move"]);
    }

    #[test]
    fn a_drag_of_note_released_elsewhere_drops_nothing_and_says_none() {
        let (mut app, lines) = app();
        app.drag((Role::Label, "Note"), (Role::Button, "Mark"));
        assert_eq!(*lines.borrow(), ["drag done: none"]);
        assert_eq!(app.drag_outcome(), Some(None));
    }

    #[test]
    fn escape_cancels_the_dialog() {
        let (mut app, lines) = app();
        app.click(Role::MenuItem, "File");
        app.press("Down");
        app.press("Down");
        app.press("Enter");
        app.press("Escape");
        app.expect_none(Role::Heading, "Delete the note?");
        assert_eq!(*lines.borrow(), ["ran widgets cancel"]);
    }
}
