// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `notes` mode: one whole DukUI app whose windows come back, which
//! the `dukui-reconnect` boot test keeps running while the window server
//! ends and another is started.
//!
//! The app (`org.dukovo.DukuiNotes`, window title the same) shows one
//! window with a button, Count, a label that says how often it was pressed
//! ("Counted 2"), and a bar as wide as the window, by whose width a test
//! that sees only the accessibility tree tells the window's. Each press
//! says `counted N` on the standard output.
//!
//! `dukui-test notes LINK` opens a link with the app: started again while
//! it runs, the program hands the link over to the app that runs and
//! ends. The app says `opened LINK` and posts a notification with that
//! title.
//!
//! Like the other whole apps it is run through `App::launch` and reads no
//! socket.

use dukui::layout::Align;
use dukui::{
    App, Attributes, Commands, Component, Cx, Element, IntoElement, Notification, Opened, Restore,
    Stored, Text, button, col, meter, text,
};

use crate::input::{Say, printing};

/// The app ID, which is also the window's title.
pub const ID: &str = "org.dukovo.DukuiNotes";

/// Runs the app until its last window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    app().launch().map_err(|error| error.to_string())
}

fn app() -> App {
    App::new(ID)
        .window(|| Notes::of(NotesSaved::default()))
        .restores::<Notes>()
        .on_open(NotesCommand::Opened)
}

/// What the window does.
#[derive(Clone, Debug, PartialEq)]
pub enum NotesCommand {
    /// The button.
    Count,
    /// What the program was started with, now or again.
    Opened(Opened),
}

impl Commands for NotesCommand {
    fn id(&self) -> &'static str {
        match self {
            NotesCommand::Count => "notes.count",
            NotesCommand::Opened(_) => "notes.opened",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            NotesCommand::Count => Attributes::new(),
            NotesCommand::Opened(_) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        matches!(self, NotesCommand::Count).then(|| Text::verbatim("Count"))
    }
}

/// What a window comes back with.
#[derive(Stored, Clone, Debug, Default, PartialEq)]
struct NotesSaved {
    count: u32,
}

/// The app's window.
struct Notes {
    saved: NotesSaved,
    say: Say,
}

impl Notes {
    fn of(saved: NotesSaved) -> Notes {
        Notes { saved, say: printing() }
    }
}

impl Component for Notes {
    type Command = NotesCommand;

    fn view(&self) -> Element<NotesCommand> {
        col![
            text(Text::data(&format!("Counted {}", self.saved.count))),
            button(NotesCommand::Count),
            meter(1.0, 0.0..=1.0)
                .accessible_name(Text::verbatim("Width"))
                .align_self(Align::Stretch),
        ]
        .into_element()
    }

    fn run(&mut self, command: NotesCommand, cx: &mut Cx<Notes>) {
        match command {
            NotesCommand::Count => {
                self.saved.count += 1;
                (self.say)(&format!("counted {}", self.saved.count));
            }
            // The mode's own name on the command line reads as a file to
            // the app, so only the links are looked at.
            NotesCommand::Opened(opened) => {
                for link in opened.links() {
                    let said = format!("opened {link}");
                    (self.say)(&said);
                    cx.notify(Notification::new(Text::data(&said)));
                }
            }
        }
    }
}

impl Restore for Notes {
    type Saved = NotesSaved;

    fn name(&self) -> String {
        "notes".to_owned()
    }

    fn save(&self) -> NotesSaved {
        self.saved.clone()
    }

    fn restore(saved: NotesSaved) -> Notes {
        Notes::of(saved)
    }
}

#[cfg(test)]
mod tests {
    use dukui::Origin;
    use dukui::access::Role;
    use dukui::testing::{Ending, PostedNotification, TestApp};

    use super::*;

    #[test]
    fn a_window_comes_back_with_its_count() {
        let mut test = TestApp::new(app());
        test.click(Role::Button, "Count");
        test.click(Role::Button, "Count");
        let mut test = test.restarted(Ending::SignOut, app());
        test.expect(Role::Label, "Counted 2");
    }

    #[test]
    fn a_link_the_running_app_is_opened_with_is_told_in_a_notification() {
        let mut test = TestApp::new(app());
        test.open_link("notes://today", Origin::Person);
        let posted: Vec<String> =
            test.notifications().iter().map(PostedNotification::title).collect();
        assert_eq!(posted, ["opened notes://today"]);
    }

    #[test]
    fn the_bar_tells_the_width_of_the_window() {
        let mut test = TestApp::new(app());
        let mut width = |to: u32| {
            test.resize(to, 300);
            test.find(Role::Meter, "Width").place().expect("the bar shows")[2]
        };
        assert_eq!(width(700) - width(400), 300);
    }
}
