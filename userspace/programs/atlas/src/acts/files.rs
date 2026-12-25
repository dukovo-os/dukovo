// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is done with files: cut, copy and paste, new, rename, to the Trash
//! and back, and for good. Each asks docd for the work; what comes of it is
//! in `work`.

use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use file_kit::content::Draft;
use file_kit::list::Item;
use file_kit::menus::made_templates_folder;
use file_kit::names::{self, Name};
use file_kit::paste::{self, Came, Paste, on_clipboard, path_of};
use file_kit::places::{Place, Where, has_trash};
use file_kit::work::{Asked, Then};
use file_work::join;
use file_work::plan::{Act, Item as Planned};

use crate::commands::{About, AtlasCommand, Said};
use crate::common::CommonCommand;
use crate::pane::Pane;
use crate::questions::{Question, Reply};
use crate::window::Atlas;

impl Atlas {
    /// Asks docd for `act` with `items`, from the pane in use.
    pub(crate) fn ask(&mut self, act: &Act, items: Vec<Planned>, cx: &mut Cx<Atlas>) {
        let asked = Asked::new(act, &items, self.used().place().clone());
        self.ask_for(asked, items, cx);
    }

    /// Asks docd for the work `asked` with `items`.
    pub(super) fn ask_for(&mut self, asked: Asked, items: Vec<Planned>, cx: &mut Cx<Atlas>) {
        let told = self.common.get().docd().act(asked.doing.act.clone(), items);
        self.follow_work(asked, told, cx);
    }

    /// What is chosen, as the items of a plan that go where `to` says.
    fn planned(&self, to: impl Fn(&Item) -> Option<String>) -> Vec<Planned> {
        let pane = self.used();
        let folder = pane.path().unwrap_or("/");
        pane.chosen_items().iter().map(|item| item.planned(folder, to(item))).collect()
    }

    /// The paths of what is chosen.
    pub(crate) fn chosen_paths(&self) -> Vec<String> {
        let pane = self.used();
        if let Some(place) = self.place_of(&About::Chosen) {
            return vec![place];
        }
        let folder = pane.path().unwrap_or("/");
        pane.chosen_items().iter().map(|item| item.path(folder)).collect()
    }

    /// The path of the folder in use, if something can be made there.
    fn folder(&self) -> Option<String> {
        match self.used().place() {
            Where::Folder(path) => Some(path.clone()),
            _ => None,
        }
    }

    pub(super) fn copy(&mut self, cut: bool, cx: &mut Cx<Atlas>) {
        let paths = self.chosen_paths();
        if paths.is_empty() {
            return;
        }
        cx.copy(on_clipboard(&paths, cut));
        let cut = if cut { paths } else { Vec::new() };
        cx.send(&self.common, CommonCommand::Cut(cut));
    }

    /// Copies the path of what `about` is about, or each path in a line of
    /// its own.
    pub(super) fn copy_path(&mut self, about: &About, cx: &mut Cx<Atlas>) {
        let paths = self.paths_of(about);
        let count = paths.len();
        cx.copy(ClipboardData::text(paths.join("\n")));
        cx.show_note(paste::path_copied(count));
    }

    /// Pastes into the folder in use, `as_links` or whole.
    pub(super) fn paste(&mut self, as_links: bool, cx: &mut Cx<Atlas>) {
        if let Some(folder) = self.folder() {
            Paste::read(folder, as_links, cx, AtlasCommand::Pasted);
        }
    }

    /// Pastes into the folder that is chosen.
    pub(super) fn paste_into_chosen(&mut self, cx: &mut Cx<Atlas>) {
        if let Some(folder) = self.chosen_paths().into_iter().next() {
            Paste::read(folder, false, cx, AtlasCommand::Pasted);
        }
    }

    /// What the clipboard holds is here.
    pub(crate) fn pasted(&mut self, came: Came, cx: &mut Cx<Atlas>) {
        let paste = match came {
            Came::Files(paste) => paste.taken(cx),
            Came::Content(content) => {
                content.draft(cx, AtlasCommand::Pasted);
                return;
            }
            Came::Draft { into, name, draft } => {
                self.make_of(&into, &name, draft, cx);
                return;
            }
            Came::Nothing => {
                cx.show_note(paste::nothing());
                return;
            }
            Came::NotKept(why) => {
                cx.show_note(paste::not_kept(why));
                return;
            }
        };
        if paste.act == Act::Move {
            cx.send(&self.common, CommonCommand::Cut(Vec::new()));
        }
        self.bring(&paste, cx);
    }

    /// Copies, moves or links files into a folder.
    pub(super) fn bring(&mut self, paste: &Paste, cx: &mut Cx<Atlas>) {
        let items = paste.items();
        if !items.is_empty() {
            self.ask(&paste.act, items, cx);
        }
    }

    /// Copies or moves what is chosen into the folder `into`.
    pub(super) fn send_to(&mut self, act: &Act, into: &str, cx: &mut Cx<Atlas>) {
        let to = |item: &Item| Some(join(into, &item.name));
        let items = self.planned(to);
        self.ask(act, items, cx);
    }

    /// The same into the folder at the other side.
    pub(super) fn send_beside(&mut self, act: &Act, cx: &mut Cx<Atlas>) {
        if let Some(into) = self.halves().other().and_then(Pane::path).map(str::to_owned) {
            self.send_to(act, &into, cx);
        }
    }

    /// Asks for the folder that what is chosen is copied or moved to.
    pub(super) fn ask_where(act: Act, cx: &mut Cx<Atlas>) {
        let title = match act {
            Act::Copy => t!("atlas-choose-copy"),
            Act::Move => t!("atlas-choose-move"),
            _ => t!("atlas-choose-put-back"),
        };
        cx.choose_folder(FolderRequest::new().title(title), move |folder| {
            AtlasCommand::SendTo(act, folder.as_ref().and_then(path_of))
        });
    }

    /// Copies of what is chosen beside it, with the next free name.
    pub(super) fn duplicate(&mut self, cx: &mut Cx<Atlas>) {
        self.make_beside(&Act::Copy, |item, _| item.name.to_string(), cx);
    }

    /// Links to what is chosen beside it.
    pub(super) fn make_links(&mut self, cx: &mut Cx<Atlas>) {
        self.make_beside(&Act::Link, |item, cx| cx.words(&names::link_to(&item.name)), cx);
    }

    fn make_beside(
        &mut self,
        act: &Act,
        name: impl Fn(&Item, &Cx<Atlas>) -> String,
        cx: &mut Cx<Atlas>,
    ) {
        // What was found goes beside itself, wherever that is.
        let own = self.used().own();
        let beside = |item: &Item| Some(join(own.folder_of(item)?, &name(item, cx)));
        let items = self.planned(beside).into_iter().filter(|item| item.to.is_some());
        let items = items.map(|item| Planned { free: true, ..item }).collect();
        self.ask(act, items, cx);
    }

    /// Makes a folder with a name that is free, to be named by the person.
    pub(super) fn new_folder(&mut self, cx: &mut Cx<Atlas>) {
        self.make_named(&Act::MakeFolder, "", &names::new_folder(), Then::Name, cx);
    }

    /// Makes a file as the template at `template` is, likewise.
    pub(super) fn new_from(&mut self, template: &str, cx: &mut Cx<Atlas>) {
        let found = self.common.get().templates().iter().find(|own| own.path == template).cloned();
        let Some(found) = found else { return };
        self.make_named(&Act::MakeFile, &found.path, &found.new_name(), Then::Name, cx);
    }

    /// Makes a folder and moves what is chosen into it.
    pub(super) fn new_folder_with_these(&mut self, cx: &mut Cx<Atlas>) {
        let these = Then::Fill(self.chosen_paths());
        self.make_named(&Act::MakeFolder, "", &names::new_folder(), these, cx);
    }

    /// Makes something in the folder in use, as what is at `from` is, with
    /// the first free name after `name`.
    fn make_named(&mut self, act: &Act, from: &str, name: &Text, then: Then, cx: &mut Cx<Atlas>) {
        let Some(folder) = self.folder() else { return };
        let to = join(&folder, &cx.words(name));
        let items = vec![Planned { free: true, ..Planned::going(from, to) }];
        let asked = Asked::new(act, &items, self.used().place().clone());
        self.ask_for(asked.followed_by(then), items, cx);
    }

    /// Makes the file `name` of `draft` in the folder `into`. The person
    /// gives it a name of their own where they see it.
    fn make_of(&mut self, into: &str, name: &Text, draft: Draft, cx: &mut Cx<Atlas>) {
        let then = if self.used().path() == Some(into) { Then::Name } else { Then::Rest };
        let to = join(into, &cx.words(name));
        let items = vec![Planned { free: true, ..Planned::going(draft.path(), to) }];
        let asked = Asked::new(&Act::MakeFile, &items, self.used().place().clone());
        self.ask_for(asked.followed_by(then).drafted(draft), items, cx);
    }

    /// Puts a copy of the file among the person's templates.
    pub(super) fn use_as_template(&mut self, cx: &mut Cx<Atlas>) {
        self.make_templates(|folder| AtlasCommand::SendTo(Act::Copy, Some(folder)), cx);
    }

    /// Opens the folder with the person's templates.
    pub(super) fn open_templates(&mut self, cx: &mut Cx<Atlas>) {
        let id = self.used().id();
        self.make_templates(
            move |folder| AtlasCommand::Pane(id, Said::Go(Where::Folder(folder))),
            cx,
        );
    }

    /// Makes the folder with the person's templates, unless they have one,
    /// and goes on with what `then` makes of its path.
    fn make_templates(
        &self,
        then: impl FnOnce(String) -> AtlasCommand + 'static,
        cx: &mut Cx<Atlas>,
    ) {
        let places = self.common.get().places().clone();
        cx.spawn_blocking(move || made_templates_folder(&places), then);
    }

    /// Opens the field for the name of the row that is chosen, or the sheet
    /// for the names of several.
    pub(super) fn rename(&mut self, cx: &mut Cx<Atlas>) {
        let chosen = self.used().chosen_items();
        match &chosen[..] {
            [] => {}
            [item] => {
                let path = item.path(self.used().path().unwrap_or("/"));
                let place = self.common.get().places().place(&path);
                if let Some(warning) = place.and_then(Place::before_renaming) {
                    let key = item.key.clone();
                    self.question = Some(Question::RenamePlace { warning, key });
                } else {
                    cx.edit_row(self.used().list(), item.key.clone());
                }
            }
            _ => self.rename_several(&chosen, cx),
        }
    }

    /// The row `key` of the pane in use was given the name `name`.
    pub(crate) fn renamed(&mut self, key: &Name, name: &str, cx: &mut Cx<Atlas>) {
        let pane = self.used();
        let Some(item) = pane.get(key) else { return };
        let Some(folder) = pane.own().folder_of(item) else { return };
        if *name != *item.name {
            let item = item.planned(folder, Some(join(folder, name)));
            self.ask(&Act::Rename, vec![item], cx);
        }
    }

    /// Moves what is chosen to the Trash, after a question if the person
    /// wants one.
    pub(super) fn trash(&mut self, cx: &mut Cx<Atlas>) {
        if self.chosen_app().is_some() {
            self.uninstall(cx);
        } else if *self.used().place() == Where::Trash {
            // What is there goes for good.
            self.ask_to_delete(cx);
        } else if self.used().path().is_some_and(|path| !has_trash(path)) {
            self.question = self.about_chosen(Reply::Delete);
        } else if self.common.get().files().ask_trash {
            self.ask_to_trash();
        } else {
            self.trash_now(cx);
        }
    }

    /// Asks whether what is chosen is to go to the Trash.
    pub(crate) fn ask_to_trash(&mut self) {
        self.question = self.about_chosen(Reply::Trash);
    }

    pub(crate) fn trash_now(&mut self, cx: &mut Cx<Atlas>) {
        self.on_rows(&Act::Trash, cx);
    }

    /// Asks whether what is chosen is to go for good.
    pub(super) fn ask_to_delete(&mut self, cx: &mut Cx<Atlas>) {
        if self.chosen_app().is_some() {
            self.uninstall(cx);
        } else {
            self.question = self.about_chosen(Reply::Delete);
        }
    }

    pub(crate) fn delete_now(&mut self, cx: &mut Cx<Atlas>) {
        self.on_rows(&Act::Delete, cx);
    }

    /// Puts back what is chosen in the Trash.
    pub(super) fn put_back(&mut self, cx: &mut Cx<Atlas>) {
        match self.used().was() {
            Some(was) => self.return_chosen(was, cx),
            None => self.on_rows(&Act::PutBack, cx),
        }
    }

    /// Puts the folder back that was thrown away while it is shown. It shows
    /// again by itself then.
    pub(crate) fn put_folder_back(&mut self, cx: &mut Cx<Atlas>) {
        let pane = self.used();
        if let Some(thrown) = pane.thrown() {
            let items = vec![thrown.planned()];
            let asked = Asked::new(&Act::PutBack, &items, pane.place().clone());
            self.ask_for(asked, items, cx);
        }
    }

    fn about_chosen(&self, reply: Reply) -> Option<Question> {
        let chosen = self.used().chosen_items();
        let first = chosen.first()?.name.clone();
        let has_trash = self.used().path().is_none_or(has_trash);
        Some(Question::Chosen { reply, count: chosen.len() as u64, first, has_trash })
    }

    /// Does `act` with the rows that are chosen.
    fn on_rows(&mut self, act: &Act, cx: &mut Cx<Atlas>) {
        let rows = self.used().chosen().keys().to_vec();
        let items = self.planned(|_| None);
        if !items.is_empty() {
            let asked = Asked::new(act, &items, self.used().place().clone());
            self.ask_for(asked.of_rows(rows), items, cx);
        }
    }

    /// The folder was chosen that what is chosen goes to.
    pub(crate) fn send_there(&mut self, act: &Act, folder: Option<String>, cx: &mut Cx<Atlas>) {
        if let Some(folder) = folder {
            self.send_to(act, &folder, cx);
        }
    }
}
