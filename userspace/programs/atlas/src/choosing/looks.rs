// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a chooser shows the files. Atlas keeps a view for each folder; a
//! chooser has one for all of them, so that what is asked for looks the same
//! wherever the person goes, and one each for the places that have an order
//! of their own.

use std::sync::Arc;

use file_kit::order::{Column, Groups, Order};
use file_kit::places::Where;
use file_kit::search::Search;
use file_kit::views::{self, View};
use settings_file::files::Look;

use crate::common::Common;

/// How large pictures are to be chosen by, in points.
const PICTURES: u16 = 112;

/// The views of a chooser. Each stays as the person has it while they look
/// elsewhere.
#[derive(Debug)]
pub(super) struct Looks {
    folders: View,
    recent: View,
    found: View,
}

impl Looks {
    /// How a chooser shows files at first: `pictures` by themselves, and
    /// others as rows with what tells them apart.
    pub(super) fn new(common: &Common, pictures: bool) -> Looks {
        let first = |place: &Where| {
            let first = views::first(place, common.files(), common.places());
            let order = Order { groups: Groups::No, ..first.order };
            View { order, ..first }
        };
        let search = Search::begun_at(&Where::Computer, common.places());
        let [folders, recent, found] =
            [Where::Computer, Where::Recent, Where::Search(Arc::new(search))].map(|at| first(&at));
        if pictures {
            let large = |view: View| view.looking(Look::Large).sized(PICTURES);
            return Looks { folders: large(folders), recent: large(recent), found: large(found) };
        }
        let columns = vec![Column::Name, Column::Changed, Column::Size];
        let folders = View { columns, ..folders }.looking(Look::Details);
        Looks { folders, recent, found }
    }

    /// How `place` shows.
    pub(super) fn of(&self, place: &Where) -> &View {
        match place {
            Where::Recent => &self.recent,
            Where::Search(_) => &self.found,
            _ => &self.folders,
        }
    }

    /// The same, to be changed.
    pub(super) fn of_mut(&mut self, place: &Where) -> &mut View {
        match place {
            Where::Recent => &mut self.recent,
            Where::Search(_) => &mut self.found,
            _ => &mut self.folders,
        }
    }
}
