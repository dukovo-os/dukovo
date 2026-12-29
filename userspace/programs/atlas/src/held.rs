// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What was chosen at a moment, for what is done with it later: a menu, a
//! question and a chooser are about what the person saw chosen as they
//! opened, whatever arrives in the folder or goes from it meanwhile.

use std::sync::Arc;

use dukui::{Cx, Keys};
use file_kit::list::Item;
use file_kit::names::Name;
use file_kit::places::Where;
use file_work::plan::Item as Planned;

use crate::commands::About;
use crate::listed::ListId;
use crate::pane::Pane;
use crate::window::Atlas;

/// What was chosen in a list, by the keys of its rows, for a menu that is
/// about it. With none it is about the folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    list: ListId,
    keys: Keys<Name>,
}

impl Chosen {
    /// What is chosen in `pane`.
    #[must_use]
    pub fn of(pane: &Pane) -> Chosen {
        Chosen { list: pane.list(), keys: pane.chosen().keys() }
    }

    /// How many rows that is.
    #[must_use]
    pub fn len(&self) -> usize {
        self.keys.len()
    }
}

/// Rows of a place as they were when they were chosen. docd leaves one alone
/// that is another file by the time of the work.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// The place.
    pub place: Where,
    /// The rows, in the order that the place shows them.
    pub rows: Vec<Arc<Item>>,
}

impl Held {
    /// What is chosen in `pane`.
    #[must_use]
    pub fn of(pane: &Pane) -> Held {
        Held { place: pane.place().clone(), rows: pane.own().chosen_rows() }
    }

    fn folder(&self) -> &str {
        self.place.path().unwrap_or("/")
    }

    /// The items of a plan for them, which go where `to` says.
    pub fn planned(&self, to: impl Fn(&Item) -> Option<String>) -> Vec<Planned> {
        self.rows.iter().map(|item| item.planned(self.folder(), to(item))).collect()
    }

    /// Their keys.
    #[must_use]
    pub fn keys(&self) -> Vec<Name> {
        self.rows.iter().map(|item| Arc::clone(&item.key)).collect()
    }
}

impl Pane {
    /// What a menu of it is about: what is chosen, or the folder.
    #[must_use]
    pub fn about(&self) -> About {
        About::These(Chosen::of(self))
    }
}

impl Atlas {
    /// Has the pane that shows the list `list` in use from now on, at the
    /// place of that list, which it gives. None if it shows no more.
    pub(crate) fn turn_to_list(&mut self, list: ListId, cx: &mut Cx<Atlas>) -> Option<Where> {
        let id = self.pane_of(list).map(Pane::id)?;
        self.halves_mut().turn_to(id);
        self.turn_to_column(id, list, cx);
        Some(self.used().place().clone())
    }

    /// Has `chosen` chosen again in its list, whose pane is in use from then
    /// on. False if the list shows no more, or nothing of the choice is left:
    /// then there is nothing to do.
    pub(crate) fn take_up(&mut self, chosen: &Chosen, cx: &mut Cx<Atlas>) -> bool {
        if self.turn_to_list(chosen.list, cx).is_none() {
            return false;
        }
        let pane = self.used();
        let id = pane.id();
        if pane.chosen().keys() == chosen.keys {
            return true;
        }
        // Drives and computers are no rows, and say themselves that they are
        // gone.
        let is_there = |key: &&Name| pane.rows().is_none() || pane.get(key).is_some();
        let left: Vec<Name> = chosen.keys.iter().filter(is_there).cloned().collect();
        let is_left = left.is_empty() == chosen.keys.is_empty();
        if is_left {
            self.on_pane(id, |pane, _| pane.chosen_mut().select_keys(left));
        }
        is_left
    }
}
