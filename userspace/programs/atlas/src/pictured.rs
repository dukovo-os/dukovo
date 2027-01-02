// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is read for the rows on the screen alone, which all windows share:
//! the small pictures that stand in place of the icons of files, and the
//! branches beside the names of folders. They are apart from what else is
//! shared, since many come one after the other: each has the rows drawn
//! again, and nothing else.

use std::path::PathBuf;

use dukui::Cx;
use dukui::image::Image;
use dukui::prelude::*;
use file_kit::branch::Branch;
use file_kit::branches::{self, Branches};
use file_kit::list::Item;
use file_kit::pictures::{self, About, Pictures, Wanted};
use file_kit::places::{Places, Where};
use settings_file::files::{Look, When};

use crate::asking::By;
use crate::common::Common;
use crate::listed::{ListId, Listed};
use crate::pane::Pane;
use crate::window::Atlas;

/// The pictures and the branches that the windows show.
pub struct Pictured {
    common: Shared<Common>,
    pictures: Pictures<By>,
    branches: Branches<By>,
    /// Which files show one, as the settings had it last.
    shown: When,
}

/// What changes among them.
#[derive(Commands)]
#[commands(prefix = "atlas-pictured", model = Pictured)]
pub enum PicturedCommand {
    /// This window shows these files now, the first ones most of all.
    #[command(internal)]
    Shows(By, Vec<Wanted>),
    /// docd said something of a file.
    #[command(internal)]
    Came(Carried<pictures::News>),
    /// This window shows these folders now, by their paths.
    #[command(internal)]
    Folders(By, Vec<String>),
    /// The branches of some folders were read.
    #[command(internal)]
    Branches(Carried<branches::News>),
    /// This file says another branch now.
    #[command(internal)]
    Head(PathBuf),
    /// The settings may be others.
    #[command(internal)]
    Settings,
}

impl Pictured {
    /// The pictures that the docd of `common` gives, and the branches that
    /// its person wants to see.
    #[must_use]
    pub fn new(common: Shared<Common>) -> Pictured {
        let (pictures, branches, shown) = {
            let common = common.get();
            let branches = Branches::new(common.places().home(), common.files().branches);
            (Pictures::new(common.docd()), branches, common.files().pictures)
        };
        Pictured { common, pictures, branches, shown }
    }

    /// The picture of the file at `path`, if there is one by now.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<&Image> {
        self.pictures.get(path)
    }

    /// What the file at `path` says of itself, if that is known by now.
    #[must_use]
    pub fn about(&self, path: &str) -> Option<&About> {
        self.pictures.about(path)
    }

    /// The branch that the folder at `path` is at, if it has one and that is
    /// known by now.
    #[must_use]
    pub fn branch(&self, path: &str) -> Option<&Branch> {
        self.branches.of(path)
    }
}

impl Model for Pictured {
    type Command = PicturedCommand;

    fn declare(d: &mut Declare<Pictured>) {
        d.reports_touched();
    }

    fn run(&mut self, command: PicturedCommand, cx: &mut ModelCx<Pictured>) {
        match command {
            PicturedCommand::Shows(window, files) => {
                self.pictures.keep(By::is_there);
                self.pictures.want(window, files);
            }
            PicturedCommand::Came(news) => {
                if self.pictures.hear(news.into_inner()) {
                    cx.touched_all();
                }
            }
            PicturedCommand::Folders(window, folders) => {
                self.branches.keep(By::is_there);
                self.branches.want(window, folders);
            }
            PicturedCommand::Branches(news) => {
                if self.branches.hear(news.into_inner()) {
                    cx.touched_all();
                }
            }
            PicturedCommand::Head(head) => self.branches.changed(&head),
            PicturedCommand::Settings => {
                let (shown, branches) = {
                    let common = self.common.get();
                    (common.files().pictures, common.files().branches)
                };
                if self.branches.set(branches) {
                    cx.touched_all();
                }
                if shown != self.shown {
                    self.shown = shown;
                    self.pictures.forget();
                    cx.touched_all();
                }
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<PicturedCommand> {
        let heads = self.branches.watched().into_iter().map(|(path, head)| {
            subscription::watch(head, move |_| PicturedCommand::Head(path.clone()))
        });
        let others = subscriptions![
            self.branches.news(|news| PicturedCommand::Branches(Carried::new(news))),
            self.pictures.news(|news| PicturedCommand::Came(Carried::new(news))),
            subscription::changes(&self.common, PicturedCommand::Settings),
        ];
        heads.fold(others, Subscriptions::add)
    }
}

impl Atlas {
    /// Has the pictures made of the files that the window shows now, and
    /// then of those that come next as the person scrolls.
    pub(crate) fn show_pictures(&mut self, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let places = common.places();
        let panes = || self.halves().iter();
        let seen = panes().flat_map(|pane| wanted(pane, places, Listed::seen));
        let ahead = panes().flat_map(|pane| wanted(pane, places, Listed::ahead));
        let (width, _) = self.kept.get().photos.size.points();
        let photos = panes().filter_map(|pane| pane.photos.as_ref());
        let photos = photos.flat_map(|page| page.wanted(width));
        let files: Vec<Wanted> =
            self.wanted_in_row().into_iter().chain(seen).chain(photos).chain(ahead).collect();
        drop(common);
        if files != self.pictures {
            self.pictures.clone_from(&files);
            cx.send(&self.pictured, PicturedCommand::Shows(self.asker.by(), files));
        }
    }

    /// Has the branches read of the folders that the window shows now with a
    /// word beside their names, and of the one that the details are of.
    pub(crate) fn show_branches(&mut self, cx: &mut Cx<Atlas>) {
        let used = self.used();
        let detailed = match &used.chosen_items()[..] {
            [] => match used.place() {
                Where::Folder(path) => Some(path.clone()),
                _ => None,
            },
            [item] => folder_of(used.own(), item),
            _ => None,
        };
        let seen = self.halves().iter().flat_map(|pane| {
            let has_words = matches!(pane.view().look, Look::Details | Look::List);
            let list = pane.own();
            let keys = list.seen().filter(move |_| has_words);
            keys.filter_map(|key| folder_of(list, list.get(key)?))
        });
        let mut folders: Vec<String> = detailed.into_iter().chain(seen).collect();
        folders.sort_unstable();
        folders.dedup();
        if folders != self.folders {
            self.folders.clone_from(&folders);
            cx.send(&self.pictured, PicturedCommand::Folders(self.asker.by(), folders));
        }
    }

    /// The branch that `item` of the list `list` is at.
    pub(crate) fn branch_of(&self, list: ListId, item: &Item) -> Option<Branch> {
        self.branch_at(&folder_of(self.listed(list)?, item)?)
    }

    /// The branch that the folder at `path` is at.
    pub(crate) fn branch_at(&self, path: &str) -> Option<Branch> {
        self.pictured.get().branch(path).cloned()
    }
}

/// The path of `item` of `list`, if it is a folder that may be at a branch
/// now: one as it was is not, and neither is one in the Trash.
fn folder_of(list: &Listed, item: &Item) -> Option<String> {
    let is_now = list.place().gathers() || matches!(list.place(), Where::Folder(_));
    (is_now && item.is_folder() && item.trashed.is_none())
        .then(|| list.folder_of(item).map(|folder| item.path(folder)))?
}

/// The pictures of `pane` for the rows that `rows` gives of each of its
/// lists.
fn wanted<'a, R: Iterator<Item = &'a file_kit::names::Name> + 'a>(
    pane: &'a Pane,
    places: &'a Places,
    rows: impl Fn(&'a Listed) -> R + 'a,
) -> impl Iterator<Item = Wanted> + 'a {
    let points = f64::from(pane.view().icon_points());
    let with_facts = pane.view().look == Look::Content;
    pane.columns().flat_map(move |list| {
        // What only an administrator may read has no picture for others,
        // and what is in the Trash is looked at in its preview.
        let has_pictures =
            list.place().gathers() || matches!(list.place(), Where::Folder(_) | Where::Earlier(_));
        rows(list).filter(move |_| has_pictures).filter_map(move |key| {
            let (item, folder) = (list.get(key)?, list.folder_of(list.get(key)?)?);
            // A folder that each home has shows by its icon which one it is.
            let is_place = item.is_folder() && places.place_in(folder, &item.name).is_some();
            Wanted::of(item, folder, points, with_facts).filter(|_| !is_place)
        })
    })
}
