// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tabs, windows, and two folders side by side.

use dukui::Cx;
use file_kit::places::Where;
use settings_file::files::NewIn;

use crate::commands::{About, OnTab};
use crate::common::CommonCommand;
use crate::halves::Halves;
use crate::pane::{Left, Pane};
use crate::tabs::{Beside, TabId, Tabs};
use crate::window::Atlas;

impl Atlas {
    /// The tab that `about` is of, or the one that shows.
    pub(super) fn tab_of(&self, about: &About) -> TabId {
        match about {
            About::Tab(tab) => *tab,
            _ => self.tabs.shown().id,
        }
    }

    pub(crate) fn on_tab(&mut self, tab: TabId, said: OnTab, cx: &mut Cx<Atlas>) {
        match said {
            OnTab::Show => {
                self.tabs.show(tab);
                self.wake(cx);
            }
            OnTab::Close => self.close_tab(tab, cx),
            OnTab::MoveTo(at) => self.tabs.move_to(tab, at),
            OnTab::Dropped(data) => {
                let place = self.tabs.get(tab).map(|tab| tab.holds.used().place().clone());
                if let Some(place) = place {
                    self.drop_on(&place, &data, cx);
                }
            }
        }
    }

    /// Another window at the same place.
    pub(super) fn new_window(&mut self, cx: &mut Cx<Atlas>) {
        cx.open_window(self.beside(Halves::of(self.used().twin())));
    }

    /// A tab where a new window begins.
    pub(super) fn new_tab(&mut self, cx: &mut Cx<Atlas>) {
        let first = self.common.get().first_place();
        self.open_tab(first, Left::default(), Beside::Shown, cx);
    }

    /// Opens a tab at `place`. A chooser, which has one alone, goes there.
    pub(crate) fn open_tab(
        &mut self,
        place: Where,
        coming: Left,
        beside: Beside,
        cx: &mut Cx<Atlas>,
    ) {
        if self.chooser.is_some() {
            self.use_goes(place, coming, cx);
            return;
        }
        let pane = Pane::at(place, coming, &self.common.get());
        self.open_tab_with(Halves::of(pane), beside, cx);
    }

    fn open_tab_with(&mut self, halves: Halves, beside: Beside, cx: &mut Cx<Atlas>) {
        self.note_opened(&halves, cx);
        self.tabs.open(halves, beside);
        self.wake(cx);
    }

    /// Opens a window at `place`.
    pub(super) fn open_window(&mut self, place: Where, coming: Left, cx: &mut Cx<Atlas>) {
        let pane = Pane::at(place, coming, &self.common.get());
        cx.open_window(self.beside(Halves::of(pane)));
    }

    /// Has the window begin again with a single tab that holds `halves`.
    pub(crate) fn begin_with(&mut self, halves: Halves, cx: &mut Cx<Atlas>) {
        self.note_opened(&halves, cx);
        self.tabs = Tabs::of(halves);
        self.wake(cx);
    }

    /// Opens what another program or the command line asked for as the
    /// settings say: each of `all` in a tab, or in a window.
    pub(crate) fn open_as_set(&mut self, all: impl Iterator<Item = Halves>, cx: &mut Cx<Atlas>) {
        let in_tabs = self.common.get().files().new_in == NewIn::Tab;
        for halves in all {
            if in_tabs {
                self.open_tab_with(halves, Beside::Shown, cx);
            } else {
                cx.open_window(self.beside(halves));
            }
        }
    }

    /// Has the place in use of `halves` among those that were opened last.
    pub(crate) fn note_opened(&self, halves: &Halves, cx: &mut Cx<Atlas>) {
        let place = halves.used().place().clone();
        cx.send(&self.common, CommonCommand::Opened(place));
    }

    /// Closes the tab, and the window with the last one.
    pub(super) fn close_tab(&mut self, tab: TabId, cx: &mut Cx<Atlas>) {
        if self.tabs.close(tab) {
            self.wake(cx);
        } else {
            cx.close_window();
        }
    }

    pub(super) fn close_others(&mut self, tab: TabId, cx: &mut Cx<Atlas>) {
        self.tabs.close_others(tab);
        self.wake(cx);
    }

    pub(super) fn reopen(&mut self, cx: &mut Cx<Atlas>) {
        self.tabs.reopen();
        self.wake(cx);
    }

    pub(super) fn turn_tabs(&mut self, by: isize, cx: &mut Cx<Atlas>) {
        self.tabs.turn(by);
        self.wake(cx);
    }

    pub(super) fn pin(&mut self, tab: TabId) {
        if let Some(pinned) = self.tabs.get(tab).map(|tab| tab.pinned) {
            self.tabs.pin(tab, !pinned);
        }
    }

    pub(super) fn duplicate_tab(&mut self, tab: TabId, cx: &mut Cx<Atlas>) {
        if let Some(twin) = self.tabs.get(tab).map(|tab| tab.holds.twin()) {
            self.tabs.show(tab);
            self.tabs.open(twin, Beside::Shown);
            self.wake(cx);
        }
    }

    pub(super) fn tab_to_window(&mut self, tab: TabId, cx: &mut Cx<Atlas>) {
        if let Some(mut halves) = self.tabs.take_out(tab) {
            halves.rest();
            cx.open_window(self.beside(halves));
            self.wake(cx);
        }
    }

    /// Shows what the tab holds beside the tab in front; of the one in
    /// front itself, the tab after it, or the one before the last.
    pub(super) fn tab_beside(&mut self, tab: TabId, cx: &mut Cx<Atlas>) {
        let front = self.tabs.shown().id;
        let near = || {
            let at = self.tabs.place(front)?;
            let near = self.tabs.iter().nth(at + 1);
            near.or_else(|| self.tabs.iter().nth(at.checked_sub(1)?)).map(|tab| tab.id)
        };
        let Some(other) = (if tab == front { near() } else { Some(tab) }) else { return };
        if let Some(mut halves) = self.tabs.take_out(other) {
            self.tabs.show(front);
            // Of two sides the one in use comes along; the other stays a
            // tab.
            if let Some(left) = halves.part() {
                self.tabs.open(Halves::of(left), Beside::Behind);
            }
            self.halves_mut().put_beside(halves.into_used());
            self.wake(cx);
        }
    }

    /// Makes a tab of the side that is not in use.
    pub(super) fn sides_to_tabs(&mut self, cx: &mut Cx<Atlas>) {
        if let Some(other) = self.halves_mut().part() {
            self.tabs.open(Halves::of(other), Beside::Behind);
            self.wake(cx);
        }
    }

    /// Shows the same folder at the other side too, or the one in use
    /// alone.
    pub(super) fn two_sides(&mut self, cx: &mut Cx<Atlas>) {
        if self.halves_mut().part().is_none() {
            let twin = self.used().twin();
            self.halves_mut().put_beside(twin);
        }
        self.wake(cx);
    }

    pub(super) fn other_side(&mut self, cx: &mut Cx<Atlas>) {
        self.halves_mut().cross();
        cx.focus(self.used().list());
    }
}
