// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is dragged from one tab's page, held over another tab and dropped
//! in the page that opens.

use std::time::Duration;

use dukui_platform::{Button, PointerKind};

use super::tests::SettingsPage as Page;
use super::{tab, tabs};
use crate::access::Role;
use crate::command::SetsValue;
use crate::controls::text;
use crate::drag::{DataKind, DragData, DropData};
use crate::testing::{Modifiers, TestApp};
use crate::{Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Text};

#[derive(Clone, Debug, PartialEq)]
enum Mail {
    Show(Page),
    Keep(DropData),
}

impl Commands for Mail {
    fn id(&self) -> &'static str {
        match self {
            Mail::Show(_) => "mail.show",
            Mail::Keep(_) => "mail.keep",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Page"))
    }
}

impl SetsValue<Page> for Mail {
    fn with_value(self, page: Page) -> Mail {
        match self {
            Mail::Show(_) => Mail::Show(page),
            other => panic!("{other:?} has no page"),
        }
    }
}

/// A letter in the inbox, and an archive that takes it. The pages are named
/// after those of the other tests.
struct Letters {
    shown: Page,
    kept: Option<String>,
    locked: bool,
}

impl Letters {
    fn show(locked: bool) -> TestApp {
        let mut app = TestApp::showing(Letters { shown: Page::General, kept: None, locked });
        app.resize(300, 200);
        app
    }

    #[allow(clippy::unused_self, reason = "what a drag carries is a method of the component")]
    fn letter(&self) -> DragData {
        DragData::text("a letter")
    }
}

impl Component for Letters {
    type Command = Mail;

    fn view(&self) -> Element<Mail> {
        let inbox = || text(Text::verbatim("Letter")).drag(Letters::letter);
        let archive = || {
            text(Text::from(self.kept.clone().unwrap_or_else(|| "Nothing yet".to_owned())))
                .drop(&[DataKind::Text], Mail::Keep)
        };
        tabs(
            &self.shown,
            Mail::Show,
            [
                tab(Text::verbatim("Inbox"), inbox),
                tab(Text::verbatim("Archive"), archive),
                tab(Text::verbatim("Drafts"), || text(Text::verbatim("None")).into_element()),
            ],
        )
    }

    fn run(&mut self, command: Mail, _cx: &mut Cx<Letters>) {
        match command {
            Mail::Show(page) => self.shown = page,
            Mail::Keep(letter) => self.kept = letter.text().map(ToOwned::to_owned),
        }
    }

    fn command_state(&self, command: &Mail) -> CommandState {
        match command {
            Mail::Show(_) if self.locked => {
                CommandState::unavailable(Text::verbatim("The mail is locked"))
            }
            _ => CommandState::available(),
        }
    }
}

fn button(app: &mut TestApp, pressed: bool, at: (f64, f64)) {
    app.pointer(PointerKind::Button { button: Button::Primary, pressed }, at, Modifiers::NONE);
    app.settle();
}

fn move_to(app: &mut TestApp, at: (f64, f64)) {
    app.pointer(PointerKind::Move, at, Modifiers::NONE);
    app.settle();
}

/// Takes the letter and holds it over the archive's tab.
fn hold_over_archive(app: &mut TestApp) {
    let letter = app.middle_of(Role::Label, "Letter");
    let archive = app.middle_of(Role::Tab, "Archive");
    move_to(app, letter);
    button(app, true, letter);
    move_to(app, (letter.0 + 12.0, letter.1 + 12.0));
    move_to(app, archive);
}

#[test]
fn a_drag_that_rests_on_a_tab_opens_its_page_and_is_dropped_there() {
    let mut app = Letters::show(false);
    hold_over_archive(&mut app);
    app.advance(Duration::from_millis(550));
    assert!(app.find(Role::Tab, "Inbox").is_selected(), "550 ms is not a rest");
    app.advance(Duration::from_millis(150));
    assert!(app.find(Role::Tab, "Archive").is_selected());
    let page = app.middle_of(Role::Label, "Nothing yet");
    move_to(&mut app, page);
    button(&mut app, false, page);
    app.expect(Role::Label, "a letter");
}

#[test]
fn a_drag_opens_no_tab_that_cannot_be_picked() {
    let mut app = Letters::show(true);
    hold_over_archive(&mut app);
    app.advance(Duration::from_millis(400));
    assert_eq!(app.drag_ring(), None, "nothing fills for a tab that stays shut");
    app.advance(Duration::from_millis(700));
    assert!(app.find(Role::Tab, "Inbox").is_selected());
}
