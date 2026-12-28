// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a folder is shown, what is chosen in it, and which parts of the
//! window are there.

use dukui::{ColumnLayout, Cx, Selection, Sorts};
use file_kit::names::Name;
use file_kit::order::{Column, Groups, Order};
use file_kit::views::{POINTS, View};
use settings_file::files::Look;

use crate::bring_in::PhotosCommand;
use crate::common::CommonCommand;
use crate::kept::KeptCommand;
use crate::pane::{Pane, PaneId};
use crate::views;
use crate::window::Atlas;

/// The sizes that the icons go through with Ctrl and the wheel, in points.
const SIZES: [u16; 9] = [16, 24, 32, 48, 64, 96, 128, 176, 256];

impl Atlas {
    /// Shows the pane `id` as `change` makes of its view, and keeps that for
    /// the place.
    fn show(&mut self, id: PaneId, change: impl FnOnce(View) -> View, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane_mut(id) else { return };
        let view = change(pane.view().clone());
        if view != *pane.view() {
            let place = pane.place().clone();
            if view.look != pane.view().look {
                // The list of another view is another one to the keyboard.
                cx.focus(pane.list());
            }
            pane.show_as(view.clone(), cx);
            match &mut self.chooser {
                // Atlas's own views stay as they are.
                Some(chooser) => *chooser.view_mut(&place) = view,
                None => {
                    cx.send(&self.common, CommonCommand::Keep(place, view));
                }
            }
        }
    }

    fn order(&mut self, id: PaneId, change: impl FnOnce(Order) -> Order, cx: &mut Cx<Atlas>) {
        self.show(id, |view| View { order: change(view.order), ..view }, cx);
    }

    pub(super) fn look_as(&mut self, look: Look, cx: &mut Cx<Atlas>) {
        self.show(self.used().id(), |view| view.looking(look), cx);
    }

    pub(super) fn sort_by(&mut self, column: Column, cx: &mut Cx<Atlas>) {
        self.order(self.used().id(), |order| order.sorted_by(column), cx);
    }

    pub(super) fn sort_down(&mut self, down: bool, cx: &mut Cx<Atlas>) {
        self.order(self.used().id(), |order| Order { down, ..order }, cx);
    }

    pub(super) fn group_by(&mut self, groups: Groups, cx: &mut Cx<Atlas>) {
        self.order(self.used().id(), |order| Order { groups, ..order }, cx);
    }

    /// A header was pressed.
    pub(crate) fn sorted(&mut self, id: PaneId, sorts: Sorts<Column>, cx: &mut Cx<Atlas>) {
        self.order(id, |order| order.with_sorts(&sorts), cx);
    }

    /// The columns were moved, taken away or made wider.
    pub(crate) fn laid_out(&mut self, id: PaneId, layout: &ColumnLayout, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id) else { return };
        let columns = views::columns::shown(layout, pane.place());
        let widths = views::columns::widths(layout, pane.place());
        cx.send(&self.kept, KeptCommand::Widths(widths));
        self.show(id, |view| View { columns, ..view }, cx);
    }

    /// Makes the icons larger by `steps` sizes, or smaller.
    pub(crate) fn zoomed(&mut self, id: PaneId, steps: i32, cx: &mut Cx<Atlas>) {
        self.show(
            id,
            |view| {
                let points = larger(view.icon_points(), steps);
                match view.look {
                    // Files in these have one size: larger ones are icons.
                    Look::Details | Look::List | Look::Columns if steps > 0 => {
                        view.looking(Look::Small).sized(points)
                    }
                    Look::Details | Look::List | Look::Columns => view,
                    _ => view.sized(points),
                }
            },
            cx,
        );
    }

    pub(super) fn zoom(&mut self, steps: i32, cx: &mut Cx<Atlas>) {
        self.zoomed(self.used().id(), steps, cx);
    }

    /// The icons get the size `points`, from two fingers.
    pub(crate) fn sized(&mut self, id: PaneId, points: f64, cx: &mut Cx<Atlas>) {
        let points = points.round().clamp(f64::from(*POINTS.start()), f64::from(*POINTS.end()));
        self.show(id, |view| view.sized(points as u16), cx);
    }

    pub(super) fn usual_size(&mut self, cx: &mut Cx<Atlas>) {
        self.show(self.used().id(), |view| View { points: None, ..view }, cx);
    }

    pub(super) fn toggle_hidden(&mut self, cx: &mut Cx<Atlas>) {
        if let Some(search) = self.used().search().cloned() {
            return self.toggle_hidden_found(&search, cx);
        }
        let show = !self.shows_hidden();
        self.hidden = Some(show);
        self.halves_mut().iter_mut().for_each(|pane| pane.show_hidden(show, cx));
    }

    /// Every folder is shown as this one is from now on.
    pub(super) fn view_for_all(&mut self, cx: &mut Cx<Atlas>) {
        let look = self.used().view().look;
        cx.send(&self.common, CommonCommand::LookForAll(look));
    }

    pub(super) fn toggle_sidebar(&mut self, cx: &mut Cx<Atlas>) {
        let show = !self.kept.get().sidebar;
        cx.send(&self.kept, KeptCommand::Sidebar(show));
    }

    pub(super) fn toggle_details(&mut self, cx: &mut Cx<Atlas>) {
        let show = !self.kept.get().details;
        cx.send(&self.kept, KeptCommand::Details(show));
    }

    pub(super) fn toggle_preview(&mut self, cx: &mut Cx<Atlas>) {
        match &mut self.chooser {
            Some(chooser) => chooser.toggle_preview(),
            None => {
                let show = !self.kept.get().preview;
                cx.send(&self.kept, KeptCommand::Preview(show));
            }
        }
    }

    pub(super) fn toggle_recent_row(&mut self, cx: &mut Cx<Atlas>) {
        let show = !self.kept.get().home_row;
        cx.send(&self.kept, KeptCommand::HomeRow(show));
    }

    pub(super) fn select_all(&mut self, cx: &mut Cx<Atlas>) {
        if self.used().photos.is_some() {
            self.on_photos(self.used().id(), PhotosCommand::ChooseAll(true), cx);
        }
        let after = self.working.last();
        let pane = self.halves_mut().used_mut();
        pane.chose(after);
        let all = pane.keys();
        pane.chosen_mut().select_keys(all.iter().cloned());
        cx.focus(pane.list());
    }

    /// Chooses the rows that are not chosen, and no others.
    pub(super) fn select_others(&mut self) {
        let after = self.working.last();
        let pane = self.halves_mut().used_mut();
        pane.chose(after);
        let others = others(pane, pane.chosen());
        pane.chosen_mut().select_keys(others);
    }

    /// Chooses all rows of the kinds that the chosen ones have.
    pub(super) fn select_kind(&mut self) {
        let after = self.working.last();
        let pane = self.halves_mut().used_mut();
        let Some(rows) = pane.rows() else { return };
        let keys = pane.chosen().keys();
        let all: Vec<Name> = keys.iter().flat_map(|key| rows.of_the_kind_of(key)).collect();
        pane.chose(after);
        pane.chosen_mut().select_keys(all);
    }
}

fn others(pane: &Pane, chosen: &Selection<Name>) -> Vec<Name> {
    pane.keys().iter().filter(|key| !chosen.contains(key)).cloned().collect()
}

/// The size `steps` on from `points` among the usual ones.
fn larger(points: u16, steps: i32) -> u16 {
    // The nearest ones below and above count as beside a size between them.
    let at = if steps > 0 {
        SIZES.partition_point(|&size| size <= points) as i32 - 1
    } else {
        SIZES.partition_point(|&size| size < points) as i32
    };
    SIZES[(at + steps).clamp(0, SIZES.len() as i32 - 1) as usize]
}

#[cfg(test)]
mod tests {
    use super::larger;

    #[test]
    fn sizes_go_from_one_to_the_next() {
        assert_eq!(larger(48, 1), 64);
        assert_eq!(larger(48, -1), 32);
        assert_eq!(larger(50, 1), 64);
        assert_eq!(larger(50, -1), 48);
        assert_eq!(larger(256, 1), 256);
        assert_eq!(larger(16, -3), 16);
        assert_eq!(larger(16, 2), 32);
    }
}
