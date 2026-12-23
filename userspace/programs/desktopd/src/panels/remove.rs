// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The dialog that uninstalls an app, or removes one that runs from its
//! developer's folder, which stays. An app that is open is asked to close
//! first, as its window's close button asks it, and nothing is removed
//! before it has: its question about unsaved work is the person's to
//! answer, for as long as they take.
//!
//! The desk removes it, and not the dialog, which goes when its screen
//! does. The dialog's buttons stay where they are from first to last, so
//! that the second press of a double click never means something else.

use dukui::prelude::*;
use dukui::shell::{ScreenId, ShellRequest};
use dukui::widget::KeyCode;
use dukui::{Attributes, CommandState, Commands, icon};

use super::dialog::{self, Dialog, dialog};
use crate::desk::{Desk, DeskCommand};
use crate::look::{Stroke, strokes};
use crate::uninstall::{self, Data, Facts};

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
            RemoveCommand::Data(_) => Some(t!("data-asks")),
            RemoveCommand::Go { developed: true } => Some(t!("remove-it")),
            RemoveCommand::Go { developed: false } => Some(t!("uninstall")),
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

/// How far it is.
#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// It asks.
    Asks,
    /// The app is to close first.
    Closes,
    /// It is being removed.
    Removes,
    /// It was not removed, and why.
    Failed(Text),
}

/// The dialog while it is open.
struct Remove {
    desk: Shared<Desk>,
    /// The launcher's ID, and its bundle's.
    app: String,
    bundle: String,
    name: String,
    /// The names of the bundle's other apps, which go with it.
    others: Vec<String>,
    /// Whether it is installed for everyone.
    everyones: bool,
    /// The folder it runs from, if it was not installed: empty where that is
    /// not known.
    developed: Option<String>,
    data: Data,
    facts: Option<Facts>,
    stage: Stage,
}

/// Opens the dialog for the app `id` on `screen`, if it is a bundle's.
pub(super) fn open<T: Component>(
    id: String,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let held = desk.get();
    let Some(bundle) = uninstall::bundle_of(&id).map(str::to_owned) else { return };
    let Some(app) = held.apps().get(&id) else { return };
    let folder = app.launcher.developed.as_ref().map(|its| its.folder.as_str());
    let from_home = |folder| launchers::from_home(folder, &held.places().home);
    let developed = app.is_developed().then(|| folder.map(from_home).unwrap_or_default());
    let remove = Remove {
        desk: desk.clone(),
        name: app.launcher.name.clone(),
        others: others(&held, &id, &bundle),
        everyones: app.launcher.everyones,
        app: id,
        bundle: bundle.clone(),
        // Of an app in the making, bundled keeps nothing.
        data: if developed.is_some() { Data::Delete } else { Data::Keep },
        developed,
        facts: None,
        stage: Stage::Asks,
    };
    // A press elsewhere leaves it, as the app may have a question first.
    let panel = dialog::panel(&held, screen, "remove", false);
    drop(held);
    cx.send(desk, DeskCommand::AsksToRemove(bundle.clone()));
    cx.open_window(Window::new(remove).panel(panel).unique(bundle));
}

/// The names of the apps of `bundle` but `id` that the menus list.
fn others(desk: &Desk, id: &str, bundle: &str) -> Vec<String> {
    let its = desk.apps().listed().map(|app| &app.launcher);
    let its = its.filter(|its| its.id != id && uninstall::bundle_of(&its.id) == Some(bundle));
    its.map(|its| its.name.clone()).collect()
}

impl Remove {
    /// The windows of the bundle's apps.
    fn windows(&self) -> Vec<u64> {
        let desk = self.desk.get();
        let own = |id: &String| uninstall::bundle_of(id) == Some(&self.bundle);
        let windows = desk.windows().iter().filter(|w| w.launcher.as_ref().is_some_and(own));
        windows.map(|window| window.id).collect()
    }

    /// Goes to `stage`, which the reader says.
    fn go_to(&mut self, stage: Stage, cx: &mut Cx<Remove>) {
        if self.stage != stage {
            self.stage = stage;
            if let Some(said) = self.said() {
                cx.announce(said);
            }
        }
    }

    /// Has the app removed once it is closed, and until then asks its
    /// windows to close, if the person `asked` for it now.
    fn go_on(&mut self, asked: bool, cx: &mut Cx<Remove>) {
        let windows = self.windows();
        if windows.is_empty() {
            let (bundle, data, everyones) = (self.bundle.clone(), self.data, self.everyones);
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
        let came = self.desk.get().removal(&self.bundle).cloned();
        match came {
            None => self.go_to(Stage::Removes, cx),
            Some(Err(why)) => self.go_to(Stage::Failed(why), cx),
            Some(Ok(())) => {
                cx.announce(t!("removed", app = Text::data(&self.name)));
                cx.close_window();
            }
        }
    }

    /// What it says of how far it is, once it no longer only asks.
    fn said(&self) -> Option<Text> {
        match &self.stage {
            Stage::Asks => None,
            Stage::Closes => Some(t!("still-open", app = Text::data(&self.name))),
            Stage::Removes if self.everyones => Some(t!("administrator-asked")),
            Stage::Removes => Some(t!("removing")),
            Stage::Failed(why) => Some(why.clone()),
        }
    }

    /// What it says, under what it asks.
    fn says(&self) -> Vec<Element<RemoveCommand>> {
        if let Some(said) = self.said() {
            return vec![text(said).into_element()];
        }
        let others = (!self.others.is_empty()).then(|| {
            text(t!("others-go", apps = Text::data(&self.others.join(", ")))).into_element()
        });
        if let Some(folder) = &self.developed {
            return others.into_iter().chain(self.says_of_developed(folder)).collect();
        }
        let size = self.facts.as_ref().map(|facts| {
            text(t!("app-takes", size = format::bytes(facts.size))).caption().into_element()
        });
        let again =
            self.facts.as_ref().filter(|facts| facts.in_catalog).map(|_| {
                text(t!("again", bundle = Text::data(&self.bundle))).caption().into_element()
            });
        let data = if self.everyones {
            text(t!("everyones-goes")).into_element()
        } else {
            choice(self.data, RemoveCommand::Data).radio().into_element()
        };
        [others, size, Some(data), again].into_iter().flatten().collect()
    }

    /// What goes with an app that runs from its developer's `folder`, and
    /// what stays.
    fn says_of_developed(&self, folder: &str) -> [Element<RemoveCommand>; 2] {
        let goes = match self.facts.as_ref().and_then(|facts| facts.data) {
            Some(size) => t!("developed-goes", size = format::bytes(size)),
            None => t!("developed-goes-unmeasured"),
        };
        let stays = if folder.is_empty() {
            t!("developed-stays-somewhere")
        } else {
            t!("developed-stays", folder = Text::data(folder))
        };
        [goes, stays].map(|said| text(said).into_element())
    }
}

impl Component for Remove {
    type Command = RemoveCommand;

    fn view(&self) -> Element<RemoveCommand> {
        let desk = self.desk.get();
        let developed = self.developed.is_some();
        let go = button(RemoveCommand::Go { developed }).primary();
        let go = if self.everyones {
            let shield =
                icon::decorative("shield").width(Length::Fixed(16.0)).height(Length::Fixed(16.0));
            go.content(row![shield, text(t!("uninstall"))].spacing(6.0).align(Align::Center))
        } else {
            go
        };
        let shown = dialog(
            &desk,
            Dialog {
                title: if developed { t!("remove") } else { t!("uninstall") },
                picture: dialog::picture_of(&desk, &self.app),
                heading: if developed {
                    t!("remove-developed-asks", app = Text::data(&self.name))
                } else {
                    t!("uninstall-asks", app = Text::data(&self.name))
                },
                says: self.says(),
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
            // It cannot be called off once bundled was asked.
            RemoveCommand::Go { .. } | RemoveCommand::Cancel if self.stage == Stage::Removes => {
                CommandState::unavailable(t!("removing"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: RemoveCommand, cx: &mut Cx<Remove>) {
        match command {
            RemoveCommand::Data(data) => self.data = data,
            RemoveCommand::Go { .. } => self.go_on(true, cx),
            RemoveCommand::Cancel => cx.close_window(),
            RemoveCommand::Look => match self.stage {
                Stage::Asks => {}
                Stage::Closes => self.go_on(false, cx),
                Stage::Removes | Stage::Failed(_) => self.follow(cx),
            },
            RemoveCommand::Facts(facts) => self.facts = facts.ok(),
        }
    }

    fn start(&self, cx: &mut Cx<Remove>) {
        let (socket, bundle) = (self.desk.get().places().bundled.clone(), self.bundle.clone());
        cx.spawn_blocking(move || uninstall::facts(&socket, &bundle), RemoveCommand::Facts);
    }

    fn subscriptions(&self) -> Subscriptions<RemoveCommand> {
        subscriptions![changes(&self.desk, RemoveCommand::Look)]
    }
}
