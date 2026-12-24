// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the dialog that uninstalls an app holds and says.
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
        Question { name, bundle, others, everyones, data, facts: None, stage }
    }

    /// The dialog's title, and what its button is called.
    #[must_use]
    pub fn title() -> Text {
        t!("uninstall")
    }

    /// What it asks.
    #[must_use]
    pub fn heading(&self) -> Text {
        t!("uninstall-asks", app = Text::data(&self.name))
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
        let size = self.facts.as_ref().map(|facts| {
            text(t!("uninstall-takes", size = format::bytes(facts.size))).caption().into_element()
        });
        let others = (!self.others.is_empty()).then(|| {
            let apps = Text::data(&self.others.join(", "));
            text(t!("uninstall-others", apps = apps)).into_element()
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
        go.content(row![shield, text(Question::title())].spacing(6.0).align(Align::Center))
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
