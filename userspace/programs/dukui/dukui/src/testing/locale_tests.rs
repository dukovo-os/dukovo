// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test app's languages: views are built again in the person's language
//! when it changes, numbers follow the formats the person chose, and a
//! button's badge count is written in the language's digits.

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::{Attributes, Commands, Component, Cx, Text, button, col, system, text};

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Inbox,
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        "mail.inbox"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Inbox"))
    }
}

/// Shows the locale it is read in and an inbox button with a count.
struct Mail {
    unread: u32,
}

impl Component for Mail {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        col![
            text(format!("Locale {}", system::locale())),
            button(Command::Inbox).badge(self.unread)
        ]
        .into_element()
    }

    fn run(&mut self, Command::Inbox: Command, _cx: &mut Cx<Mail>) {}
}

#[test]
fn a_view_is_built_again_in_the_language_the_person_changes_to() {
    let mut app = TestApp::showing(Mail { unread: 1 });
    app.expect(Role::Label, "Locale en-US");
    app.set_languages(&["de-DE", "en-US"], "");
    app.expect(Role::Label, "Locale de-DE");
}

#[test]
fn the_language_an_app_alone_was_given_is_the_locale_it_reads() {
    let mut app = TestApp::showing(Mail { unread: 1 });
    app.set_languages(&["ja-JP", "de-DE"], "");
    app.expect(Role::Label, "Locale ja-JP");
}

#[test]
fn a_button_s_count_is_written_with_the_digits_of_the_formats_the_person_chose() {
    let mut app = TestApp::showing(Mail { unread: 12 });
    assert_eq!(app.find(Role::Button, "Inbox").description(), "12 unread");
    app.set_languages(&["en-US"], "ar-EG");
    assert_eq!(app.find(Role::Button, "Inbox").description(), "١٢ unread");
}

#[test]
fn a_count_with_thousands_is_grouped_as_the_language_groups_it() {
    let mut app = TestApp::showing(Mail { unread: 1234 });
    app.set_languages(&["de-DE"], "");
    assert_eq!(app.find(Role::Button, "Inbox").description(), "1.234 unread");
}
