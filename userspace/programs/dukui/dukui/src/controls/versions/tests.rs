// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `diff_editor` in a window, as a person and the screen reader meet it.
//!
//! `Review` is the app the tests share: two versions of a text, dressed as
//! each test says, whose component keeps the ticks.

mod find;
mod golden;
mod keys;
mod looks;
mod notes;
mod speed;
mod ticks;

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use dukui_platform::{Button, PointerKind};

use super::{DiffEditor, PartHeading, PastEnd, diff_editor};
use crate::access::Role;
use crate::testing::{Announcement, Modifiers, TestApp};
use crate::versions::{Side, VersionLines, VersionOptions, Versions};
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, Text, TextDocument,
    button, col,
};

/// The commands of `Review`.
#[derive(Clone, Debug, PartialEq)]
enum Do {
    Take(VersionLines, bool),
    Choose(Side, Range<usize>),
    GoOn(PastEnd),
    /// Discards the part whose old lines begin with this one.
    Discard(usize),
    Reply,
    /// The app shows other versions.
    Show(Versions),
    /// The app shows the same again.
    Again,
    /// No part can be discarded any more.
    KeepAll,
}

impl Commands for Do {
    fn id(&self) -> &'static str {
        match self {
            Do::Take(..) => "review.take",
            Do::Choose(..) => "review.choose",
            Do::GoOn(_) => "review.go-on",
            Do::Discard(_) => "review.discard",
            Do::Reply => "review.reply",
            Do::Show(_) => "review.show",
            Do::Again => "review.again",
            Do::KeepAll => "review.keep-all",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Do::Discard(_) | Do::Reply => Attributes::new(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            Do::Discard(_) => Some(Text::verbatim("Discard…")),
            Do::Reply => Some(Text::verbatim("Reply")),
            _ => None,
        }
    }
}

type Dress = fn(DiffEditor<Do>) -> DiffEditor<Do>;

/// Two versions in a view, and the lines of them that are taken in.
struct Review {
    versions: Versions,
    taken: VersionLines,
    dress: Dress,
    /// Nothing can be done now.
    locked: bool,
    kept: bool,
    /// What the view told the app.
    told: Rc<RefCell<Vec<Do>>>,
}

impl Review {
    fn new(versions: &Versions) -> Review {
        Review {
            versions: versions.clone(),
            taken: VersionLines::new(),
            dress: |view| view,
            locked: false,
            kept: false,
            told: Rc::default(),
        }
    }

    fn dressed(mut self, dress: Dress) -> Review {
        self.dress = dress;
        self
    }

    /// Lines have boxes, and nothing can be done.
    fn locked(mut self) -> Review {
        self.locked = true;
        self
    }

    /// In a window `width` wide, with the keyboard in the view.
    fn shown(self, width: u32) -> (TestApp, Rc<RefCell<Vec<Do>>>) {
        let told = Rc::clone(&self.told);
        let mut app = TestApp::showing(self);
        app.resize(width, 400);
        app.settle();
        (app, told)
    }
}

/// Gives lines boxes, and parts a heading with a command.
fn with_all(view: DiffEditor<Do>) -> DiffEditor<Do> {
    view.headings(|part| {
        let words = format!("part at {}", part.old.start + 1);
        PartHeading::new(Text::data(&words)).command(Do::Discard(part.old.start))
    })
    .on_choose(Do::Choose)
    .past_end(Do::GoOn)
}

impl Component for Review {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        let view = diff_editor(&self.versions).accessible_name(Text::verbatim("Changes")).ticks(
            &self.taken,
            Text::verbatim("taken"),
            Do::Take,
        );
        (self.dress)(view).into_element()
    }

    fn run(&mut self, command: Do, _: &mut Cx<Review>) {
        match &command {
            Do::Take(lines, on) => self.taken.set(lines, *on),
            Do::Show(versions) => self.versions = versions.clone(),
            Do::KeepAll => self.kept = true,
            _ => {}
        }
        self.told.borrow_mut().push(command);
    }

    fn command_state(&self, command: &Do) -> CommandState {
        if self.locked {
            CommandState::unavailable(Text::verbatim("The review is over"))
        } else if self.kept && matches!(command, Do::Discard(_)) {
            CommandState::unavailable(Text::verbatim("All is kept"))
        } else {
            CommandState::available()
        }
    }
}

/// 60 lines, of which line 20 is another in the new version, one came after
/// line 21, and line 50 went.
fn versions() -> Versions {
    let old: Vec<String> = (1..=60).map(|line| format!("line {line}")).collect();
    let mut new = old.clone();
    new[19] = String::from("line twenty");
    new.remove(49);
    new.insert(21, "extra".to_owned());
    compared(&old, &new)
}

fn compared(old: &[String], new: &[String]) -> Versions {
    let whole = |lines: &[String]| lines.join("\n") + "\n";
    of_texts(&whole(old), &whole(new))
}

fn of_texts(old: &str, new: &str) -> Versions {
    Versions::new(&TextDocument::from(old), &TextDocument::from(new), &VersionOptions::new())
}

/// The name that the reader has for a line, as the tests write it.
const WENT: &str = "Line 20, removed, line 20";
const CAME: &str = "Line 20, added, line twenty";
const EXTRA: &str = "Line 22, added, extra";

/// The place of a line, from the left edge of its lane and the top.
fn place(app: &mut TestApp, name: &str) -> [f64; 4] {
    app.find(Role::ListItem, name).place().expect("the line is in view").map(f64::from)
}

/// Presses a button of a heading or a fold with the pointer.
fn press_in(app: &mut TestApp, role: Role, row: &str, button: &str) {
    let place = app.within(role, row).find(Role::Button, button).place();
    let [x, y, width, height] = place.expect("the button is in view").map(f64::from);
    let at = (x + width / 2.0, y + height / 2.0);
    app.press_at(at);
    app.release_at(at);
}

/// Clicks at `at` while `modifiers` are held.
fn click_at(app: &mut TestApp, at: (f64, f64), modifiers: Modifiers) {
    app.pointer(PointerKind::Move, at, modifiers);
    for pressed in [true, false] {
        app.pointer(PointerKind::Button { button: Button::Primary, pressed }, at, modifiers);
    }
    app.settle();
}

/// What was copied last.
fn copied(app: &mut TestApp) -> String {
    let data = app.clipboard().expect("something was copied");
    data.as_text().expect("text was copied").to_owned()
}

/// The middle of the box of a line.
fn box_of(app: &mut TestApp, name: &str) -> (f64, f64) {
    let [x, y, _, height] = place(app, name);
    (x + 16.0, y + height / 2.0)
}

/// What the reader was given to say since `before`.
fn said(app: &mut TestApp, before: usize) -> Vec<String> {
    app.announcements().into_iter().skip(before).map(|Announcement { text, .. }| text).collect()
}
