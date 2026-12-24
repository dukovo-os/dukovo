// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a new window of Atlas opens on: the home, the drives, the folder
//! that was open last, or a folder that the person chooses.

use std::path::Path;

use dukui::Attributes;
use dukui::prelude::*;
use file_kit::places;
use serde_json::json;
use settings_file::files::OpenAt;

use crate::change::Edit;
use crate::key::Key::{self, Files};
use crate::pages::wallpaper::path_of;
use crate::rows::COMBO;
use crate::store::{Store, StoreCommand};

/// What it changes.
pub(super) const KEY: Key = Files("open_at");

/// The line that asks for a folder. No path is like it.
const ASK: &str = "choose";

/// What is done with it.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum OpensCommand {
    /// A word of the setting, a folder's path, or [`ASK`].
    At(String),
    /// The folder that was asked for.
    Folder(Option<FileRef>),
}

impl Commands for OpensCommand {
    fn id(&self) -> &'static str {
        match self {
            OpensCommand::At(_) => "atlas.open-at",
            OpensCommand::Folder(_) => "atlas.open-at-folder",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            OpensCommand::At(_) => Attributes::new(),
            OpensCommand::Folder(_) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        matches!(self, OpensCommand::At(_)).then(|| t!("open-at"))
    }
}

impl SetsValue<String> for OpensCommand {
    fn with_value(self, value: String) -> OpensCommand {
        match self {
            OpensCommand::At(_) => OpensCommand::At(value),
            other @ OpensCommand::Folder(_) => other,
        }
    }
}

/// The choice.
pub(super) struct Opens {
    store: Shared<Store>,
}

impl Opens {
    pub(super) fn new(store: Shared<Store>) -> Opens {
        Opens { store }
    }

    fn set(&self, word: String, cx: &mut Cx<Opens>) {
        let edit = Edit::new(move |_| json!(word));
        cx.send(&self.store, StoreCommand::Edit(KEY, edit));
    }
}

/// What the line `word` is called.
fn words(word: &str) -> Text {
    match word {
        "home" => t!("open-at-home"),
        "computer" => places::computer(),
        "last" => t!("open-at-last"),
        ASK => t!("open-at-choose"),
        path => Text::data(path),
    }
}

impl Component for Opens {
    type Command = OpensCommand;

    fn view(&self) -> Element<OpensCommand> {
        let now = self.store.get().files().open_at.clone();
        let chosen = matches!(now, OpenAt::Folder(_)).then(|| now.word().to_owned());
        let built = [OpenAt::Home, OpenAt::Computer, OpenAt::Last];
        let of = built.iter().map(|at| at.word().to_owned()).chain(chosen);
        dukui::choice(now.word().to_owned(), OpensCommand::At)
            .of(of.chain([ASK.to_owned()]))
            .label(|word: &String| words(word))
            .combo()
            .accessible_name(t!("open-at"))
            .width(Length::Fixed(COMBO))
    }

    fn command_state(&self, _: &OpensCommand) -> CommandState {
        if self.store.get().is_fixed(KEY) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: OpensCommand, cx: &mut Cx<Opens>) {
        match command {
            OpensCommand::At(word) if word == ASK => {
                let request = FolderRequest::new().title(t!("open-at-title"));
                cx.choose_folder(request, OpensCommand::Folder);
            }
            OpensCommand::At(word) => self.set(word, cx),
            OpensCommand::Folder(Some(folder)) => match path_of(&folder) {
                // The home by its name goes on being the home.
                Some(path) if Path::new(&path) == self.store.get().home() => {
                    self.set(OpenAt::Home.word().to_owned(), cx);
                }
                Some(path) => self.set(path, cx),
                None => {
                    cx.show_note(t!("slide-unnamed"));
                }
            },
            OpensCommand::Folder(None) => {}
        }
    }
}
