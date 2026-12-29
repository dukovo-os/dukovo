// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Screen capture: where pictures of the screen go, and how the bar that
//! Print opens begins and marks. windowd(1) takes the pictures and reads the
//! keys; the gear on the bar opens this page.

use std::path::Path;

use dukui::prelude::*;
use dukui::{Attributes, Truncate};
use serde_json::json;

use super::wallpaper::path_of;
use super::{Group, Page};
use crate::change::Edit;
use crate::key::Key::{self, Windows};
use crate::rows::{Row, choice, link, note, own, switch};
use crate::store::{Store, StoreCommand};

const FOLDER: Key = Windows("picture_folder");

/// How wide the folder's path is at the most, which is cut in its middle.
const PATH: f64 = 300.0;

pub(super) const PAGE: Page = Page {
    id: "screen-capture",
    group: Group::Apps,
    title: || t!("screen-capture"),
    words: || t!("screen-capture-words"),
    rows,
    ..Page::PLAIN
};

fn rows() -> Vec<Row> {
    let begins = [("false", t!("shot-an-area")), ("true", t!("shot-as-last"))];
    vec![
        note(t!("screen-capture-note")),
        own("picture-folder", [FOLDER], Saved::new)
            .label(t!("shot-folder"))
            .words(t!("shot-folder"))
            .words(t!("shot-folder-words")),
        choice(Windows("picture_as_last"), t!("shot-begins"), begins).across(),
        switch(Windows("picture_stays"), t!("shot-stays")).label(t!("shot-area")),
        note(t!("shot-stays-note")).beside(),
        switch(Windows("picture_shadow"), t!("shot-shadow")).label(t!("shot-window")),
        switch(Windows("picture_pointer"), t!("shot-pointer")).label(t!("shot-pointer-label")),
        link(Some(t!("shot-keys")), t!("shortcuts"), "shortcuts"),
    ]
}

#[derive(Clone, Debug, PartialEq)]
enum SavedCommand {
    /// The person is to choose another folder.
    Choose,
    /// The folder that was chosen, if one was.
    Chosen(Option<FileRef>),
}

impl Commands for SavedCommand {
    fn id(&self) -> &'static str {
        match self {
            SavedCommand::Choose => "screen-capture.choose",
            SavedCommand::Chosen(_) => "screen-capture.chosen",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SavedCommand::Choose => Attributes::new(),
            SavedCommand::Chosen(_) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        (*self == SavedCommand::Choose).then(|| t!("own-choose"))
    }
}

/// The folder that pictures are saved in, with a button for another.
struct Saved {
    store: Shared<Store>,
}

impl Saved {
    fn new(store: Shared<Store>) -> Saved {
        Saved { store }
    }
}

/// `path`, which begins with a slash, as windowd.json(5) has a folder: from
/// `~/` where it is in `home`, so that the setting is good for a home folder
/// that is elsewhere. The home folder itself stays as it is, since the file
/// has no word for it.
fn kept(path: String, home: &Path) -> String {
    let below = Path::new(&path).strip_prefix(home).ok();
    match below.and_then(Path::to_str).filter(|below| !below.is_empty()) {
        Some(below) => format!("~/{below}"),
        None => path,
    }
}

impl Component for Saved {
    type Command = SavedCommand;

    fn view(&self) -> Element<SavedCommand> {
        let value = self.store.get().value(FOLDER);
        let folder = value.as_str().unwrap_or_default();
        let path = text(Text::data(folder)).truncate(Truncate::Middle).max_width(PATH);
        row![path, button(SavedCommand::Choose)].spacing(12.0).align(Align::Center)
    }

    fn command_state(&self, _: &SavedCommand) -> CommandState {
        if self.store.get().is_fixed(FOLDER) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: SavedCommand, cx: &mut Cx<Saved>) {
        match command {
            SavedCommand::Choose => {
                let request = FolderRequest::new().title(t!("shot-folder-title"));
                cx.choose_folder(request, SavedCommand::Chosen);
            }
            SavedCommand::Chosen(None) => {}
            SavedCommand::Chosen(Some(folder)) => match path_of(&folder) {
                Some(path) => {
                    let value = json!(kept(path, self.store.get().home()));
                    cx.send(
                        &self.store,
                        StoreCommand::Edit(FOLDER, Edit::new(move |_| value.clone())),
                    );
                }
                None => drop(cx.show_note(t!("slide-unnamed"))),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_in_the_home_folder_is_kept_from_there_and_another_from_the_root() {
        let home = Path::new("/users/kim");
        assert_eq!(kept("/users/kim/work/shots".into(), home), "~/work/shots");
        for path in ["/users/kim", "/users/kimberly/shots", "/drives/stick"] {
            assert_eq!(kept(path.into(), home), path);
        }
    }
}
