// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `text` mode: one whole DukUI app whose window the `dukui-text` boot
//! test drives with keys and with the test input method, and what it says
//! of what they did.
//!
//! The app (`org.dukovo.DukuiText`, window title the same) shows three
//! text controls, which are its three stops of Tab: the text field Name,
//! the text field Arabic, which holds Arabic and so reads from the right,
//! and the text area Notes. Each change of a control's text runs its
//! command, which says the whole text after it in one line, `name=café`,
//! `arabic=سلام` or `notes=ok`, and records the text before it as the undo
//! step. A text that Ctrl+Z brings back is said the same way, as the
//! command that brings it runs.
//!
//! Like the pad and the copier of `input.rs`, the app is run through
//! `App::launch`, so keys, the input method and the primary selection
//! reach it through the window host. It reads no socket.

use dukui::{
    App, Attributes, Commands, Component, Cx, Element, IntoElement, SetsValue, Text, col,
    text_area, text_field,
};

use crate::input::{Say, printing};

/// The app ID, which is also the window's title.
pub const ID: &str = "org.dukovo.DukuiText";

/// Runs the app until its window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    App::new(ID).window(|| Form::new(printing())).launch().map_err(|error| error.to_string())
}

/// A change of one of the three texts, with the text it makes.
#[derive(Clone, Debug, PartialEq)]
pub enum TextCommand {
    /// The text of the field Name.
    Name(String),
    /// The text of the field Arabic.
    Arabic(String),
    /// The text of the area Notes.
    Notes(String),
}

impl Commands for TextCommand {
    fn id(&self) -> &'static str {
        match self {
            TextCommand::Name(_) => "text.set-name",
            TextCommand::Arabic(_) => "text.set-arabic",
            TextCommand::Notes(_) => "text.set-notes",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    /// The control's accessible name, which `dukui-driver` finds it by.
    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            TextCommand::Name(_) => "Name",
            TextCommand::Arabic(_) => "Arabic",
            TextCommand::Notes(_) => "Notes",
        }))
    }
}

impl SetsValue<String> for TextCommand {
    fn with_value(self, value: String) -> TextCommand {
        match self {
            TextCommand::Name(_) => TextCommand::Name(value),
            TextCommand::Arabic(_) => TextCommand::Arabic(value),
            TextCommand::Notes(_) => TextCommand::Notes(value),
        }
    }
}

/// The app's window, and the three texts it shows.
struct Form {
    name: String,
    arabic: String,
    notes: String,
    say: Say,
}

impl Form {
    fn new(say: Say) -> Form {
        Form { name: String::new(), arabic: String::new(), notes: String::new(), say }
    }
}

impl Component for Form {
    type Command = TextCommand;

    fn view(&self) -> Element<TextCommand> {
        col![
            text_field(&self.name, TextCommand::Name),
            text_field(&self.arabic, TextCommand::Arabic),
            text_area(&self.notes, TextCommand::Notes),
        ]
        .into_element()
    }

    fn run(&mut self, command: TextCommand, cx: &mut Cx<Form>) {
        let (line, undo) = match command {
            TextCommand::Name(text) => {
                (format!("name={text}"), TextCommand::Name(std::mem::replace(&mut self.name, text)))
            }
            TextCommand::Arabic(text) => (
                format!("arabic={text}"),
                TextCommand::Arabic(std::mem::replace(&mut self.arabic, text)),
            ),
            TextCommand::Notes(text) => (
                format!("notes={text}"),
                TextCommand::Notes(std::mem::replace(&mut self.notes, text)),
            ),
        };
        (self.say)(&line);
        cx.undo(undo);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dukui::access::Role;
    use dukui::testing::TestApp;

    use super::*;

    /// What the app said since the lines were last taken, in order.
    type Lines = Rc<RefCell<Vec<String>>>;

    fn form() -> (TestApp, Lines) {
        let lines = Lines::default();
        let said = Rc::clone(&lines);
        let say: Say = Rc::new(move |line| said.borrow_mut().push(line.to_owned()));
        (TestApp::showing(Form::new(say)), lines)
    }

    /// The lines said since this was last asked, as the script's `did`
    /// empties the file it reads them from before each step.
    fn said(lines: &Lines) -> Vec<String> {
        std::mem::take(&mut *lines.borrow_mut())
    }

    #[test]
    fn tab_walks_the_three_controls_and_around() {
        let (mut app, _) = form();
        app.click(Role::TextField, "Name");
        let mut stops = Vec::new();
        for _ in 0..4 {
            stops.push(app.focused().map_or_default(|found| found.text()));
            app.press("Tab");
        }
        assert_eq!(stops, ["Name", "Arabic", "Notes", "Name"]);
    }

    #[test]
    fn each_key_says_the_whole_text_it_makes() {
        let (mut app, lines) = form();
        app.click(Role::TextField, "Name");
        app.type_text("cafe");
        assert_eq!(said(&lines), ["name=c", "name=ca", "name=caf", "name=cafe"]);
        app.press("Backspace");
        assert_eq!(said(&lines), ["name=caf"]);
    }

    #[test]
    fn an_accent_and_its_letter_from_the_input_method_end_in_the_letter_with_the_accent() {
        let (mut app, lines) = form();
        app.click(Role::TextField, "Name");
        app.type_text("caf");
        said(&lines);
        app.compose("´");
        assert_eq!(said(&lines), Vec::<String>::new());
        app.commit("é");
        assert_eq!(said(&lines), ["name=café"]);
    }

    #[test]
    fn a_composition_says_nothing_until_it_is_committed_and_the_commit_replaces_it() {
        let (mut app, lines) = form();
        app.click(Role::TextField, "Name");
        app.type_text("café");
        said(&lines);
        app.compose("にほ");
        assert!(said(&lines).is_empty());
        app.commit("日本");
        assert_eq!(said(&lines), ["name=café日本"]);
    }

    #[test]
    fn a_deletion_around_the_cursor_counts_bytes_and_takes_whole_characters() {
        let (mut app, lines) = form();
        app.click(Role::TextField, "Name");
        app.commit("café日本");
        said(&lines);
        app.delete_around(3, 0);
        assert_eq!(said(&lines), ["name=café日"]);
    }

    #[test]
    fn arabic_committed_by_the_input_method_is_said_in_the_arabic_field() {
        let (mut app, lines) = form();
        app.click(Role::TextField, "Name");
        app.press("Tab");
        app.commit("سلام");
        assert_eq!(said(&lines), ["arabic=سلام"]);
    }

    #[test]
    fn ctrl_z_brings_back_the_text_before_a_run_of_typing() {
        let (mut app, lines) = form();
        app.click(Role::TextField, "Name");
        app.commit("café日");
        app.press("Tab");
        app.commit("سلام");
        app.press("Shift+Tab");
        said(&lines);
        app.type_text("xyz");
        assert_eq!(said(&lines), ["name=café日x", "name=café日xy", "name=café日xyz"]);
        app.press("Ctrl+Z");
        // The step's inverses run one after the other; the script reads the
        // last line.
        assert_eq!(said(&lines).last().map(String::as_str), Some("name=café日"));
    }

    #[test]
    fn a_middle_click_pastes_nothing_while_middle_click_paste_is_off() {
        let (mut app, lines) = form();
        app.click(Role::TextField, "Name");
        app.commit("café日");
        app.press("Ctrl+A");
        said(&lines);
        app.middle_click(Role::TextField, "Notes");
        app.settle();
        app.click(Role::TextField, "Notes");
        app.type_text("ok");
        assert_eq!(said(&lines), ["notes=o", "notes=ok"]);
    }

    #[test]
    fn a_middle_click_pastes_the_selection_once_middle_click_paste_is_on() {
        let (mut app, lines) = form();
        app.set_middle_click_paste(true);
        app.click(Role::TextField, "Name");
        app.commit("café日");
        app.press("Ctrl+A");
        said(&lines);
        app.middle_click(Role::TextField, "Notes");
        app.settle();
        assert_eq!(said(&lines), ["notes=café日"]);
    }
}
