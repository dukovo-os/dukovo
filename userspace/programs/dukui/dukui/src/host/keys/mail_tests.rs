// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Section 9.8's worked example as a dispatch test: Mail's main window
//! with three messages selected and the focus on the row of one of them.
//! Each bullet of the example is one test, driven by the keys a person
//! presses.
//!
//! The window offers what the section's table lists. The list holds the
//! rows' stars and offers Delete and Archive for the selection; the
//! reading pane offers Delete for the message it shows, and holds its
//! Reply button; the command bar and the menu bar follow in view order.
//! A text field and selectable text arrive with the fields of PR 3b, so
//! the two bullets about the reading pane's text and the search field
//! stand in for them here: the pane's own button takes the focus where
//! its text would, and the search field's bullet waits for the field.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::access::Role;
use crate::command::{Keyed, KeyedMake};
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col, row, text};

thread_local! {
    /// The commands the window ran.
    static RAN: RefCell<Vec<MailCommand>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<MailCommand> {
    RAN.with_borrow_mut(std::mem::take)
}

/// The messages the window's list selects, and the one the pane shows.
const SELECTED: [u8; 3] = [1, 2, 3];
const SHOWN: u8 = 1;

#[derive(Clone, Debug, PartialEq)]
enum MailCommand {
    Delete { messages: Vec<u8> },
    Archive { messages: Vec<u8> },
    Reply { message: u8 },
    NewMessage,
    SetStarred { message: u8 },
}

impl Commands for MailCommand {
    fn id(&self) -> &'static str {
        match self {
            MailCommand::Delete { .. } => "mail.delete",
            MailCommand::Archive { .. } => "mail.archive",
            MailCommand::Reply { .. } => "mail.reply",
            MailCommand::NewMessage => "mail.new-message",
            MailCommand::SetStarred { .. } => "mail.set-starred",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            MailCommand::Delete { .. } => Attributes::new().standard("edit.delete"),
            MailCommand::Reply { .. } => Attributes::new().shortcuts(&["Ctrl+R"]),
            MailCommand::NewMessage => Attributes::new().shortcuts(&["Ctrl+N"]),
            MailCommand::Archive { .. } | MailCommand::SetStarred { .. } => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            MailCommand::Delete { .. } => "Delete",
            MailCommand::Archive { .. } => "Archive",
            MailCommand::Reply { .. } => "Reply",
            MailCommand::NewMessage => "New Message",
            MailCommand::SetStarred { message: 1 } => "Star first",
            MailCommand::SetStarred { message: 2 } => "Star second",
            MailCommand::SetStarred { .. } => "Star third",
        }))
    }

    fn keyed() -> Vec<Keyed<MailCommand>> {
        vec![
            Keyed { keys: &["Ctrl+N"], make: KeyedMake::Whole(MailCommand::NewMessage) },
            // Delete takes the standard command's keys from the keymap.
        ]
    }
}

/// Mail's main window. The message `downloading`, if any, cannot be
/// deleted yet.
#[derive(Default)]
struct Mail {
    downloading: Option<u8>,
}

impl Component for Mail {
    type Command = MailCommand;

    fn view(&self) -> Element<MailCommand> {
        let selection = SELECTED.to_vec();
        let delete = MailCommand::Delete { messages: selection.clone() };
        let archive = MailCommand::Archive { messages: selection };
        let list = col![
            button(MailCommand::SetStarred { message: 1 }),
            button(MailCommand::SetStarred { message: 2 }),
            button(MailCommand::SetStarred { message: 3 }),
        ]
        .offer(delete.clone())
        .offer(archive.clone());
        let pane = col![
            text(Text::verbatim("Plans for Friday")),
            button(MailCommand::Reply { message: SHOWN }),
        ]
        .offer(MailCommand::Delete { messages: vec![SHOWN] });
        let command_bar = row![button(archive), button(MailCommand::NewMessage)];
        let menu_bar = row![button(delete)];
        col![list, pane, command_bar, menu_bar].into_element()
    }

    fn run(&mut self, command: MailCommand, _: &mut Cx<Mail>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }

    fn command_state(&self, command: &MailCommand) -> CommandState {
        match command {
            MailCommand::Delete { messages }
                if self.downloading.is_some_and(|loading| messages.contains(&loading)) =>
            {
                CommandState::unavailable(Text::verbatim("A message is still downloading."))
            }
            _ => CommandState::available(),
        }
    }
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

#[test]
fn delete_goes_to_the_lists_offer_the_nearest_on_the_focus_path() {
    let mut app = TestApp::showing(Mail::default());
    assert_eq!(focused(&mut app).as_deref(), Some("Star first"));
    app.press("Delete");
    assert_eq!(ran(), [MailCommand::Delete { messages: SELECTED.to_vec() }]);
}

#[test]
fn the_menu_bars_delete_is_the_same_command_with_the_same_label() {
    let mut app = TestApp::showing(Mail::default());
    assert!(app.find(Role::Button, "Delete").is_enabled());
    app.click(Role::Button, "Delete");
    assert_eq!(ran(), [MailCommand::Delete { messages: SELECTED.to_vec() }]);
}

#[test]
fn the_menu_bars_delete_shows_the_state_the_list_offer_has() {
    let mut app = TestApp::showing(Mail { downloading: Some(3) });
    assert!(!app.find(Role::Button, "Delete").is_enabled());
}

#[test]
fn reply_with_no_offer_on_the_focus_path_goes_to_the_reading_panes() {
    let mut app = TestApp::showing(Mail::default());
    assert_eq!(focused(&mut app).as_deref(), Some("Star first"));
    app.press("Ctrl+R");
    assert_eq!(ran(), [MailCommand::Reply { message: SHOWN }]);
}

#[test]
fn new_message_takes_no_arguments_so_the_window_takes_it() {
    let mut app = TestApp::showing(Mail::default());
    app.press("Ctrl+N");
    assert_eq!(ran(), [MailCommand::NewMessage]);
}

#[test]
fn when_the_lists_offer_is_unavailable_delete_does_nothing_and_says_why() {
    let mut app = TestApp::showing(Mail { downloading: Some(3) });
    app.press("Delete");
    // The pane's Delete of the first message could run, and does not.
    assert!(ran().is_empty());
    let said = app.announcements();
    assert_eq!(said.last().map(|said| said.text.as_str()), Some("A message is still downloading."));
}

#[test]
fn with_the_focus_in_the_reading_pane_delete_trashes_the_message_it_shows() {
    let mut app = TestApp::showing(Mail::default());
    for _ in 0..3 {
        app.press("Tab");
    }
    assert_eq!(focused(&mut app).as_deref(), Some("Reply"));
    app.press("Delete");
    assert_eq!(ran(), [MailCommand::Delete { messages: vec![SHOWN] }]);
}

#[test]
fn a_client_names_the_command_and_its_messages_and_needs_no_offer() {
    let mut app = TestApp::showing(Mail::default());
    app.run(MailCommand::Delete { messages: vec![2, 3] });
    assert_eq!(ran(), [MailCommand::Delete { messages: vec![2, 3] }]);
}

#[test]
fn a_client_is_held_to_command_state_as_a_key_is() {
    let mut app = TestApp::showing(Mail { downloading: Some(3) });
    let refused = catch_unwind(AssertUnwindSafe(|| {
        app.run(MailCommand::Delete { messages: vec![2, 3] });
    }))
    .expect_err("a command that cannot run is refused");
    let message = refused.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(message.contains("A message is still downloading."), "{message}");
    assert!(ran().is_empty());
}
