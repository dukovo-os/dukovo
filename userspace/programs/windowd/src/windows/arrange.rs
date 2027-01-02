// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Arranging the windows of a screen's desktop into the zones of a
//! layout, and putting them back.
//!
//! What was arranged is remembered per screen until it is put back or
//! another arrangement takes its place: where each arranged window was,
//! and how all windows of the desktop lay once it was done, to tell
//! whether the person has changed that since.

use smithay::desktop::Window;
use smithay::output::Output;
use smithay::utils::{Logical, Point};

use super::layouts::Layout;
use super::zones::{Fills, Splits};
use super::{Framed, Restore, Windows};
use crate::shell::Shell;

/// How a window lies.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lies {
    window: Window,
    fills: Fills,
    /// Where the corner of a window that fills nothing is. A window that
    /// fills a zone or the screen is where that is.
    at: Option<Point<i32, Logical>>,
    minimized: bool,
}

impl Lies {
    fn of(framed: &Framed) -> Lies {
        let fills = framed.fills();
        let at = (fills == Fills::Nothing).then_some(framed.at);
        Lies { window: framed.window.clone(), fills, at, minimized: framed.minimized }
    }
}

/// What a window that is arranged was like before.
#[derive(Debug)]
struct Before {
    window: Window,
    fills: Fills,
    restore: Restore,
}

/// An arrangement of a screen's desktop.
#[derive(Debug)]
pub struct Arranged {
    /// The desktop's number, which stays its own as others move and close
    /// ([`super::desks::Row::numbers`]).
    desk: u32,
    splits: Splits,
    before: Vec<Before>,
    put: Vec<Lies>,
}

impl Windows {
    /// Whether the desktop the screen named `screen` shows was arranged,
    /// and every window there lies as it was put: none has opened,
    /// closed or moved since.
    pub fn arranged(&self, screen: &str) -> bool {
        let Some(arranged) = self.arranged.get(screen) else { return false };
        let row = self.row(screen);
        let now = self.lying(screen, row.shown());
        row.numbers().get(row.shown()) == Some(&arranged.desk)
            && now.len() == arranged.put.len()
            && now.iter().all(|lies| arranged.put.contains(lies))
    }

    /// How each window on the desktop at `desk` of the screen named
    /// `screen` lies.
    fn lying(&self, screen: &str, desk: usize) -> Vec<Lies> {
        let here = |framed: &&Framed| framed.screen == screen && framed.desk == desk;
        self.framed.iter().filter(here).map(Lies::of).collect()
    }

    /// The windows that show on the screen named `screen` and can be
    /// arranged, the last used first.
    fn arrangeable(&self, screen: &str) -> Vec<Window> {
        let desk = self.row(screen).shown();
        let shows = |framed: &&Framed| {
            framed.screen == screen
                && framed.desk == desk
                && !framed.minimized
                && !framed.behind
                && !framed.full
                && framed.parent.is_none()
        };
        self.by_use().into_iter().filter(shows).map(|framed| framed.window.clone()).collect()
    }

    fn index_of(&self, window: &Window) -> Option<usize> {
        self.framed.iter().position(|framed| framed.window == *window)
    }

    /// Arranges the windows that show on the screen named `screen` into
    /// the zones of `layout`. An arrangement that still holds is put back
    /// first, so that one after the other leads to where they first were.
    fn arrange_on(&mut self, screen: &str, layout: Layout) {
        if self.arranged(screen) {
            self.put_back_arranged(screen);
        }
        let windows = self.arrangeable(screen);
        self.lay_in(screen, layout, &windows);
    }

    /// Has each of `windows`, wherever it is, go into its zone of `layout` on
    /// the desktop that the screen named `screen` shows. An arrangement that
    /// still holds is put back first, as when the person arranges them.
    pub fn arrange_these(&mut self, screen: &str, layout: Layout, windows: &[Window]) {
        if self.arranged(screen) {
            self.put_back_arranged(screen);
        }
        let desk = self.row(screen).shown();
        for window in windows {
            let there = |framed: &Framed| framed.screen == screen && framed.desk == desk;
            if !self.framed(window).is_some_and(there) {
                self.move_to_desk(window, screen, desk);
            }
            self.unminimize(window);
        }
        self.lay_in(screen, layout, windows);
    }

    /// Puts the first of `windows`, which show on the screen named `screen`,
    /// into the zones of `layout`.
    fn lay_in(&mut self, screen: &str, layout: Layout, windows: &[Window]) {
        let windows = &windows[..windows.len().min(layout.zones().len())];
        if windows.is_empty() {
            return;
        }
        let row = self.row(screen);
        let desk = row.shown();
        let splits = self.splits_of(screen, desk);
        let before = windows.iter().filter_map(|window| {
            let framed = self.framed(window)?;
            let window = window.clone();
            Some(Before { window, fills: framed.fills(), restore: framed.restore })
        });
        let before = before.collect();
        for (window, zone) in windows.iter().zip(layout.zones()) {
            self.snap_in(window, screen, layout, *zone);
        }
        // Those without a zone stay beneath, and the last used in front.
        for window in windows.iter().rev() {
            self.raise_family(window);
        }
        let put = self.lying(screen, desk);
        let desk = row.numbers()[desk];
        self.arranged.insert(screen.to_owned(), Arranged { desk, splits, before, put });
    }

    /// Puts the windows that were arranged on the screen named `screen`,
    /// and still lie so, back where they were. Where their desktop closed,
    /// they are among those of another one, and stay.
    fn put_back_arranged(&mut self, screen: &str) {
        let Some(arranged) = self.arranged.remove(screen) else { return };
        let Some(desk) = self.row(screen).place_of(arranged.desk) else { return };
        self.desks.splits.insert((screen.to_owned(), desk), arranged.splits);
        let now = self.lying(screen, desk);
        let stays = |before: &&Before| {
            let of = |lies: &&Lies| lies.window == before.window;
            now.iter().find(of).is_some_and(|lies| arranged.put.contains(lies))
        };
        for before in arranged.before.iter().filter(stays) {
            self.put_back_one(screen, before);
        }
        self.follow_splits(screen, desk, None);
    }

    fn put_back_one(&mut self, screen: &str, before: &Before) {
        let Some(index) = self.index_of(&before.window) else { return };
        let Some(on) = self.screens().into_iter().find(|(name, _)| name == screen) else { return };
        match before.fills {
            Fills::Zone(zone) => self.snap_on(index, &on, zone),
            Fills::All => self.maximize_on(index, self.work_of(&on)),
            Fills::Nothing | Fills::Screen => return self.restore(&before.window),
        }
        self.framed[index].restore = before.restore;
    }
}

impl Shell {
    /// Has the windows that show on `screen`'s desktop go into the zones
    /// of `layout`, the last used first; with none, gives them back the
    /// places they had.
    pub fn arrange(&mut self, screen: &Output, layout: Option<Layout>) {
        match layout {
            Some(layout) => self.windows.arrange_on(&screen.name(), layout),
            None => self.windows.put_back_arranged(&screen.name()),
        }
        self.changed.windows = true;
    }
}
