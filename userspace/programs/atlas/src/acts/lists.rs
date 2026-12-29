// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is done in a list of files. Whatever a person does in one is done
//! in the folder that they use from then on: the list's pane is the one in
//! use, and in Columns its folder is the place of that.

use dukui::{Cx, SelectionChange};
use file_kit::list::News;
use file_kit::names::Name;

use crate::commands::{AtlasCommand, OnList, Said};
use crate::listed::{ListId, Listed};
use crate::pane::{Left, Pane, PaneId, Sight};
use crate::window::Atlas;

impl Atlas {
    /// The pane that shows the list `list`.
    pub(crate) fn pane_of(&self, list: ListId) -> Option<&Pane> {
        self.halves().iter().find(|pane| pane.listed(list).is_some())
    }

    /// The list `list`, while it is on the screen.
    pub(crate) fn listed(&self, list: ListId) -> Option<&Listed> {
        let lately = || self.lately.as_ref().filter(|lately| lately.id() == list);
        self.halves().iter().find_map(|pane| pane.listed(list)).or_else(lately)
    }

    /// Something was said in the list `list`.
    pub(crate) fn on_list(&mut self, list: ListId, said: OnList, cx: &mut Cx<Atlas>) {
        let Some(id) = self.pane_of(list).map(Pane::id) else { return };
        match said {
            // What a reader found, and what scrolled by, no person did.
            OnList::News(news) => return self.hear(id, list, news, cx),
            OnList::Seen(seen) => {
                // Only the pictures go by it, but what the window was opened
                // for may be done next.
                if self.first.is_none() {
                    cx.keep_view();
                }
                return self.on_pane(id, |pane, _| {
                    if let Some(listed) = pane.lists_mut().find(|listed| listed.id() == list) {
                        listed.sees(seen);
                    }
                });
            }
            // Files go where they were dropped, and the person stays.
            OnList::Dropped(data) => {
                self.halves_mut().turn_to(id);
                return self.dropped(list, &data, cx);
            }
            _ => {}
        }
        self.halves_mut().turn_to(id);
        self.turn_to_column(id, list, cx);
        match said {
            OnList::News(_) | OnList::Seen(_) | OnList::Dropped(_) | OnList::Turned => {}
            OnList::Across(onward) => self.across(id, onward, cx),
            OnList::Select(change) => self.select(id, change, cx),
            OnList::Open(name) => self.open_row(id, &name, cx),
            OnList::OpenBehind(name) => self.open_behind(id, &name, cx),
            OnList::Sorted(sorts) => self.sorted(id, sorts, cx),
            OnList::Columns(layout) => self.laid_out(id, &layout, cx),
            OnList::Renamed(key, name) => self.renamed(&key, &name, cx),
            OnList::KeptName(key) => self.kept_name(&key, cx),
            OnList::Zoomed(steps) => self.zoomed(id, steps, cx),
        }
    }

    fn hear(&mut self, id: PaneId, list: ListId, news: News, cx: &mut Cx<Atlas>) {
        // Whoever wrote to the folder took or gave room on its drive.
        self.common.get().drives().ask_room();
        let docd = self.common.get().docd().clone();
        let front = self.front();
        let Some(pane) = self.pane_mut(id) else { return };
        let is_read = pane.hear(list, news, front, cx);
        pane.began_to_look(&docd, cx.now());
        let went = pane.went();
        if is_read {
            self.mark_deleting();
        }
        if let Some(path) = went {
            let look = async move { docd.thrown(&path).await.map(|thrown| (path, thrown)) };
            cx.spawn(look, move |found| AtlasCommand::Pane(id, Said::Thrown(found)));
        }
    }

    /// Other rows are chosen in the pane `id`. Where one file is wanted, the
    /// last that was pressed takes the place of the one before it.
    fn select(&mut self, id: PaneId, change: SelectionChange<Name>, cx: &mut Cx<Atlas>) {
        let is_one = self.chooser.as_ref().is_some_and(|chooser| chooser.takes_one());
        let after = self.working.last();
        self.on_pane(id, |pane, _| {
            pane.chose(after);
            let chosen = pane.chosen_mut();
            chosen.apply(change);
            if is_one && chosen.len() > 1 {
                let last = chosen.anchor().filter(|key| chosen.contains(key));
                if let Some(last) = last.or(chosen.first()).cloned() {
                    chosen.select(last);
                }
            }
        });
        self.chose_others(cx);
    }

    /// Has the folder of the column `list` as the place of the pane `id`,
    /// with what is chosen in it.
    pub(crate) fn turn_to_column(&mut self, id: PaneId, list: ListId, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id).filter(|pane| pane.list() != list) else { return };
        let Some(column) = pane.listed(list) else { return };
        let (to, chosen) = (column.place().clone(), column.chosen.keys().to_vec());
        self.go(id, to, Left { chosen, sight: None }, cx);
    }

    /// Goes `onward` into the folder that is chosen in the pane `id`, whose
    /// column is there, or back out to the one it is in.
    fn across(&mut self, id: PaneId, onward: bool, cx: &mut Cx<Atlas>) {
        let Some(pane) = self.pane(id) else { return };
        let own = pane.columns().position(|column| column.id() == pane.list());
        let beside =
            own.and_then(|own| if onward { own.checked_add(1) } else { own.checked_sub(1) });
        let Some(column) = beside.and_then(|at| pane.columns().nth(at)) else { return };
        let mut chosen = column.chosen.keys().to_vec();
        if onward {
            chosen.extend(column.keys().first().cloned());
        }
        let sight = chosen.first().cloned().map(Sight::Anywhere);
        self.go(id, column.place().clone(), Left { chosen, sight }, cx);
    }
}
