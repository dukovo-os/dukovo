// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `pane` mode: an app with the system's Terminal in its window (ADR
//! 1476), for the boot test `desktop-pane`. The test puts this program in a
//! bundle that asks for `files.in-place` and `terminal`.
//!
//! Ctrl+O asks for a folder, Ctrl+1 opens Terminal in it and Ctrl+2 puts the
//! line [`LINE`] at its prompt. It says on the standard output:
//!
//! - `opens a window`;
//! - `works in PATH`, once it has the folder;
//! - `terminal STATE`, each time its state is another, as [`TerminalState`]
//!   has it;
//! - `line ANSWER`, what became of the line, as [`LaidLine`] has it;
//! - `looks again`, when a command has ended there.

use dukui::{
    App, Attributes, Commands, Component, Cx, Element, FileRef, FolderRequest, IntoElement,
    LaidLine, TerminalPane, TerminalState, Text, button, col, terminal_pane,
};

use crate::input::{Say, printing};

/// The app ID, which is the bundle's.
pub const ID: &str = "org.example.pane";

/// What the mode is called on the command line.
pub const MODE: &str = "pane";

/// The line that the app puts at the prompt.
const LINE: &str = "logger by-app laid";

/// Runs the app until its last window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run() -> Result<(), String> {
    App::new(ID).window(|| Paned::saying(printing())).launch().map_err(|error| error.to_string())
}

/// What the window does.
#[derive(Clone, Debug, PartialEq)]
pub enum PaneCommand {
    /// Asks for a folder.
    Folder,
    /// The person chose this folder, or none.
    Chosen(Option<FileRef>),
    /// Opens Terminal in the folder.
    Open,
    /// What there is of it.
    Terminal(TerminalState),
    /// Puts the line at its prompt.
    Lay,
    /// What became of the line.
    Line(LaidLine),
    /// A command has ended there.
    LookAgain,
}

impl Commands for PaneCommand {
    fn id(&self) -> &'static str {
        match self {
            PaneCommand::Folder => "pane.folder",
            PaneCommand::Chosen(_) => "pane.chosen",
            PaneCommand::Open => "pane.open",
            PaneCommand::Terminal(_) => "pane.terminal",
            PaneCommand::Lay => "pane.lay",
            PaneCommand::Line(_) => "pane.line",
            PaneCommand::LookAgain => "pane.look-again",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            PaneCommand::Folder => Attributes::new().shortcuts(&["Ctrl+O"]),
            PaneCommand::Open => Attributes::new().shortcuts(&["Ctrl+1"]),
            PaneCommand::Lay => Attributes::new().shortcuts(&["Ctrl+2"]),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            PaneCommand::Folder => "Folder",
            PaneCommand::Open => "Terminal",
            PaneCommand::Lay => "Line",
            _ => return None,
        }))
    }
}

/// The app's window.
struct Paned {
    say: Say,
    folder: Option<FileRef>,
    terminal: TerminalPane,
}

impl Paned {
    fn saying(say: Say) -> Paned {
        say("opens a window");
        Paned { say, folder: None, terminal: TerminalPane::new() }
    }
}

impl Component for Paned {
    type Command = PaneCommand;

    fn view(&self) -> Element<PaneCommand> {
        let place = terminal_pane(&self.terminal).on_command_ended(PaneCommand::LookAgain);
        col![
            button(PaneCommand::Folder),
            button(PaneCommand::Open),
            button(PaneCommand::Lay),
            place
        ]
        .into_element()
    }

    fn run(&mut self, command: PaneCommand, cx: &mut Cx<Paned>) {
        match command {
            PaneCommand::Folder => {
                cx.choose_folder(FolderRequest::new().in_place(), PaneCommand::Chosen);
            }
            PaneCommand::Chosen(folder) => {
                if let Some(folder) = &folder {
                    (self.say)(&format!("works in {}", folder.path().display()));
                }
                self.folder = folder;
            }
            PaneCommand::Open => {
                if let Some(folder) = &self.folder {
                    cx.open_terminal(&self.terminal, folder, PaneCommand::Terminal);
                }
            }
            PaneCommand::Terminal(state) => (self.say)(&format!("terminal {state:?}")),
            PaneCommand::Lay => cx.put_line(&self.terminal, LINE, PaneCommand::Line),
            PaneCommand::Line(answer) => (self.say)(&format!("line {answer:?}")),
            PaneCommand::LookAgain => (self.say)("looks again"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use dukui::testing::TestApp;
    use dukui::{PermissionKind, PermissionState};

    use super::*;

    #[test]
    fn the_app_says_what_becomes_of_its_terminal_and_its_line() {
        let lines = Rc::<RefCell<Vec<String>>>::default();
        let said = Rc::clone(&lines);
        let say: Say = Rc::new(move |line| said.borrow_mut().push(line.to_owned()));
        let mut app = TestApp::new(App::new(ID).window(move || Paned::saying(Rc::clone(&say))));
        app.when_asked(PermissionKind::Terminal, PermissionState::Granted);
        let folder = app.test_folder();
        app.press("Ctrl+O");
        app.answer_file_chooser([folder.path()]);
        app.press("Ctrl+1");
        assert!(app.terminal_shows());
        app.press("Ctrl+2");
        app.command_ended();
        let works = format!("works in {}", folder.path().display());
        let rest = ["terminal Opening", "terminal Open", "line There", "looks again"];
        assert_eq!(lines.take(), [&["opens a window", &works], &rest[..]].concat());
        assert_eq!(app.terminal_lines(), [LINE]);
    }
}
