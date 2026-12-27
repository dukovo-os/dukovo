// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A test app's languages: views are built again in the person's language
//! when it changes, numbers follow the formats the person chose, a clock
//! follows the person's hours, and a button's badge count is written in the
//! language's digits.

use super::TestApp;
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::time::{Date, Time};
use crate::{Attributes, Commands, Component, Cx, Text, button, col, format, system, text};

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

/// Shows a time, a date and the first day of a week.
struct Clock;

impl Component for Clock {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        let day = Date::new(2026, 12, 9).expect("a day of the calendar");
        let week = day.start_of_week(system::time_settings().first_day());
        col![
            text(format::time(Time::new(21, 41))),
            text(format::date(day, format::DateStyle::Short)),
            text(std::format!("Week from {week}")),
        ]
        .into_element()
    }

    fn run(&mut self, Command::Inbox: Command, _cx: &mut Cx<Clock>) {}
}

#[test]
fn a_clock_is_drawn_again_when_the_window_server_tells_of_other_formats() {
    let mut app = TestApp::showing(Clock);
    app.expect(Role::Label, "21:41");
    app.expect(Role::Label, "12/9/26");
    app.expect(Role::Label, "Week from 2026-12-06");
    app.set_languages(&["en-US"], "en-US-u-hc-h12-fw-mon");
    app.expect(Role::Label, "9:41\u{202f}PM");
    app.expect(Role::Label, "Week from 2026-12-07");
    app.set_languages(&["de-DE"], "");
    app.expect(Role::Label, "Week from 2026-12-07");
    app.set_languages(&["en-US"], "en-US-u-hc-h23-fw-sun-x-ymd");
    app.expect(Role::Label, "21:41");
    app.expect(Role::Label, "2026-12-09");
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

/// Shows what stands before the parts of a number that is typed.
struct Point;

impl Component for Point {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        col![text(std::format!("Point {}", format::decimal_point())), text(format::number(2.5)),]
            .into_element()
    }

    fn run(&mut self, Command::Inbox: Command, _cx: &mut Cx<Point>) {}
}

#[test]
fn the_decimal_point_is_the_one_numbers_are_written_with() {
    let mut app = TestApp::showing(Point);
    app.expect(Role::Label, "Point .");
    app.set_languages(&["de-DE"], "");
    app.expect(Role::Label, "Point ,");
    app.expect(Role::Label, "2,5");
    // The formats the person chose win over their language's.
    app.set_languages(&["en-US"], "de-DE");
    app.expect(Role::Label, "2,5");
    app.expect(Role::Label, "Point ,");
    app.set_languages(&["de-DE"], "en-US");
    app.expect(Role::Label, "2.5");
    app.expect(Role::Label, "Point .");
}

/// Writes a number down with each press, as an app does the name of a new
/// folder.
#[derive(Default)]
struct Writer {
    written: String,
}

impl Component for Writer {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        col![text(Text::data(&self.written)), button(Command::Inbox)].into_element()
    }

    fn run(&mut self, Command::Inbox: Command, cx: &mut Cx<Writer>) {
        self.written = cx.words(&format::number(1234));
    }
}

#[test]
fn what_an_app_writes_down_is_in_the_person_s_language() {
    let mut app = TestApp::showing(Writer::default());
    app.click(Role::Button, "Inbox");
    app.expect(Role::Label, "1,234");
    app.set_languages(&["de-DE"], "");
    app.click(Role::Button, "Inbox");
    app.expect(Role::Label, "1.234");
}
