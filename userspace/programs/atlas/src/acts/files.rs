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
use crate::held::Held;
use crate::pane::Pane;
use crate::questions::{Question, Reply, SharesEnded};
use crate::window::Atlas;

impl Atlas {
    /// Asks docd for `act` with `items`, from the pane in use.
    pub(crate) fn ask(&mut self, act: &Act, items: Vec<Planned>, cx: &mut Cx<Atlas>) {
        let asked = Asked::new(act, &items, self.used().place().clone());
        self.ask_for(asked, items, cx);
    }

    /// Asks docd for the work `asked` with `items`.
    pub(crate) fn ask_for(&mut self, asked: Asked, items: Vec<Planned>, cx: &mut Cx<Atlas>) {
        let act = &asked.doing.act;
        let shares = SharesEnded::by(act, &items, self.common.get().shares_file());
        match shares {
            Some(shares) => {
                let asked = Box::new(asked);
                self.asks(Question::SharesEnd { asked, items, shares });
            }
            None => self.start_work(asked, items, cx),
        }
    }

    /// Asks docd for the work `asked` with `items`, about which there is
    /// nothing left to ask.
    pub(crate) fn start_work(&mut self, asked: Asked, items: Vec<Planned>, cx: &mut Cx<Atlas>) {
        let told = self.common.get().docd().act(asked.doing.act.clone(), items);
        self.follow_work(asked, told, cx);
    }

    /// What is chosen, as the items of a plan that go where `to` says.
    fn planned(&self, to: impl Fn(&Item) -> Option<String>) -> Vec<Planned> {
        self.held().planned(to)
    }

    /// What is chosen in the pane in use, for what is done with it later.
    pub(crate) fn held(&self) -> Held {
        Held::of(self.used())
    }

    /// The paths of what is chosen, in the order of the rows.
    pub(crate) fn chosen_paths(&self) -> Vec<String> {
        let pane = self.used();
        if let Some(place) = self.place_of(&About::Chosen) {
            return vec![place];
        }
        let folder = pane.path().unwrap_or("/");
        pane.own().chosen_rows().iter().map(|item| item.path(folder)).collect()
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
        self.working.clipboard_changed();
        // A copy is of whatever is at the path when it is pasted, as after a
        // program saved the file anew.
        let taken = if cut { self.planned(|_| None) } else { Vec::new() };
        self.common.get().take_up_files(taken);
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
            // It is on its way already.
            Came::Files(paste) if paste.cut && self.working.moves_cut() => return,
            Came::Files(paste) => paste.taken(),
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
        self.bring(&paste, cx);
    }

    /// Copies, moves or links files into a folder.
    pub(super) fn bring(&mut self, paste: &Paste, cx: &mut Cx<Atlas>) {
        let mut items = paste.items();
        let common = self.common.get();
        if paste.cut || paste.own {
            items.iter_mut().for_each(|item| item.seen = common.seen_of(&item.path));
        }
        if paste.own {
            // That drag is over, and says nothing of what is brought next.
            common.take_up_files([]);
        }
        drop(common);
        if !items.is_empty() {
            let asked = Asked::new(&paste.act, &items, self.used().place().clone());
            self.ask_for(asked.of_cut(paste.cut), items, cx);
        }
    }

    /// Copies or moves `held` into the folder `into`.
    pub(crate) fn send_to(&mut self, act: &Act, held: &Held, into: &str, cx: &mut Cx<Atlas>) {
        let items = held.planned(|item| Some(join(into, &item.name)));
        if !items.is_empty() {
            let asked = Asked::new(act, &items, held.place.clone());
            self.ask_for(asked, items, cx);
        }
    }

    /// The same into the folder at the other side.
    pub(super) fn send_beside(&mut self, act: &Act, cx: &mut Cx<Atlas>) {
        if let Some(into) = self.halves().other().and_then(Pane::path).map(str::to_owned) {
            self.send_to(act, &self.held(), &into, cx);
        }
    }

    /// Asks for the folder that what is chosen is copied or moved to.
    pub(super) fn ask_where(&mut self, act: Act, cx: &mut Cx<Atlas>) {
        let held = self.held();
        let title = match act {
            Act::Copy => t!("atlas-choose-copy"),
            Act::Move => t!("atlas-choose-move"),
            _ => t!("atlas-choose-put-back"),
        };
        self.asks_for_file = true;
        cx.choose_folder(FolderRequest::new().title(title), move |folder| {
            AtlasCommand::SendTo(act, held, folder.as_ref().and_then(path_of))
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

    /// Links to what is chosen in the Desktop folder.
    pub(super) fn put_on_desktop(&mut self, cx: &mut Cx<Atlas>) {
        let desktop = self.common.get().places().desktop();
        let items = self.planned(|item| Some(join(&desktop, &item.name)));
        let items = items.into_iter().map(|item| Planned { free: true, ..item }).collect();
        self.ask(&Act::Link, items, cx);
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
        let these = Then::Fill(self.planned(|_| None));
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
        let held = self.held();
        self.make_templates(|folder| AtlasCommand::SendTo(Act::Copy, held, Some(folder)), cx);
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
        let chosen = self.used().own().chosen_rows();
        match &chosen[..] {
            [] => {}
            [item] => {
                self.halves_mut().used_mut().names_another();
                cx.edit_row(self.used().list(), item.key.clone());
            }
            _ => self.rename_several(&chosen, cx),
        }
    }

    /// The row `key` of the pane in use was given the name `name`, which a
    /// folder that programs look for gets once the person agrees.
    pub(crate) fn renamed(&mut self, key: &Name, name: &str, cx: &mut Cx<Atlas>) {
        let pane = self.used();
        let Some(item) = pane.get(key) else { return };
        let Some(folder) = pane.own().folder_of(item) else { return };
        if *name == *item.name {
            return;
        }
        let item = item.planned(folder, Some(join(folder, name)));
        self.give_names(vec![item], cx);
    }

    /// Has docd give `items` their names, once the person agrees where
    /// programs look for one of them.
    pub(crate) fn give_names(&mut self, items: Vec<Planned>, cx: &mut Cx<Atlas>) {
        let warning = items.iter().find_map(|item| {
            self.common.get().places().place(&item.path).and_then(Place::before_renaming)
        });
        match warning {
            Some(warning) => self.asks(Question::RenamePlace { warning, items }),
            None => self.ask(&Act::Rename, items, cx),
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
            self.ask_about_chosen(Reply::Delete);
        } else if self.common.get().files().ask_trash {
            self.ask_to_trash();
        } else {
            self.on_rows(&Act::Trash, &self.held(), cx);
        }
    }

    /// Asks whether what is chosen is to go to the Trash.
    pub(crate) fn ask_to_trash(&mut self) {
        self.ask_about_chosen(Reply::Trash);
    }

    /// Asks whether what is chosen is to go for good.
    pub(super) fn ask_to_delete(&mut self, cx: &mut Cx<Atlas>) {
        if self.chosen_app().is_some() {
            self.uninstall(cx);
        } else {
            self.ask_about_chosen(Reply::Delete);
        }
    }

    /// Puts back what is chosen in the Trash.
    pub(super) fn put_back(&mut self, cx: &mut Cx<Atlas>) {
        match self.used().was() {
            Some(was) => self.return_chosen(was, cx),
            None => self.on_rows(&Act::PutBack, &self.held(), cx),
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

    fn ask_about_chosen(&mut self, reply: Reply) {
        let held = self.held();
        let Some(first) = held.rows.first().map(|row| row.name.clone()) else { return };
        let has_trash = held.place.path().is_none_or(has_trash);
        self.asks(Question::Chosen { reply, held, first, has_trash });
    }

    /// Does `act` with the rows `held`.
    pub(crate) fn on_rows(&mut self, act: &Act, held: &Held, cx: &mut Cx<Atlas>) {
        let items = held.planned(|_| None);
        if !items.is_empty() {
            let asked = Asked::new(act, &items, held.place.clone());
            self.ask_for(asked.of_rows(held.keys()), items, cx);
        }
    }
}
