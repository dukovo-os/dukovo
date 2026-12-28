// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chose in Settings for the documents of every app: when
//! they are saved, and the paper they print on (documents.json(5)).
//!
//! docd(8) says it, since a confined app cannot read that file. An app with
//! documents asks as its first window opens and again each time the person
//! comes back to it, as they do from Settings. With the same visit docd has
//! the list of what was never saved, and says what the person deleted of it.

use std::sync::Arc;

use file_work::apps::{Paper as Chose, Saves, Settings};

use super::drafts::{Drafts, Tells};
use super::open::Manner;
use crate::command::Attributes;
use crate::cx::ModelCx;
use crate::print::Paper;
use crate::recording::kept::{own_by_serde, own_commands};
use crate::subscription::{Delivery, What};
use crate::{Commands, Model, ModelCommands, Subscription, Subscriptions, SystemEvent, context};

/// What the person chose, as far as it is known: until docd answers, and
/// where there is none, what is as built.
#[derive(Default)]
pub(crate) struct Chosen(Settings);

impl Chosen {
    /// How documents are saved.
    pub(super) fn manner(&self) -> Manner {
        Manner { in_place: self.0.saves == Saves::ByItself, on_leaving: self.0.when_leaving }
    }

    /// The paper, if they chose one.
    pub(crate) fn paper(&self) -> Option<Paper> {
        self.0.paper.map(paper)
    }
}

own_by_serde!(Settings);

/// The paper that `chose` names.
pub(crate) fn paper(chose: Chose) -> Paper {
    match chose {
        Chose::Letter => Paper::LETTER,
        Chose::A4 => Paper::A4,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ChosenCmd {
    /// docd is to be asked.
    Ask,
    /// It said this; nothing where there is none.
    Came(Option<Settings>),
}

impl Commands for ChosenCmd {
    own_commands! {
        "dukui-documents.ask" => Ask,
        "dukui-documents.came" => Came(settings),
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }
}

impl ModelCommands for ChosenCmd {
    type Model = Chosen;
}

impl Model for Chosen {
    type Command = ChosenCmd;

    fn run(&mut self, command: ChosenCmd, cx: &mut ModelCx<Chosen>) {
        match command {
            ChosenCmd::Ask => {
                let Some(keeper) = context::desk().and_then(|desk| desk.kept_by()) else { return };
                let drafts = context::folders().map(|folders| Drafts::of(&folders.data));
                let tells = drafts.map(|drafts| Tells { drafts, keeper: Arc::clone(&keeper) });
                let ask = move || {
                    tells.iter().for_each(Tells::tell);
                    keeper.settings()
                };
                cx.spawn_blocking(ask, ChosenCmd::Came).latest("ask");
            }
            ChosenCmd::Came(settings) => self.0 = settings.unwrap_or(self.0),
        }
    }

    fn subscriptions(&self) -> Subscriptions<ChosenCmd> {
        let comes_back = Subscription::new(What::System, |delivery| {
            let returned = matches!(delivery, Delivery::System(SystemEvent::Returned));
            returned.then_some(ChosenCmd::Ask)
        });
        Subscriptions::none().add(Some(comes_back))
    }
}
