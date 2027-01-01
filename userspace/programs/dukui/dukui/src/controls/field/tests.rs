// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The text controls in a window, end to end, as a person and the screen
//! reader meet them (sections 10.2 and 14.6): typing and what each field
//! sends, the input method, dead keys, the clipboard, the primary
//! selection, the runs of edits that make one undo step, and the node each
//! control gives the reader.
//!
//! `Account` is the app they share: a field of each kind, whose commands
//! record what the app was sent in `ran`.

mod code;
mod editor;
mod emoji;
mod line;
mod number;
mod password;
mod pattern;
mod suggestions;
mod tokens;

use std::cell::RefCell;

use dukui_render::golden;
use dukui_render::tiles::CallingThread;
use dukui_tokens::{Resolved, Token};

use crate::access::Role;
use crate::controls::tests as pixels;
use crate::style::Scheme;
use crate::testing::{Announcement, TestApp};
use crate::window_tree::paint::color;
use crate::{Attributes, Commands, Component, Cx, Element, IntoElement, Secret, SetsValue, Text};
use crate::{col, password_field, search_field, text_area, text_field};

thread_local! {
    /// The commands that ran.
    static RAN: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

/// What the app ran since this was last asked, in order.
pub(super) fn ran() -> Vec<Command> {
    RAN.with_borrow_mut(std::mem::take)
}

/// The commands of `Account`.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Command {
    SetName(String),
    SetBio(String),
    SetSearch(String),
    SetPassword(Secret),
    /// The focus entered (`true`) or left the name.
    NameFocus(bool),
    Submit,
    Cancel,
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        match self {
            Command::SetName(_) => "account.set-name",
            Command::SetBio(_) => "account.set-bio",
            Command::SetSearch(_) => "account.set-search",
            Command::SetPassword(_) => "account.set-password",
            Command::NameFocus(_) => "account.name-focus",
            Command::Submit => "account.submit",
            Command::Cancel => "account.cancel",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Command::SetPassword(_) => Attributes::new().not_scriptable().secret(),
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Command::SetName(_) => "Name",
            Command::SetBio(_) => "Bio",
            Command::SetSearch(_) => "Search accounts",
            Command::SetPassword(_) => "Password",
            Command::NameFocus(_) => "Name focus",
            Command::Submit => "Submit",
            Command::Cancel => "Cancel",
        }))
    }
}

impl SetsValue<String> for Command {
    fn with_value(self, value: String) -> Command {
        match self {
            Command::SetName(_) => Command::SetName(value),
            Command::SetBio(_) => Command::SetBio(value),
            Command::SetSearch(_) => Command::SetSearch(value),
            other => panic!("{other:?} has no text field"),
        }
    }
}

impl SetsValue<Secret> for Command {
    fn with_value(self, value: Secret) -> Command {
        match self {
            Command::SetPassword(_) => Command::SetPassword(value),
            other => panic!("{other:?} has no secret field"),
        }
    }
}

impl SetsValue<bool> for Command {
    fn with_value(self, value: bool) -> Command {
        match self {
            Command::NameFocus(_) => Command::NameFocus(value),
            other => panic!("{other:?} has no flag"),
        }
    }
}

/// An account's name, bio, search, and password, each in a field.
#[derive(Default)]
pub(super) struct Account {
    name: String,
    bio: String,
    search: String,
    password: Secret,
    pub(super) max_name: Option<usize>,
    /// How many bytes of the name are selected as it opens.
    pub(super) name_selected: Option<usize>,
    /// The name goes on after what it holds.
    pub(super) name_goes_on: bool,
    /// The app keeps no undo steps of what is typed, and one of what is
    /// submitted, which it cancels.
    pub(super) keeps_no_steps: bool,
}

impl Component for Account {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        let mut name = text_field(&self.name, Command::SetName)
            .placeholder(Text::verbatim("Your name"))
            .on_submit(Command::Submit)
            .on_cancel(Command::Cancel)
            .on_focus_change(Command::NameFocus)
            .error(
                (!self.name.is_empty() && self.name.chars().count() < 3)
                    .then(|| Text::verbatim("Too short")),
            );
        if let Some(most) = self.max_name {
            name = name.max_length(most);
        }
        if let Some(bytes) = self.name_selected {
            name = name.selected_to(bytes);
        }
        if self.name_goes_on {
            name = name.caret_at_end();
        }
        col![
            name,
            text_area(&self.bio, Command::SetBio),
            search_field(&self.search, Command::SetSearch),
            password_field(&self.password, Command::SetPassword),
        ]
        .into_element()
    }

    fn run(&mut self, command: Command, cx: &mut Cx<Account>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Command::SetName(name) => {
                let before = std::mem::replace(&mut self.name, name);
                self.undoes(Command::SetName(before), cx);
            }
            Command::SetBio(bio) => {
                let before = std::mem::replace(&mut self.bio, bio);
                self.undoes(Command::SetBio(before), cx);
            }
            Command::SetSearch(search) => {
                let before = std::mem::replace(&mut self.search, search);
                self.undoes(Command::SetSearch(before), cx);
            }
            Command::SetPassword(password) => {
                let before = std::mem::replace(&mut self.password, password);
                self.undoes(Command::SetPassword(before), cx);
            }
            Command::Submit if self.keeps_no_steps => cx.undo(Command::Cancel),
            Command::NameFocus(_) | Command::Submit | Command::Cancel => {}
        }
    }
}

impl Account {
    fn undoes(&self, inverse: Command, cx: &mut Cx<Account>) {
        if !self.keeps_no_steps {
            cx.undo(inverse);
        }
    }
}

/// An `Account` shown and settled, with nothing yet recorded as run.
pub(super) fn account() -> TestApp {
    showing(Account::default())
}

/// `account` shown and settled, with nothing yet recorded as run.
pub(super) fn showing(account: Account) -> TestApp {
    ran();
    let mut app = TestApp::showing(account);
    app.settle();
    app
}

/// The reader's node of the control of `role` named `name`.
pub(super) fn node(app: &mut TestApp, role: Role, name: &str) -> reading::tree::Node {
    let id = app.find(role, name).id();
    app.tree().node(id).expect("the control is in the reader's tree").clone()
}

/// What the app said, in order, as the screen reader would.
pub(super) fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|Announcement { text, .. }| text).collect()
}

#[test]
fn a_placeholder_reads_at_4_5_to_1_against_its_field_in_every_scheme() {
    let schemes =
        [Resolved::built_in(), Resolved::built_in_light(), Resolved::built_in_high_contrast()];
    for tokens in schemes {
        // A field's ground runs from the one to the other.
        for ground in [Token::Sunken, Token::Background] {
            let ground = color(tokens.color(ground));
            let ratio = color(tokens.color(Token::Muted)).contrast(ground);
            assert!(ratio >= 4.5, "{ratio} against {ground:?}");
        }
    }
}

#[test]
fn the_caret_at_the_start_of_a_selection_shows_in_high_contrast() {
    // Blanks alone, so that no letter is taken for the caret.
    let mut app = showing(Account { name: "      ".into(), ..Account::default() });
    app.set_scheme(Scheme::HighContrast);
    app.click(Role::TextField, "Name");
    app.press("End");
    app.press("Shift+Home");
    app.settle();
    let (scene, (width, height)) = app.scene();
    let renderer = golden::scalar_renderer();
    let picture = golden::draw(&scene, width, height, &renderer, &CallingThread);
    let tokens = Resolved::built_in_high_contrast();
    let ground = pixels::token(tokens, "selection");
    let caret = pixels::rgba(color(tokens.color(Token::OnAccent)));
    let row = 4 * usize::from(picture.width);
    let wanted = [ground, caret, ground].concat();
    let is_there = |row: &[u8]| (0..row.len() / 4 - 2).any(|x| row[4 * x..4 * x + 12] == wanted);
    assert!(picture.data.chunks(row).any(is_there), "no line within the selection");
}
