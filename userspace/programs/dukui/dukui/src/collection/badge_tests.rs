// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `.badge(count)` and `.badge_label(text)` on the element a row method
//! returns: what the screen reader reads of the row, and what typing to
//! find and a test find it by (section 13.1). A row is named by its first
//! text, or `.row_name`, and described by the rest of what it shows, which
//! the badge's words end.

use super::list;
use crate::access::Role;
use crate::controls::button;
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Attributes, Commands, Component, Cx, Text, icon, row, text};

#[derive(Clone, Debug, PartialEq)]
enum Mail {
    Archive,
}

impl Commands for Mail {
    fn id(&self) -> &'static str {
        "mail.archive"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Archive"))
    }
}

/// A mail window's folders: each with a count, and a word for what the
/// count counts when it is not unread messages.
struct Folders {
    folders: Vec<(&'static str, u32, Option<&'static str>)>,
}

impl Folders {
    fn names(&self) -> Vec<&'static str> {
        self.folders.iter().map(|(name, ..)| *name).collect()
    }

    fn row(&self, name: &&'static str) -> Element<Mail> {
        let (_, count, label) =
            self.folders.iter().find(|(held, ..)| held == name).copied().unwrap();
        let row = row![text(name.to_string())].badge(count);
        match label {
            Some(label) => row.badge_label(Text::verbatim(label)),
            None => row,
        }
    }
}

impl Component for Folders {
    type Command = Mail;

    fn view(&self) -> Element<Mail> {
        list(Folders::names, Folders::row).accessible_name(Text::verbatim("Folders")).id("folders")
    }

    fn run(&mut self, _command: Mail, _cx: &mut Cx<Folders>) {}
}

fn showing() -> TestApp {
    let mut app = TestApp::showing(Folders {
        folders: vec![
            ("Inbox", 3, None),
            ("Drafts", 0, None),
            ("Outbox", 2, Some("2 waiting")),
            ("Archive", 12_345, None),
        ],
    });
    app.resize(300, 200);
    app
}

#[test]
fn a_row_with_a_count_reads_it_after_its_name_as_unread_and_keeps_its_name() {
    let mut app = showing();
    assert_eq!(app.find(Role::ListItem, "Inbox").description(), "3 unread");
    assert_eq!(app.find(Role::ListItem, "Archive").description(), "12,345 unread");
}

#[test]
fn a_count_of_zero_reads_nothing() {
    let mut app = showing();
    assert_eq!(app.find(Role::ListItem, "Drafts").description(), "");
}

#[test]
fn a_badge_label_is_read_in_place_of_unread() {
    let mut app = showing();
    assert_eq!(app.find(Role::ListItem, "Outbox").description(), "2 waiting");
}

/// A mailbox of one message, whose row shows a pin, the sender, the
/// subject, a button and a count, and is named by its subject where
/// `by_subject` says.
struct Messages {
    by_subject: bool,
}

impl Component for Messages {
    type Command = Mail;

    fn view(&self) -> Element<Mail> {
        let message = |_: &Messages, _: &u32| {
            let pin = icon("pin", Text::verbatim("Pinned"));
            let (sender, subject) = (Text::verbatim("Ada"), Text::verbatim("Lunch on Friday"));
            row![pin, text(sender), text(subject), button(Mail::Archive)].badge(2)
        };
        let messages = list(|_: &Messages| vec![1_u32], message);
        let messages = if self.by_subject {
            messages.row_name(|_: &Messages, _: &u32| Text::verbatim("Lunch on Friday"))
        } else {
            messages
        };
        messages.accessible_name(Text::verbatim("Messages")).into_element()
    }

    fn run(&mut self, _command: Mail, _cx: &mut Cx<Messages>) {}
}

#[test]
fn a_row_is_named_by_its_first_text_and_described_by_the_rest_of_what_it_shows() {
    let mut app = TestApp::showing(Messages { by_subject: false });
    app.resize(400, 200);
    let row = app.find(Role::ListItem, "Ada");
    assert_eq!(row.description(), "Pinned, Lunch on Friday, 2 unread");
}

#[test]
fn a_row_named_by_row_name_is_described_by_every_other_text_and_icon_it_shows() {
    let mut app = TestApp::showing(Messages { by_subject: true });
    app.resize(400, 200);
    let row = app.find(Role::ListItem, "Lunch on Friday");
    assert_eq!(row.description(), "Pinned, Ada, 2 unread");
}
