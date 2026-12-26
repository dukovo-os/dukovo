// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The dialog that uninstalls an app, or removes one that runs from its
//! developer's folder, which stays. An app that is open is asked to close
//! first, as its window's close button asks it, and nothing is removed
//! before it has. What it says is Atlas's too ([`Question`]).
//!
//! The desk removes it, and not the dialog, which goes when its screen
//! does.

use dukui::prelude::*;
use dukui::shell::{ScreenId, ShellRequest};
use dukui::widget::KeyCode;
use dukui::{Attributes, CommandState, Commands};
use uninstall::{Data, Facts, Question, Stage, bundle_of};

use super::dialog::{self, Dialog, dialog};
use crate::desk::{Desk, DeskCommand};
use crate::look::{Stroke, strokes};

/// What reaches the dialog.
#[derive(Clone, Debug, PartialEq)]
enum RemoveCommand {
    /// What becomes of the person's settings and data.
    Data(Data),
    /// Remove it, which is `developed`, or was installed.
    Go { developed: bool },
    /// Do nothing.
    Cancel,
    /// The desktop's state changed.
    Look,
    /// bundled told what it knows of the app.
    Facts(Result<Facts, Text>),
}

impl Commands for RemoveCommand {
    fn id(&self) -> &'static str {
        match self {
            RemoveCommand::Data(_) => "remove.data",
            RemoveCommand::Go { .. } => "remove.go",
            RemoveCommand::Cancel => "remove.cancel",
            RemoveCommand::Look => "remove.look",
            RemoveCommand::Facts(_) => "remove.facts",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        match self {
            RemoveCommand::Data(_) => Some(Question::data_label()),
            RemoveCommand::Go { developed } => Some(Question::button_label(*developed)),
            RemoveCommand::Cancel => Some(t!("cancel")),
            _ => None,
        }
    }
}

impl SetsValue<Data> for RemoveCommand {
    fn with_value(self, data: Data) -> RemoveCommand {
        RemoveCommand::Data(data)
    }
}

/// The dialog while it is open.
struct Remove {
    desk: Shared<Desk>,
    /// The launcher's ID.
    app: String,
    question: Question,
}

/// Opens the dialog for the app `id` on `screen`, if it is a bundle's.
pub(super) fn open<T: Component>(
    id: String,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let held = desk.get();
    let Some(bundle) = bundle_of(&id).map(str::to_owned) else { return };
    let Some(app) = held.apps().get(&id) else { return };
    let others = others(&held, &id, &bundle);
    let (name, everyones) = (app.launcher.name.clone(), app.launcher.everyones);
    let mut question = Question::new(name, bundle.clone(), others, everyones);
    if app.is_developed() {
        let folder = app.launcher.developed.as_ref().map(|its| its.folder.as_str());
        let from_home = |folder| launchers::from_home(folder, &held.places().home);
        question = question.from_folder(folder.map_or_default(from_home));
    }
    let remove = Remove { desk: desk.clone(), app: id, question };
    // A press elsewhere leaves it, as the app may have a question first.
    let panel = dialog::panel(&held, screen, "remove", false);
    drop(held);
    cx.send(desk, DeskCommand::AsksToRemove(bundle.clone()));
    cx.open_window(Window::new(remove).panel(panel).unique(bundle));
}

/// The names of the apps of `bundle` but `id` that the menus list.
fn others(desk: &Desk, id: &str, bundle: &str) -> Vec<String> {
    let its = desk.apps().listed().map(|app| &app.launcher);
    let its = its.filter(|its| its.id != id && bundle_of(&its.id) == Some(bundle));
    its.map(|its| its.name.clone()).collect()
}

impl Remove {
    /// The windows of the bundle's apps.
    fn windows(&self) -> Vec<u64> {
        let desk = self.desk.get();
        let own = |id: &String| bundle_of(id) == Some(&self.question.bundle);
        let windows = desk.windows().iter().filter(|w| w.launcher.as_ref().is_some_and(own));
        windows.map(|window| window.id).collect()
    }

    /// Goes to `stage`, which the reader says.
    fn go_to(&mut self, stage: Stage, cx: &mut Cx<Remove>) {
        if let Some(said) = self.question.go_to(stage) {
            cx.announce(said);
        }
    }

    /// Has the app removed once it is closed, and until then asks its
    /// windows to close, if the person `asked` for it now.
    fn go_on(&mut self, asked: bool, cx: &mut Cx<Remove>) {
        let windows = self.windows();
        if windows.is_empty() {
            let Question { bundle, everyones, data, .. } = self.question.clone();
            cx.send(&self.desk, DeskCommand::Remove { bundle, everyones, data });
            self.go_to(Stage::Removes, cx);
            return;
        }
        if asked {
            windows.into_iter().for_each(|window| cx.ask_shell(ShellRequest::Close(window)));
            self.go_to(Stage::Closes, cx);
        }
    }

    /// Follows what came of removing it.
    fn follow(&mut self, cx: &mut Cx<Remove>) {
        let came = self.desk.get().removal(&self.question.bundle).cloned();
        match came {
            None => self.go_to(Stage::Removes, cx),
            Some(Err(why)) => self.go_to(Stage::Failed(why), cx),
            Some(Ok(())) => {
                cx.announce(self.question.done());
                cx.close_window();
            }
        }
    }
}

impl Component for Remove {
    type Command = RemoveCommand;

    fn view(&self) -> Element<RemoveCommand> {
        let desk = self.desk.get();
        let developed = self.question.developed.is_some();
        let go = self.question.button(RemoveCommand::Go { developed });
        let shown = dialog(
            &desk,
            Dialog {
                title: self.question.title(),
                picture: dialog::picture_of(&desk, &self.app),
                heading: self.question.heading(),
                says: self.question.says(RemoveCommand::Data),
                buttons: vec![button(RemoveCommand::Cancel).into_element(), go.initial_focus()],
                close: RemoveCommand::Cancel,
            },
        );
        let escape = Stroke { code: KeyCode::Escape, control: false, shift: false };
        strokes(vec![(escape, RemoveCommand::Cancel)], shown)
            .width(Length::Fill)
            .height(Length::Fill)
    }

    fn command_state(&self, command: &RemoveCommand) -> CommandState {
        match command {
            RemoveCommand::Go { .. } | RemoveCommand::Cancel => self.question.state(),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: RemoveCommand, cx: &mut Cx<Remove>) {
        match command {
            RemoveCommand::Data(data) => self.question.data = data,
            RemoveCommand::Go { .. } => self.go_on(true, cx),
            RemoveCommand::Cancel => cx.close_window(),
            RemoveCommand::Look => match self.question.stage {
                Stage::Asks => {}
                Stage::Closes => self.go_on(false, cx),
                Stage::Removes | Stage::Failed(_) => self.follow(cx),
            },
            RemoveCommand::Facts(facts) => self.question.facts = facts.ok(),
        }
    }

    fn start(&self, cx: &mut Cx<Remove>) {
        let (socket, bundle) =
            (self.desk.get().places().bundled.clone(), self.question.bundle.clone());
        cx.spawn_blocking(move || uninstall::facts(&socket, &bundle), RemoveCommand::Facts);
    }

    fn subscriptions(&self) -> Subscriptions<RemoveCommand> {
        subscriptions![changes(&self.desk, RemoveCommand::Look)]
    }
}
