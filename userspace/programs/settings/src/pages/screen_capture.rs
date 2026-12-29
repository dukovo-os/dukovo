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
use crate::ai::Ai;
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
            .words(t!("shot-folder-words"))
            .ai(Ai::Read),
        choice(Windows("picture_as_last"), t!("shot-begins"), begins).across().ai(Ai::Change),
        switch(Windows("picture_stays"), t!("shot-stays")).label(t!("shot-area")).ai(Ai::Change),
        note(t!("shot-stays-note")).beside(),
        switch(Windows("picture_shadow"), t!("shot-shadow"))
            .label(t!("shot-window"))
            .ai(Ai::Change),
        switch(Windows("picture_pointer"), t!("shot-pointer"))
            .label(t!("shot-pointer-label"))
            .ai(Ai::Change),
        link(Some(t!("shot-keys")), t!("shortcuts"), "shortcuts"),
    ]
}

#[derive(Clone, Debug, PartialEq)]
enum SavedCommand {
    /// The person is to choose another folder.
    Choose,
    /// The folder that was chosen, if one was.
    Chosen(Option<FileRef>),
    /// This folder, as the setting has it, is there or is gone.
    Looked(String, bool),
}

impl Commands for SavedCommand {
    fn id(&self) -> &'static str {
        match self {
            SavedCommand::Choose => "screen-capture.choose",
            SavedCommand::Chosen(_) => "screen-capture.chosen",
            SavedCommand::Looked(..) => "screen-capture.looked",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            SavedCommand::Choose => Attributes::new(),
            SavedCommand::Chosen(_) | SavedCommand::Looked(..) => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        (*self == SavedCommand::Choose).then(|| t!("own-choose"))
    }
}

/// The folder that pictures are saved in, with a button for another.
struct Saved {
    store: Shared<Store>,
    /// The folder of the setting, if it was gone when it was looked for.
    gone: Option<String>,
}

impl Saved {
    fn new(store: Shared<Store>) -> Saved {
        Saved { store, gone: None }
    }

    /// Looks whether `folder`, as the setting has it, is there: on a thread, as
    /// one on another computer may take its time. One in the person's home
    /// folder is made as the first picture is saved, and is not looked for.
    fn look(folder: String, cx: &mut Cx<Saved>) {
        if folder.starts_with('/') {
            let look = move || {
                let is_gone = !Path::new(&folder).is_dir();
                (folder, is_gone)
            };
            cx.spawn_blocking(look, |(folder, is_gone)| SavedCommand::Looked(folder, is_gone));
        }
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
        let gone = (self.gone.as_deref() == Some(folder))
            .then(|| text(t!("shot-folder-gone")).caption().into_element());
        let button = button(SavedCommand::Choose).description(Text::data(folder));
        let line = row![path, button].spacing(12.0).align(Align::Center);
        col![line, gone].spacing(Space::Tight)
    }

    fn start(&self, cx: &mut Cx<Saved>) {
        if let Some(folder) = self.store.get().value(FOLDER).as_str() {
            Saved::look(folder.to_owned(), cx);
        }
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
            SavedCommand::Looked(folder, is_gone) => self.gone = is_gone.then_some(folder),
            SavedCommand::Chosen(Some(folder)) => match path_of(&folder) {
                Some(path) => {
                    let folder = kept(path, self.store.get().home());
                    let value = json!(folder);
                    Saved::look(folder, cx);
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
