// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The columns of the view Columns: one for each folder on the way to the
//! place, the place's own, and one for the folder that is chosen in it.
//!
//! Each is a list that is read and followed by itself. The column that a
//! person turns to becomes the place the pane is at, and its rows stand
//! where they stood: nothing is read again on the way along them.

use std::iter;

use dukui::Cx;
use file_kit::earlier::Was;
use file_kit::list::News;
use file_kit::names::Name;
use file_kit::places::Where;
use file_work::split;
use settings_file::files::Look;

use super::{Pane, With};
use crate::common::Common;
use crate::listed::{ListId, Listed};
use crate::window::Atlas;

impl Pane {
    /// The columns, from the first folder on the way. In any other view the
    /// pane's own list is the only one.
    pub fn columns(&self) -> impl Iterator<Item = &Listed> {
        let length = |list: &Listed| list.path().map_or(0, str::len);
        let own = length(&self.own);
        let above = self.beside.iter().take_while(|list| length(list) < own).count();
        let (above, ahead) = self.beside.split_at(above);
        above.iter().chain([&self.own]).chain(ahead)
    }

    /// The list `list`, its own or one beside it.
    #[must_use]
    pub fn listed(&self, list: ListId) -> Option<&Listed> {
        self.columns().find(|listed| listed.id() == list)
    }

    /// All its lists.
    pub fn lists_mut(&mut self) -> impl Iterator<Item = &mut Listed> {
        self.beside.iter_mut().chain([&mut self.own])
    }

    /// Has the column of the place it is at from now on as its own. True
    /// where that lies along the columns: it is one of them, or a folder in
    /// the last place.
    pub(super) fn turn_column(&mut self) -> bool {
        let to = self.place().clone();
        let at = self.beside.iter().position(|list| *list.place() == to);
        let beneath = || {
            let name = to.path().and_then(split).map(|(_, name)| name);
            name.and_then(|name| self.own.place().beneath(name)).as_ref() == Some(&to)
        };
        let along = self.view.look == Look::Columns && (at.is_some() || beneath());
        let own = at.map_or_else(|| Listed::unread(to), |at| self.beside.remove(at));
        let mut before = std::mem::replace(&mut self.own, own);
        if along {
            before.chosen.clear();
            self.beside.push(before);
        } else {
            self.beside.clear();
        }
        along
    }

    /// Has a column for each folder on the way and for the one that is
    /// chosen, out of those that are there. In other views it has none.
    pub fn lay_columns(&mut self, with: With<'_>) {
        let mut wanted = Vec::new();
        let mut above = 0;
        if self.view.look == Look::Columns && self.rows().is_some() {
            wanted = self.on_the_way(with.common);
            above = wanted.len();
            wanted.extend(self.ahead(with.common));
        }
        if !wanted.iter().eq(self.beside.iter().map(Listed::place)) {
            let mut there = std::mem::take(&mut self.beside);
            for place in wanted {
                let at = there.iter().position(|list| *list.place() == place);
                let mut list = match at {
                    Some(at) => there.swap_remove(at),
                    None => Listed::unread(place),
                };
                // No column says how much its folders hold.
                list.read(&with.common.view(list.place()), false, with);
                self.beside.push(list);
            }
        }
        // In those on the way the next folder is chosen, once it is there.
        let next: Vec<Option<Name>> = self.columns().skip(1).map(name).collect();
        for (list, next) in self.beside[..above].iter_mut().zip(next) {
            let next = next.filter(|next| list.get(next).is_some());
            if !list.chosen.keys().iter().eq(&next) {
                list.chosen.select_keys(next);
            }
        }
    }

    /// The folders on the way to the place, from the first of its address
    /// that is a folder.
    fn on_the_way(&self, common: &Common) -> Vec<Where> {
        if let Where::Earlier(was) = self.place() {
            let mut above: Vec<Where> =
                iter::successors(was.parent(), Was::parent).map(Where::Earlier).collect();
            above.reverse();
            return above;
        }
        let Some(path) = self.path() else { return Vec::new() };
        let steps = common.places().steps(path).into_iter().map(|step| step.to);
        let above = steps.filter(|to| to.path().is_some_and(|step| step != path));
        above.map(|to| same_look(self.place(), &to)).collect()
    }

    /// The folder that is chosen, if it alone is.
    fn ahead(&self, common: &Common) -> Option<Where> {
        let (path, chosen) = (self.path()?, self.chosen());
        let item = self.get(chosen.first().filter(|_| chosen.len() == 1)?)?;
        let is_app = common.apps().get(path, &item.name).is_some();
        self.place().beneath(&item.name).filter(|_| item.is_folder() && !is_app)
    }

    /// Takes in what the reader of the column `list` found. True once its
    /// folder is read.
    pub(super) fn hear_beside(&mut self, list: ListId, news: News, cx: &mut Cx<Atlas>) -> bool {
        let next = self.columns().skip_while(|column| column.id() != list).nth(1).and_then(name);
        let Some(beside) = self.beside.iter_mut().find(|beside| beside.id() == list) else {
            return false;
        };
        let was_there =
            |beside: &Listed| next.as_ref().is_some_and(|next| beside.get(next).is_some());
        let before = was_there(beside);
        let (_, is_read) = beside.hear(news, cx);
        // The way goes on where the person sees it.
        if !before && was_there(beside) {
            next.into_iter().for_each(|next| cx.reveal(list, next));
        }
        is_read
    }
}

/// The folder `to` as somebody looks at it who looks at `from`: as an
/// administrator, or as themselves.
fn same_look(from: &Where, to: &Where) -> Where {
    match (from, to.path()) {
        (Where::Administrator(_), Some(path)) => Where::Administrator(path.to_owned()),
        _ => to.clone(),
    }
}

/// The name that the folder of `list` has in the one it is in.
fn name(list: &Listed) -> Option<Name> {
    list.path().and_then(split).map(|(_, name)| name.into())
}
