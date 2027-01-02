// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `works-in` mode: an app that works in a folder of the person's at the
//! folder's own path (ADR 1471), for the boot test `atlas-in-place`. The test
//! puts this program in two bundles that ask for `files.in-place` and for no
//! folder, and each says which app it is.
//!
//! Ctrl+O asks for a folder. The app runs the script [`CHECK`] that lies in
//! it, with the folder's path as its argument, and follows what becomes of the
//! files there. It keeps the folder, and has it again at its next start. Ctrl+K
//! gives it back. It says on the standard output:
//!
//! - `opens a window`;
//! - `works in PATH`, each line of the script, and `checked`;
//! - `cannot lock`, or `locked it`, for the file [`LOCK`], before the script;
//! - `hears NAME` for each file whose change another program made and whose name
//!   begins with [`NEWS`];
//! - `got nothing` when the chooser is closed with no folder;
//! - `has none: WHY` when the folder of the last start is not there again.

use std::fs::{File, TryLockError};
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use dukui::{
    App, Attributes, Commands, Component, Cx, Element, FileRef, FileToken, FolderRequest,
    IntoElement, Model, ModelCommands, ModelCx, Shared, Stored, Subscriptions, Text, TreeChange,
    button, col, subscriptions, text, watch_tree,
};

use crate::input::{Say, printing};

/// What the mode is called on the command line.
pub const MODE: &str = "works-in";

/// The script of the test's that the app runs in the folder.
const CHECK: &str = "check";

/// The file there that another program may have locked.
const LOCK: &str = "lock";

/// How the names of the files begin that the app tells of.
const NEWS: &str = "news";

/// Runs the app with the ID `app_id` until its last window closes.
///
/// # Errors
///
/// Why the app could not start or go on.
pub fn run(app_id: &str) -> Result<(), String> {
    app(app_id, printing()).launch().map_err(|error| error.to_string())
}

fn app(app_id: &str, say: Say) -> App {
    App::new(app_id).stored::<Kept>().window(move || Works::saying(Rc::clone(&say)))
}

/// The folder that the app has again at its next start.
#[derive(Stored, Clone, Debug, Default)]
#[stored(name = "folder")]
struct Kept {
    folder: Vec<FileToken>,
}

/// What the app keeps, in place of what it had.
#[derive(Clone, Debug, PartialEq)]
struct Keep(Vec<FileToken>);

impl Commands for Keep {
    fn id(&self) -> &'static str {
        "kept.keep"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

impl ModelCommands for Keep {
    type Model = Kept;
}

impl Model for Kept {
    type Command = Keep;

    fn run(&mut self, Keep(folder): Keep, _: &mut ModelCx<Kept>) {
        self.folder = folder;
    }
}

/// What the window does.
#[derive(Clone, Debug, PartialEq)]
pub enum WorksCommand {
    /// Asks for a folder.
    Open,
    /// Gives the folder back.
    Close,
    /// The person chose this folder, or none.
    Chosen(Option<FileRef>),
    /// The folder of the last start is there again, or why it is not.
    Again(Result<FileRef, String>),
    /// What was found in the folder, line by line.
    Checked(Vec<String>),
    /// Files in the folder are others.
    Changed(Vec<TreeChange>),
}

impl Commands for WorksCommand {
    fn id(&self) -> &'static str {
        match self {
            WorksCommand::Open => "works.open",
            WorksCommand::Close => "works.close",
            WorksCommand::Chosen(_) => "works.chosen",
            WorksCommand::Again(_) => "works.again",
            WorksCommand::Checked(_) => "works.checked",
            WorksCommand::Changed(_) => "works.changed",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            WorksCommand::Open => Attributes::new().shortcuts(&["Ctrl+O"]),
            WorksCommand::Close => Attributes::new().shortcuts(&["Ctrl+K"]),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            WorksCommand::Open => "Open",
            WorksCommand::Close => "Close",
            _ => return None,
        }))
    }
}

/// The app's window.
pub struct Works {
    say: Say,
    kept: Shared<Kept>,
    folder: Option<FileRef>,
}

impl Works {
    fn saying(say: Say) -> Works {
        say("opens a window");
        Works { say, kept: Shared::of_app(), folder: None }
    }

    /// Goes on in `folder`.
    fn works_in(&mut self, folder: FileRef, cx: &mut Cx<Works>) {
        let path = folder.path();
        (self.say)(&format!("works in {}", path.display()));
        cx.send(&self.kept, Keep(vec![folder.keep()]));
        self.folder = Some(folder);
        cx.spawn_blocking(move || checks(&path), WorksCommand::Checked);
    }
}

/// What the script says of the folder at `path`, and whether the file there is
/// locked.
fn checks(path: &Path) -> Vec<String> {
    let locks = File::open(path.join(LOCK)).map(|file| file.try_lock());
    let mut lines = vec![match locks {
        Ok(Ok(())) => "locked it".to_owned(),
        Ok(Err(TryLockError::WouldBlock)) => "cannot lock".to_owned(),
        Ok(Err(TryLockError::Error(error))) | Err(error) => format!("no lock: {error}"),
    }];
    match Command::new("sh").arg(path.join(CHECK)).arg(path).output() {
        Ok(said) => {
            let said = [said.stdout, said.stderr].concat();
            lines.extend(String::from_utf8_lossy(&said).lines().map(str::to_owned));
        }
        Err(error) => lines.push(format!("no script: {error}")),
    }
    lines
}

impl Component for Works {
    type Command = WorksCommand;

    fn start(&self, cx: &mut Cx<Works>) {
        for token in self.kept.get().folder.clone() {
            let again = async move {
                let folder = token.open().await;
                folder.map_err(|error| format!("{:?}: {error}", error.kind()))
            };
            cx.spawn(again, WorksCommand::Again);
        }
    }

    fn view(&self) -> Element<WorksCommand> {
        let name = self.folder.as_ref().map_or_else(|| "No folder".to_owned(), FileRef::name);
        let buttons = [WorksCommand::Open, WorksCommand::Close].map(button);
        col![col(buttons), text(Text::data(&name))].into_element()
    }

    fn subscriptions(&self) -> Subscriptions<WorksCommand> {
        let watched = self.folder.as_ref().map(|folder| {
            watch_tree(folder.path(), |path: &Path| path.ends_with(".git"), WorksCommand::Changed)
        });
        subscriptions![watched]
    }

    fn run(&mut self, command: WorksCommand, cx: &mut Cx<Works>) {
        match command {
            WorksCommand::Open => {
                cx.choose_folder(FolderRequest::new().in_place(), WorksCommand::Chosen);
            }
            WorksCommand::Close => {
                if let Some(folder) = self.folder.take() {
                    cx.give_back(&folder);
                }
            }
            WorksCommand::Chosen(Some(folder)) | WorksCommand::Again(Ok(folder)) => {
                self.works_in(folder, cx);
            }
            WorksCommand::Chosen(None) => (self.say)("got nothing"),
            WorksCommand::Again(Err(why)) => (self.say)(&format!("has none: {why}")),
            WorksCommand::Checked(lines) => {
                lines.iter().for_each(|line| (self.say)(line));
                (self.say)("checked");
            }
            WorksCommand::Changed(changes) => {
                for change in changes {
                    if let TreeChange::Path(path) = change
                        && path.to_string_lossy().starts_with(NEWS)
                    {
                        (self.say)(&format!("hears {}", path.display()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs;

    use dukui::testing::{Ending, TestApp};

    use super::*;

    type Lines = Rc<RefCell<Vec<String>>>;

    fn saying(lines: &Lines) -> App {
        let said = Rc::clone(lines);
        app("org.example.works", Rc::new(move |line| said.borrow_mut().push(line.to_owned())))
    }

    #[test]
    fn a_folder_is_checked_kept_and_there_at_the_next_start_until_it_is_gone() {
        let lines = Lines::default();
        let mut app = TestApp::new(saying(&lines));
        let folder = app.test_folder();
        folder.file("work/check", "echo in $1\necho wrong >&2\n");
        let lock = folder.file("work/lock", "");
        let work = folder.path().join("work");
        let says = |locks: &str| {
            let at = work.display();
            let (works, script) = (format!("works in {at}"), format!("in {at}"));
            [works, locks.into(), script, "wrong".into(), "checked".into()]
        };
        app.press("Ctrl+O");
        app.cancel_file_chooser();
        assert_eq!(lines.take(), ["opens a window", "got nothing"]);
        let locked = File::open(lock.path()).unwrap();
        locked.lock().unwrap();
        app.press("Ctrl+O");
        app.answer_file_chooser([&work]);
        app.settle();
        assert_eq!(lines.take(), says("cannot lock"));

        drop(locked);
        let mut app = app.restarted(Ending::SignOut, saying(&lines));
        app.settle();
        let said = lines.take();
        assert_eq!(said[1..], says("locked it"), "{said:?}");
        fs::remove_dir_all(&work).unwrap();
        let mut app = app.restarted(Ending::SignOut, saying(&lines));
        app.settle();
        let said = lines.take();
        assert!(said[1].starts_with("has none: Gone: "), "{said:?}");
    }
}
