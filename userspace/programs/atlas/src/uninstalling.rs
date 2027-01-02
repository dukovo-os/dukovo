// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sheet that uninstalls an app, which its menu opens and Delete too:
//! an app's folder does not go by hand. What it asks and says are the Super
//! menu's words ([`Question`]).
//!
//! An app that still runs is waited for, and nothing is removed before it
//! has ended.

use std::path::Path;
use std::sync::Arc;

use dukui::prelude::*;
use dukui::{FileRef, Subscription};
use file_kit::list::Item;
use uninstall::{Data, ELEVATE, Facts, Question, Stage};

use crate::apps::Installed;
use crate::commands::AtlasCommand;
use crate::look::app_icon;
use crate::window::{Atlas, Sheet};

/// How large the app's icon is, in points.
const ICON: f64 = 48.0;
/// How often an app that is to close is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// The sheet while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct Uninstalling {
    question: Question,
    icon: Option<FileRef>,
    /// Whether the person said yes, so that the app goes once it is closed.
    agreed: bool,
    /// Where bundled is asked.
    socket: Arc<Path>,
}

/// What is said in the sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum OnUninstall {
    /// What becomes of the person's settings and data of the app.
    Data(Data),
    /// Uninstall it, for everyone or for the person alone.
    Go {
        /// Whether everyone has it, so that an administrator is asked.
        everyones: bool,
    },
    /// Leave it as it is.
    Leave,
    /// Whether the app still runs is to be looked at.
    Look,
    /// What bundled knows of the bundle with this ID, or why that is not
    /// known.
    Facts(String, Result<Facts, Text>),
    /// The bundle with this ID was removed, or why not.
    Removed(String, Result<(), Text>),
}

impl OnUninstall {
    /// The words of its button.
    #[must_use]
    pub fn words(&self) -> Option<Text> {
        match self {
            OnUninstall::Data(_) => Some(Question::data_label()),
            OnUninstall::Go { .. } => Some(Question::button_label(false)),
            OnUninstall::Leave => Some(t!("atlas-reply-cancel")),
            _ => None,
        }
    }
}

impl Uninstalling {
    /// The sheet for `app`, with bundled at `socket`.
    fn of(app: &Installed, socket: &Path) -> Uninstalling {
        let (name, others) = (app.name.clone(), app.others.clone());
        let question = Question::new(name, app.id.clone(), others, app.everyones);
        Uninstalling { question, icon: app.icon.clone(), agreed: false, socket: socket.into() }
    }

    /// The sheet's window.
    #[must_use]
    pub fn dialog(&self) -> Dialog<AtlasCommand> {
        let heading = text(self.question.heading()).heading();
        let says = self.question.says(|data| AtlasCommand::Uninstalling(OnUninstall::Data(data)));
        let says = col(says.into_iter().enumerate().map(|(at, line)| line.key(at)));
        let words = col![heading, says.spacing(Space::Related)].spacing(Space::Related);
        let content = row![app_icon(self.icon.as_ref(), ICON), words.width(Length::Fill)];
        let go = OnUninstall::Go { everyones: self.question.everyones };
        dialog(content.spacing(14.0))
            .button(AtlasCommand::Uninstalling(go))
            .on_cancel(AtlasCommand::Uninstalling(OnUninstall::Leave))
    }

    /// Whether its buttons can be used, and why not.
    pub fn state(&self) -> CommandState {
        self.question.state()
    }

    /// What it asks for as long as the app is still open.
    pub fn looks(&self) -> Option<Subscription<AtlasCommand>> {
        let look = |_| AtlasCommand::Uninstalling(OnUninstall::Look);
        (self.question.stage == Stage::Closes).then(|| every(LOOK_EVERY, look))
    }

    fn go_to(&mut self, stage: Stage, cx: &mut Cx<Atlas>) {
        if let Some(said) = self.question.go_to(stage) {
            cx.announce(said);
        }
    }

    /// Asks bundled what it knows of the app.
    fn look(&self, cx: &mut Cx<Atlas>) {
        let (socket, bundle) = (Arc::clone(&self.socket), self.question.bundle.clone());
        let id = bundle.clone();
        let look = move || uninstall::facts(&socket, &bundle);
        cx.spawn_blocking(look, |facts| AtlasCommand::Uninstalling(OnUninstall::Facts(id, facts)))
            .replacing("uninstall.look");
    }

    /// Has it removed, which goes on if the window closes meanwhile.
    fn remove(&mut self, cx: &mut Cx<Atlas>) {
        self.go_to(Stage::Removes, cx);
        let Question { bundle, everyones, data, .. } = self.question.clone();
        let (socket, id) = (Arc::clone(&self.socket), bundle.clone());
        let remove = move || {
            if everyones {
                uninstall::remove_for_everyone(Path::new(ELEVATE), &bundle)
            } else {
                uninstall::remove(&socket, &bundle, data)
            }
        };
        cx.spawn_blocking(remove, |done| {
            AtlasCommand::Uninstalling(OnUninstall::Removed(id, done))
        })
        .latest("uninstall");
    }

    /// Takes what bundled `found`, and has the app removed if the person
    /// agreed and it runs no longer.
    fn found(&mut self, found: Result<Facts, Text>, cx: &mut Cx<Atlas>) {
        let runs = found.as_ref().is_ok_and(|facts| facts.running);
        // Whoever cannot say what the app takes says at its removal why.
        self.question.facts = found.ok();
        if !self.agreed || self.question.stage == Stage::Removes {
            return;
        }
        if runs {
            self.go_to(Stage::Closes, cx);
        } else {
            self.remove(cx);
        }
    }
}

impl Atlas {
    /// The installed app that is chosen, if it is one and nothing else is.
    pub(crate) fn chosen_app(&self) -> Option<Installed> {
        let [item]: [Arc<Item>; 1] = self.used().chosen_items().try_into().ok()?;
        let common = self.common.get();
        common.apps().get(self.used().own().folder_of(&item)?, &item.name).cloned()
    }

    /// Asks whether the app that is chosen is to be uninstalled.
    pub(crate) fn uninstall(&mut self, cx: &mut Cx<Atlas>) {
        let Some(app) = self.chosen_app() else {
            self.trouble = Some(t!("atlas-app-unread"));
            return;
        };
        let sheet = Uninstalling::of(&app, self.common.get().bundled());
        sheet.look(cx);
        self.sheet = Some(Sheet::Uninstall(sheet));
    }

    /// Something was said in the sheet that uninstalls an app.
    pub(crate) fn uninstalling(&mut self, said: OnUninstall, cx: &mut Cx<Atlas>) {
        let Some(Sheet::Uninstall(sheet)) = &mut self.sheet else { return };
        let is_of = |id: &String| *id == sheet.question.bundle;
        match said {
            OnUninstall::Data(data) => sheet.question.data = data,
            OnUninstall::Go { .. } => {
                sheet.agreed = true;
                sheet.look(cx);
            }
            OnUninstall::Look => sheet.look(cx),
            OnUninstall::Leave if sheet.question.stage == Stage::Removes => {}
            OnUninstall::Leave => self.sheet = None,
            OnUninstall::Facts(id, found) if is_of(&id) => sheet.found(found, cx),
            OnUninstall::Removed(id, Ok(())) if is_of(&id) => {
                cx.show_note(sheet.question.done());
                self.sheet = None;
            }
            OnUninstall::Removed(id, Err(why)) if is_of(&id) => {
                sheet.agreed = false;
                sheet.go_to(Stage::Failed(why), cx);
            }
            // Of an app whose sheet was left meanwhile.
            OnUninstall::Facts(..) | OnUninstall::Removed(..) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{Receiver, channel};
    use std::thread;

    use dukui::access::Role;
    use dukui::testing::TestApp;
    use file_kit::places::Where;

    use super::*;
    use crate::apps::Starts;
    use crate::kept::Kept;
    use crate::pane::Left;
    use crate::pictured::Pictured;
    use crate::scratch::Scratch;

    const NOTES: &str = "org.example.notes";

    /// A window on a person's apps, of which Notes is one, chosen.
    fn apps(scratch: &Scratch) -> TestApp {
        let manifest = manifest::bundle::template(NOTES, "Notes", "Example", "MIT");
        scratch.write("applications/notes-2/manifest.json", &manifest);
        scratch.folder("applications/commands");
        let common = scratch.common();
        let folder = Where::Folder(scratch.path("applications"));
        let app = App::new("org.dukovo.atlas")
            .model_with(move || common)
            .model_with(|| Pictured::new(Shared::of_app()))
            .stored::<Kept>()
            .window(move || Atlas::at(folder.clone(), Left::default()).window());
        let mut app = TestApp::new(app);
        app.settle();
        app
    }

    /// A bundled that says whether Notes runs as `runs` has it, and removes
    /// it. It gives what it is asked, before it answers.
    fn bundled(scratch: &Scratch, runs: Arc<AtomicBool>) -> (PathBuf, Receiver<String>) {
        let socket = PathBuf::from(scratch.path("bundled"));
        let listener = UnixListener::bind(&socket).unwrap();
        let (sender, asked) = channel();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let stream = stream.unwrap();
                let mut request = String::new();
                BufReader::new(&stream).read_line(&mut request).unwrap();
                let runs = runs.load(Ordering::Relaxed);
                let facts = format!(r#"{{"bytes": 12000000, "running": {runs}}}"#);
                let answer = match request.split('\t').next() {
                    Some("info") => format!("document {}\n{facts}ok its facts\n", facts.len()),
                    _ => "ok removed\n".to_owned(),
                };
                if sender.send(request).is_err() {
                    return;
                }
                (&stream).write_all(answer.as_bytes()).unwrap();
            }
        });
        (socket, asked)
    }

    /// The sheet for the app Notes on a window, with a bundled at `socket`.
    fn sheet(scratch: &Scratch, socket: &Path) -> TestApp {
        let common = scratch.common();
        let home = Where::Folder(scratch.path(""));
        let notes = Installed {
            id: NOTES.into(),
            name: "Notes".into(),
            others: Vec::new(),
            icon: None,
            version: "1.0".into(),
            publisher: "Example".into(),
            everyones: false,
            starts: Starts::Nothing,
        };
        let socket = socket.to_owned();
        let app = App::new("org.dukovo.atlas")
            .model_with(move || common)
            .model_with(|| Pictured::new(Shared::of_app()))
            .stored::<Kept>();
        let app = app.window(move || {
            let mut atlas = Atlas::at(home.clone(), Left::default());
            atlas.sheet = Some(Sheet::Uninstall(Uninstalling::of(&notes, &socket)));
            atlas.window()
        });
        TestApp::new(app)
    }

    #[test]
    fn delete_asks_whether_an_app_is_to_be_uninstalled() {
        let scratch = Scratch::new();
        let mut app = apps(&scratch);
        app.click(Role::Row, "Notes");
        for keys in ["Delete", "Shift+Delete"] {
            app.press(keys);
            app.expect(Role::Heading, "Uninstall Notes?");
            app.press("Escape");
            app.expect_none(Role::Heading, "Uninstall Notes?");
        }
        app.click(Role::Row, "commands");
        app.press("Shift+Delete");
        app.expect_none(Role::Heading, "Uninstall Notes?");
    }

    #[test]
    fn an_app_that_runs_is_removed_once_it_has_ended() {
        let scratch = Scratch::new();
        let runs = Arc::new(AtomicBool::new(true));
        let (socket, asked) = bundled(&scratch, Arc::clone(&runs));
        let mut app = sheet(&scratch, &socket);
        app.click(Role::RadioButton, "Delete them too. This cannot be undone.");
        app.click(Role::Button, "Uninstall");
        app.settle();
        app.expect(Role::Label, "Notes is still open. It is removed once you have closed it.");
        let asked = |app: &mut TestApp| {
            app.advance(LOOK_EVERY);
            app.settle();
            asked.try_iter().collect::<String>()
        };
        assert!(!asked(&mut app).contains("remove"));
        app.expect(Role::Heading, "Uninstall Notes?");
        runs.store(false, Ordering::Relaxed);
        assert!(asked(&mut app).ends_with("remove\torg.example.notes\tme\tpurge\n"));
        app.expect_none(Role::Heading, "Uninstall Notes?");
    }

    #[test]
    fn what_did_not_work_is_said_in_the_sheet() {
        let scratch = Scratch::new();
        let mut app = sheet(&scratch, Path::new("/nowhere/bundled"));
        app.click(Role::Button, "Uninstall");
        app.settle();
        app.find_containing(Role::Label, "The app service did not answer");
        app.press("Escape");
        app.expect_none(Role::Heading, "Uninstall Notes?");
    }
}
