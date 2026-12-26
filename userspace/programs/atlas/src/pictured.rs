// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The small pictures that stand in place of the icons of files, which all
//! windows share. They are apart from what else is shared, since many come
//! one after the other: each has the rows drawn again, and nothing else.

use dukui::Cx;
use dukui::image::Image;
use dukui::prelude::*;
use file_kit::pictures::{self, About, Pictures, Wanted};
use file_kit::places::{Places, Where};
use settings_file::files::{Look, When};

use crate::asking::By;
use crate::common::Common;
use crate::listed::Listed;
use crate::pane::Pane;
use crate::window::Atlas;

/// The pictures that the windows show.
pub struct Pictured {
    common: Shared<Common>,
    pictures: Pictures<By>,
    /// Which files show one, as the settings had it last.
    shown: When,
}

/// What changes among the pictures.
#[derive(Commands)]
#[commands(prefix = "atlas-pictured", model = Pictured)]
pub enum PicturedCommand {
    /// This window shows these files now, the first ones most of all.
    #[command(internal)]
    Shows(By, Vec<Wanted>),
    /// docd said something of a file.
    #[command(internal)]
    Came(Carried<pictures::News>),
    /// The settings may be others.
    #[command(internal)]
    Settings,
}

impl Pictured {
    /// The pictures that the docd of `common` gives.
    #[must_use]
    pub fn new(common: Shared<Common>) -> Pictured {
        let (pictures, shown) = {
            let common = common.get();
            (Pictures::new(common.docd()), common.files().pictures)
        };
        Pictured { common, pictures, shown }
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
            PicturedCommand::Settings => {
                let shown = self.common.get().files().pictures;
                if shown != self.shown {
                    self.shown = shown;
                    self.pictures.forget();
                    cx.touched_all();
                }
            }
        }
    }

    fn subscriptions(&self) -> Subscriptions<PicturedCommand> {
        subscriptions![
            self.pictures.news(|news| PicturedCommand::Came(Carried::new(news))),
            subscription::changes(&self.common, PicturedCommand::Settings),
        ]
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
