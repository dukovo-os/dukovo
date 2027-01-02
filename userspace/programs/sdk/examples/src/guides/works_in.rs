// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files guide's folders that an app works in, by an app for projects.

use std::path::PathBuf;

use dukui::FileErrorKind;
use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

// ANCHOR: app
#[derive(Default)]
struct Projects {
    /// What the app opens again at its next start.
    kept: Vec<FileToken>,
    open: Option<FileRef>,
    problem: Option<FileError>,
}

#[derive(Commands)]
#[commands(prefix = "works-in")]
enum ProjectsCommand {
    /// Asks for the folder of a project.
    Open,
    #[command(internal)]
    Chosen(Option<FileRef>),
    /// The folder of an earlier start is there again, or why not.
    #[command(internal)]
    Again(FileToken, Result<FileRef, FileError>),
    /// Needs the folder no more.
    Close,
}

impl Component for Projects {
    type Command = ProjectsCommand;

    fn start(&self, cx: &mut Cx<Self>) {
        for token in &self.kept {
            let (opened, again) = (token.clone(), token.clone());
            cx.spawn(async move { opened.open().await }, |folder| {
                ProjectsCommand::Again(again, folder)
            });
        }
    }

    fn view(&self) -> Element<ProjectsCommand> {
        let open = self.open.as_ref().map(|folder| {
            // Where everybody has it, such as /users/ada/code/kite.
            let path = folder.path().display().to_string();
            col![text(Text::data(&path)), button(ProjectsCommand::Close)]
        });
        let problem = self.problem.clone().map(|why| info_bar(InfoKind::Error, why.reason()));
        col![problem, button(ProjectsCommand::Open), open].padding(Space::Margin)
    }

    fn run(&mut self, command: ProjectsCommand, cx: &mut Cx<Self>) {
        match command {
            ProjectsCommand::Open => {
                cx.choose_folder(FolderRequest::new().in_place(), ProjectsCommand::Chosen);
            }
            ProjectsCommand::Chosen(Some(folder)) => {
                self.kept.push(folder.keep());
                self.open = Some(folder);
            }
            ProjectsCommand::Chosen(None) => {}
            ProjectsCommand::Again(_, Ok(folder)) => self.open = Some(folder),
            ProjectsCommand::Again(token, Err(why)) => {
                // Moved, or taken back: it does not come again.
                if why.kind() == FileErrorKind::Gone {
                    self.kept.retain(|its| *its != token);
                }
                self.problem = Some(why);
            }
            ProjectsCommand::Close => {
                if let Some(folder) = self.open.take() {
                    self.kept.retain(|its| *its != folder.keep());
                    cx.give_back(&folder);
                }
            }
        }
    }
}
// ANCHOR_END: app

fn on(folder: PathBuf) -> TestApp {
    let kept = vec![dukui::testing::file_ref(folder).keep()];
    TestApp::showing(Projects { kept, ..Projects::default() })
}

// ANCHOR: test
#[test]
fn a_folder_that_the_person_took_back_is_not_asked_for_again() {
    let mut app = TestApp::showing(Projects::default());
    let folder = app.test_folder();
    folder.file("main.rs", "fn main() {}\n");
    app.click(Role::Button, "Open folder…");
    app.answer_file_chooser([folder.path()]);
    app.expect(Role::Label, &folder.path().display().to_string());

    // The person takes it back, which closes the app. This is its next start.
    drop(app);
    let mut app = on(folder.path().into());
    app.take_back(folder.path());
    app.settle();
    app.find_containing(Role::Alert, "or you took it back");
}
// ANCHOR_END: test

#[test]
fn a_folder_that_is_closed_is_given_back() {
    let folder = TestApp::showing(Projects::default()).test_folder();
    let mut app = on(folder.path().into());
    app.settle();
    app.click(Role::Button, "Close folder");
    assert!(app.has_given_back(folder.path()));
}
