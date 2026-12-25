// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the dialog that uninstalls an app, or removes one that runs from its
//! developer's folder, holds and says.
//!
//! An app that is open closes first, and nothing is removed before it has:
//! its question about unsaved work is the person's to answer, for as long as
//! they take. The dialog's buttons stay where they are from first to last,
//! so that the second press of a double click never means something else.

use dukui::prelude::*;
use dukui::{Button, Commands, format, icon};

use crate::bundled::{Data, Facts};

/// How far it is.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// It asks.
    Asks,
    /// The app is to close first.
    Closes,
    /// It is being removed, which cannot be called off once bundled was
    /// asked.
    Removes,
    /// It was not removed, and why.
    Failed(Text),
}

/// The question whether an app is to be uninstalled.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    /// What people call the app.
    pub name: String,
    /// Its bundle's ID.
    pub bundle: String,
    /// The names of the bundle's other apps, which go with it.
    pub others: Vec<String>,
    /// Whether it is installed for everyone.
    pub everyones: bool,
    /// The folder it runs from, if it was not installed: empty where that is
    /// not known.
    pub developed: Option<String>,
    /// What becomes of the person's settings and data.
    pub data: Data,
    /// What bundled knows of it, once it said so.
    pub facts: Option<Facts>,
    /// How far it is.
    pub stage: Stage,
}

/// That the app called `name` was removed.
#[must_use]
pub fn was_removed(name: &str) -> Text {
    t!("uninstall-done", app = Text::data(name))
}

impl Question {
    /// The question as it is asked first: the person's data stays unless
    /// they say otherwise.
    #[must_use]
    pub fn new(name: String, bundle: String, others: Vec<String>, everyones: bool) -> Question {
        let (data, stage) = (Data::Keep, Stage::Asks);
        Question { name, bundle, others, everyones, developed: None, data, facts: None, stage }
    }

    /// The question for an app that runs from its developer's `folder`, as
    /// people read it, or from one that is not known if it is empty. The
    /// folder stays, and bundled keeps nothing else of such an app.
    #[must_use]
    pub fn from_folder(self, folder: String) -> Question {
        Question { developed: Some(folder), data: Data::Delete, ..self }
    }

    /// The dialog's title.
    #[must_use]
    pub fn title(&self) -> Text {
        if self.developed.is_some() { t!("uninstall-developed") } else { t!("uninstall") }
    }

    /// What the button is called that uninstalls an app, or removes one that
    /// is `developed`.
    #[must_use]
    pub fn button_label(developed: bool) -> Text {
        if developed { t!("uninstall-developed-go") } else { t!("uninstall") }
    }

    /// What it asks.
    #[must_use]
    pub fn heading(&self) -> Text {
        let app = Text::data(&self.name);
        if self.developed.is_some() {
            t!("uninstall-developed-asks", app = app)
        } else {
            t!("uninstall-asks", app = app)
        }
    }

    /// Goes to `stage`; what a screen reader is to say then, if that is
    /// something new.
    pub fn go_to(&mut self, stage: Stage) -> Option<Text> {
        if self.stage == stage {
            return None;
        }
        self.stage = stage;
        self.said()
    }

    /// What it says of how far it is, once it no longer only asks.
    fn said(&self) -> Option<Text> {
        match &self.stage {
            Stage::Asks => None,
            Stage::Closes => Some(t!("uninstall-open", app = Text::data(&self.name))),
            Stage::Removes if self.everyones => Some(t!("uninstall-password")),
            Stage::Removes => Some(t!("uninstall-removing")),
            Stage::Failed(why) => Some(why.clone()),
        }
    }

    /// What a screen reader says once the app is gone.
    #[must_use]
    pub fn done(&self) -> Text {
        was_removed(&self.name)
    }

    /// What it says under [`heading`](Question::heading), with the choice
    /// that sends the command `data` makes.
    #[must_use]
    pub fn says<C>(&self, data: impl Fn(Data) -> C) -> Vec<Element<C>>
    where
        C: Commands + SetsValue<Data>,
    {
        if let Some(said) = self.said() {
            return vec![text(said).into_element()];
        }
        let others = (!self.others.is_empty()).then(|| {
            let apps = Text::data(&self.others.join(", "));
            text(t!("uninstall-others", apps = apps)).into_element()
        });
        if let Some(folder) = &self.developed {
            return others.into_iter().chain(self.says_of_developed(folder)).collect();
        }
        let size = self.facts.as_ref().map(|facts| {
            text(t!("uninstall-takes", size = format::bytes(facts.size))).caption().into_element()
        });
        let again = self.facts.as_ref().filter(|facts| facts.in_catalog).map(|_| {
            let bundle = Text::data(&self.bundle);
            text(t!("uninstall-again", bundle = bundle)).caption().into_element()
        });
        let data = if self.everyones {
            text(t!("uninstall-everyones")).into_element()
        } else {
            choice(self.data, data).radio().into_element()
        };
        [others, size, Some(data), again].into_iter().flatten().collect()
    }

    /// What goes with an app that runs from its developer's `folder`, and
    /// what stays.
    fn says_of_developed<C: Commands>(&self, folder: &str) -> [Element<C>; 2] {
        let goes = match self.facts.as_ref().and_then(|facts| facts.data) {
            Some(size) => t!("uninstall-developed-goes", size = format::bytes(size)),
            None => t!("uninstall-developed-goes-unmeasured"),
        };
        let stays = if folder.is_empty() {
            t!("uninstall-developed-stays-somewhere")
        } else {
            t!("uninstall-developed-stays", folder = Text::data(folder))
        };
        [goes, stays].map(|said| text(said).into_element())
    }

    /// The button that uninstalls it by the command `go`, with the shield
    /// when an administrator is asked.
    #[must_use]
    pub fn button<C: Commands>(&self, go: C) -> Button<C, C> {
        let go = button(go).primary();
        if !self.everyones {
            return go;
        }
        let shield =
            icon::decorative("shield").width(Length::Fixed(16.0)).height(Length::Fixed(16.0));
        go.content(
            row![shield, text(Question::button_label(false))].spacing(6.0).align(Align::Center),
        )
    }

    /// What the choice of the data is called.
    #[must_use]
    pub fn data_label() -> Text {
        t!("uninstall-data")
    }

    /// Whether the dialog's commands can be used, and why not.
    #[must_use]
    pub fn state(&self) -> CommandState {
        if self.stage == Stage::Removes {
            CommandState::unavailable(t!("uninstall-removing"))
        } else {
            CommandState::available()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(everyones: bool) -> Question {
        Question::new("Meander".into(), "org.dukovo.meander".into(), Vec::new(), everyones)
    }

    fn english(text: Option<&Text>) -> String {
        let text = text.map_or_default(Text::in_english);
        text.replace(['\u{2068}', '\u{2069}'], "")
    }

    #[test]
    fn each_stage_is_said_once() {
        let mut question = question(false);
        assert_eq!(english(Some(&question.heading())), "Uninstall Meander?");
        assert_eq!(question.go_to(Stage::Asks), None);
        let said = question.go_to(Stage::Closes);
        let open = "Meander is still open. It is removed once you have closed it.";
        assert_eq!(english(said.as_ref()), open);
        assert_eq!(question.go_to(Stage::Closes), None);
        assert_eq!(english(question.go_to(Stage::Removes).as_ref()), "Removing it…");
        let failed = question.go_to(Stage::Failed(Text::data("it is in use")));
        assert_eq!(english(failed.as_ref()), "it is in use");
        assert_eq!(english(Some(&question.done())), "Meander was removed");
    }

    #[test]
    fn an_app_in_the_making_is_removed_with_its_data_and_not_uninstalled() {
        let question = question(false).from_folder("~/meander".into());
        assert_eq!(question.data, Data::Delete);
        assert_eq!(english(Some(&question.title())), "Remove");
        assert_eq!(english(Some(&question.heading())), "Remove Meander?");
        assert_eq!(english(Some(&Question::button_label(true))), "Remove it");
    }

    #[test]
    fn an_administrator_is_asked_for_what_everyone_has() {
        let mut question = question(true);
        let said = question.go_to(Stage::Removes);
        assert_eq!(english(said.as_ref()), "An administrator's password is asked for first.");
    }

    #[test]
    fn it_is_called_off_only_before_it_is_being_removed() {
        let mut question = question(false);
        for (stage, can) in [
            (Stage::Asks, true),
            (Stage::Closes, true),
            (Stage::Removes, false),
            (Stage::Failed(Text::data("why")), true),
        ] {
            question.go_to(stage);
            assert_eq!(question.state() == CommandState::available(), can, "{question:?}");
        }
    }
}
