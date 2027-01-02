// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guide to Terminal in an app's window, by an app for projects that are
//! built at a prompt.

use std::cell::Cell;
use std::rc::Rc;

use dukui::access::Role;
use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use dukui::testing::{TestApp, file_ref};

use crate::shown;

// ANCHOR: app
/// What the person builds the project with.
const BUILD: &str = "cargo build";

struct Project {
    folder: FileRef,
    terminal: TerminalPane,
    /// The line stands beside a button that copies it: no prompt took it.
    by_hand: bool,
    files: Files,
}

#[derive(Commands)]
#[commands(prefix = "builder")]
enum ProjectCommand {
    /// Opens Terminal in the folder of the project.
    OpenTerminal,
    #[command(internal)]
    Terminal(TerminalState),
    /// Puts the line that builds the project at the prompt.
    Build,
    #[command(internal)]
    Line(LaidLine),
    /// Copies that line.
    Copy,
    /// Brings Terminal back from a window of its own.
    BringBack,
    #[command(internal)]
    LookAgain,
}

impl Component for Project {
    type Command = ProjectCommand;

    fn view(&self) -> Element<ProjectCommand> {
        let by_hand =
            self.by_hand.then(|| row![text(Text::data(BUILD)), button(ProjectCommand::Copy)]);
        col![
            row![button(ProjectCommand::OpenTerminal), button(ProjectCommand::Build), by_hand],
            terminal_pane(&self.terminal)
                .otherwise(instead)
                .on_command_ended(ProjectCommand::LookAgain),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: ProjectCommand, cx: &mut Cx<Self>) {
        match command {
            ProjectCommand::OpenTerminal => {
                cx.open_terminal(&self.terminal, &self.folder, ProjectCommand::Terminal);
            }
            // The view reads the state from the pane.
            ProjectCommand::Terminal(_) => {}
            ProjectCommand::Build => cx.put_line(&self.terminal, BUILD, ProjectCommand::Line),
            ProjectCommand::Line(answer) => self.by_hand = answer != LaidLine::There,
            ProjectCommand::Copy => cx.copy(ClipboardData::text(BUILD)),
            ProjectCommand::BringBack => cx.bring_back(&self.terminal),
            ProjectCommand::LookAgain => self.files.read_again(),
        }
    }
}
// ANCHOR_END: app

// ANCHOR: otherwise
/// What stands in the place while no Terminal does.
fn instead(state: TerminalState) -> Element<ProjectCommand> {
    let back = state == TerminalState::OwnWindow;
    col![state.reason().map(text), back.then(|| button(ProjectCommand::BringBack))]
        .align(Align::Center)
        .into_element()
}
// ANCHOR_END: otherwise

/// The project's files as the app shows them: here it is counted alone how
/// often they are read.
#[derive(Clone, Default)]
struct Files(Rc<Cell<u32>>);

impl Files {
    fn read_again(&self) {
        self.0.set(self.0.get() + 1);
    }
}

fn project() -> Project {
    showing(Files::default())
}

fn showing(files: Files) -> Project {
    let folder = file_ref(env!("CARGO_MANIFEST_DIR"));
    Project { folder, terminal: TerminalPane::new(), by_hand: false, files }
}

#[dukui::preview]
fn terminal_pane_guide_picture() -> App {
    shown(project, 480.0, 320.0)
}

// ANCHOR: test
#[test]
fn build_puts_its_line_at_the_prompt_and_the_files_are_read_once_it_ran() {
    let files = Files::default();
    let mut app = TestApp::showing(showing(files.clone()));
    app.when_asked(PermissionKind::Terminal, PermissionState::Granted);
    app.click(Role::Button, "Terminal");
    assert!(app.terminal_shows());
    app.click(Role::Button, "Build");
    assert_eq!(app.terminal_lines(), ["cargo build"]);
    // The person presses Enter, and what it runs ends.
    app.command_ended();
    assert_eq!(files.0.get(), 1);
}

#[test]
fn a_line_that_no_prompt_takes_can_be_copied() {
    let mut app = TestApp::showing(project());
    app.when_asked(PermissionKind::Terminal, PermissionState::Granted);
    app.click(Role::Button, "Terminal");
    app.set_terminal_prompt(LaidLine::Busy);
    app.click(Role::Button, "Build");
    app.expect(Role::Label, "cargo build");
    app.expect(Role::Button, "Copy");
}
// ANCHOR_END: test

#[test]
fn a_terminal_in_a_window_of_its_own_is_brought_back() {
    let mut app = TestApp::showing(project());
    app.when_asked(PermissionKind::Terminal, PermissionState::Granted);
    app.click(Role::Button, "Terminal");
    app.terminal_leaves();
    app.expect(Role::Label, "Terminal is in its own window");
    app.click(Role::Button, "Bring it back");
    assert!(app.terminal_shows());
}
