// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is done in the sidebar: going to a place, folding, putting the rows
//! in another order, and dropping files on them.

use std::fs;
use std::io::ErrorKind;

use dukui::prelude::*;
use file_kit::paste::path_of;
use file_kit::places::Where;
use file_kit::settings::Change;
use file_kit::sidebar::of_home;

use crate::commands::{About, AtlasCommand};
use crate::common::CommonCommand;
use crate::kept::KeptCommand;
use crate::pane::Left;
use crate::questions::Question;
use crate::sidebar::{OnSidebar, Row, favorite_words, group, is_new, place_of};
use crate::tabs::Beside;
use crate::window::Atlas;

/// The name of the look whether a favorite is there: only the last counts.
const FAVORITE: &str = "favorite";

impl Atlas {
    /// Something was done in the sidebar, or found for it.
    pub(crate) fn in_sidebar(&mut self, said: OnSidebar, cx: &mut Cx<Atlas>) {
        match said {
            OnSidebar::News(path, news) => {
                self.sidebar.hear(&path, news, cx);
                self.note_home(cx);
            }
            OnSidebar::TrashNews(news) => {
                self.sidebar.hear_trash(news, cx);
                self.common.get().drives().ask_room();
            }
            OnSidebar::Press(row) => self.press_row(&row, cx),
            OnSidebar::Middle(row) => {
                let place = place_of(&row, &self.common.get());
                if let Some(place) = place {
                    self.open_tab(place, Left::default(), Beside::Behind, cx);
                }
            }
            OnSidebar::Unfold(rows) => self.unfold(&rows, cx),
            OnSidebar::Moved(Move { keys, to }) => {
                if let Some(row) = keys.first() {
                    self.move_row(row, to, cx);
                }
            }
            OnSidebar::Dropped(data) => self.dropped_in_sidebar(&data, cx),
            OnSidebar::Add => {
                let place = self.used().place().clone();
                self.add_favorites(&About::Place(place), cx);
            }
        }
    }

    /// Once the home was read for the first time ever, every folder in it is
    /// known: those that come later are new.
    fn note_home(&self, cx: &mut Cx<Atlas>) {
        let common = self.common.get();
        let home = common.places().home();
        if self.kept.get().known.is_none()
            && self.sidebar.knows(home)
            && let Some(folders) = self.sidebar.folders(home)
        {
            cx.send(&self.kept, KeptCommand::Known(folders));
        }
    }

    /// A folder of the home is new until somebody goes to it.
    pub(crate) fn note_known(&self, cx: &mut Cx<Atlas>) {
        if let Where::Folder(path) = self.used().place()
            && is_new(path, &self.common.get(), &self.kept.get())
        {
            cx.send(&self.kept, KeptCommand::Known(vec![path.clone()]));
        }
    }

    fn press_row(&mut self, row: &Row, cx: &mut Cx<Atlas>) {
        let place = place_of(row, &self.common.get());
        match (row, place) {
            (Row::Favorite(path), Some(place)) => {
                // Whether it is there is asked apart: its drive may be slow.
                let (path, from) = (path.to_string(), self.used().list());
                let is_gone = move || {
                    let there = fs::metadata(&path);
                    there.is_err_and(|why| why.kind() == ErrorKind::NotFound)
                };
                let then = move |is_gone| AtlasCommand::ToFavorite { place, from, is_gone };
                cx.spawn_blocking(is_gone, then).replacing(FAVORITE);
            }
            (_, Some(place)) => self.use_goes(place, Left::default(), cx),
            (Row::Drive(device), None) => self.open_drive(device, cx),
            (_, None) => {}
        }
    }

    /// Goes to the favorite `place`, or, when it `is_gone`, asks whether it
    /// is to be one still.
    pub(crate) fn go_to_favorite(&mut self, place: Where, is_gone: bool, cx: &mut Cx<Atlas>) {
        match place {
            Where::Folder(path) if is_gone => {
                let words = favorite_words(&path, &self.common.get());
                self.question = Some(Question::FavoriteGone { path, words });
            }
            place => self.use_goes(place, Left::default(), cx),
        }
    }

    fn unfold(&mut self, rows: &Keys<Row>, cx: &mut Cx<Atlas>) {
        let groups = [Row::Favorites, Row::Home, Row::Computer];
        let folded = groups.iter().filter(|row| !rows.contains(row)).filter_map(group);
        cx.send(&self.kept, KeptCommand::Folded(folded.map(str::to_owned).collect()));
        let open = rows.iter().filter_map(|row| match row {
            Row::Folder(path) => Some(path.to_string()),
            _ => None,
        });
        let open: Vec<String> = open.collect();
        self.with_sidebar(|sidebar, with| sidebar.unfold(&open, with));
    }

    /// Puts a row before another of its group, or at the end of the group.
    fn move_row(&mut self, row: &Row, to: Place<Row>, cx: &mut Cx<Atlas>) {
        let before = match to {
            Place::Before(before) => Some(before),
            Place::On(_) | Place::EndOf(()) | Place::End => None,
        };
        let change = match (row, before) {
            (Row::Favorite(path), before) => {
                let before = match before {
                    Some(Row::Favorite(before)) => Some(before.to_string()),
                    // Those lately opened stay above the favorites.
                    Some(Row::Recent) => {
                        let common = self.common.get();
                        common.files().sidebar.favorites.first().map(|first| first.path.clone())
                    }
                    // Before the next group is at the end of this one.
                    Some(Row::Home) | None => None,
                    Some(_) => return,
                };
                Change::Favorite { path: path.to_string(), before }
            }
            (Row::Folder(path), before) => {
                let before = match &before {
                    Some(Row::Folder(before)) => Some(&**before),
                    Some(Row::Computer) | None => None,
                    Some(_) => return,
                };
                let Some(order) = self.order_with(path, before) else { return };
                Change::Order(order)
            }
            _ => return,
        };
        cx.send(&self.common, CommonCommand::Change(change));
    }

    /// The home's folders with the one at `path` before the one at `before`:
    /// none for a folder that is not directly in the home.
    fn order_with(&self, path: &str, before: Option<&str>) -> Option<Vec<String>> {
        let common = self.common.get();
        let folders = self.sidebar.folders(common.places().home())?;
        // Those that do not show keep their place among the others.
        let all = of_home(folders, &common.files().sidebar, common.places());
        let mut order: Vec<String> = all.into_iter().map(|its| its.path).collect();
        let from = order.iter().position(|one| one == path)?;
        let moved = order.remove(from);
        let to =
            before.map_or(Some(order.len()), |before| order.iter().position(|one| one == before));
        order.insert(to?, moved);
        Some(order)
    }

    /// Files were dropped on a row, or a folder between the favorites.
    fn dropped_in_sidebar(&mut self, data: &DropData, cx: &mut Cx<Atlas>) {
        match data.place::<Row, ()>() {
            Place::On(row) => {
                let place = place_of(&row, &self.common.get());
                match place {
                    _ if row == Row::Favorites => self.keep_dropped(data, None, cx),
                    Some(place) => self.drop_on(&place, data, cx),
                    None => {}
                }
            }
            Place::Before(Row::Favorite(before)) => {
                self.keep_dropped(data, Some(&*before), cx);
            }
            Place::Before(Row::Home) => self.keep_dropped(data, None, cx),
            Place::Before(_) | Place::EndOf(()) | Place::End => {}
        }
    }

    /// Makes favorites of the folders that were dropped.
    fn keep_dropped(&mut self, data: &DropData, before: Option<&str>, cx: &mut Cx<Atlas>) {
        let files = data.files().unwrap_or_default();
        for path in files.iter().filter_map(path_of) {
            let change = Change::Favorite { path, before: before.map(str::to_owned) };
            cx.send(&self.common, CommonCommand::Change(change));
        }
    }

    /// What a drop does at its place in the sidebar. Between the favorites a
    /// folder becomes one of them, which leaves it where it is.
    pub(crate) fn sidebar_takes(&self, offer: &DropOffer) -> Option<DropOperation> {
        match offer.place::<Row, ()>() {
            Place::On(Row::Favorites) | Place::Before(Row::Favorite(_) | Row::Home) => {
                Some(DropOperation::Link)
            }
            Place::On(row) => self.takes(&place_of(&row, &self.common.get())?, offer),
            Place::Before(_) | Place::EndOf(()) | Place::End => None,
        }
    }

    /// What is said of it at the pointer.
    pub(crate) fn sidebar_drop_words(&self, offer: &DropOffer) -> Text {
        let words = match offer.place::<Row, ()>() {
            Place::On(Row::Favorites) | Place::Before(_) => Some(t!("atlas-drop-favorite")),
            Place::On(row) => {
                let place = place_of(&row, &self.common.get());
                place.and_then(|place| self.drop_words(&place, offer))
            }
            Place::EndOf(()) | Place::End => None,
        };
        words.unwrap_or_else(crate::words::none)
    }
}
