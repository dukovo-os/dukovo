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
    desk: usize,
    splits: Splits,
    before: Vec<Before>,
    put: Vec<Lies>,
}

/// What `count` windows are arranged as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// There is nothing to arrange.
    Nothing,
    /// The one window is maximized.
    Maximize,
    /// The first windows go into the zones of this layout.
    Into(Layout),
}

fn plan(count: usize) -> Plan {
    match count {
        0 => Plan::Nothing,
        1 => Plan::Maximize,
        2 => Plan::Into(Layout::Halves),
        3 => Plan::Into(Layout::Stacked),
        _ => Plan::Into(Layout::Quarters),
    }
}

impl Windows {
    /// Whether the desktop the screen named `screen` shows was arranged,
    /// and every window there lies as it was put: none has opened,
    /// closed or moved since.
    #[allow(dead_code, reason = "the shell's protocol tells it of each screen")]
    pub fn arranged(&self, screen: &str) -> bool {
        let Some(arranged) = self.arranged.get(screen) else { return false };
        let now = self.lying(screen, arranged.desk);
        self.row(screen).shown() == arranged.desk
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
                && !framed.full
                && framed.parent.is_none()
        };
        self.by_use().into_iter().filter(shows).map(|framed| framed.window.clone()).collect()
    }

    fn index_of(&self, window: &Window) -> Option<usize> {
        self.framed.iter().position(|framed| framed.window == *window)
    }

    /// Arranges the windows that show on the screen named `screen`. An
    /// arrangement that still holds stays.
    fn arrange_on(&mut self, screen: &str) {
        if self.arranged(screen) {
            return;
        }
        let mut windows = self.arrangeable(screen);
        let desk = self.row(screen).shown();
        let splits = self.splits_of(screen, desk);
        let plan = plan(windows.len());
        windows.truncate(match plan {
            Plan::Nothing => return,
            Plan::Maximize => 1,
            Plan::Into(layout) => layout.zones().len(),
        });
        let before = windows.iter().filter_map(|window| {
            let framed = self.framed(window)?;
            let window = window.clone();
            Some(Before { window, fills: framed.fills(), restore: framed.restore })
        });
        let before = before.collect();
        match plan {
            Plan::Into(layout) => {
                for (window, zone) in windows.iter().zip(layout.zones()) {
                    self.snap_in(window, screen, layout, *zone);
                }
            }
            _ => self.maximize(&windows[0]),
        }
        // Those without a zone stay beneath, and the last used in front.
        for window in windows.iter().rev() {
            self.raise_family(window);
        }
        let put = self.lying(screen, desk);
        self.arranged.insert(screen.to_owned(), Arranged { desk, splits, before, put });
    }

    /// Puts the windows that were arranged on the screen named `screen`,
    /// and still lie so, back where they were.
    fn put_back_arranged(&mut self, screen: &str) {
        let Some(arranged) = self.arranged.remove(screen) else { return };
        self.desks.splits.insert((screen.to_owned(), arranged.desk), arranged.splits);
        let now = self.lying(screen, arranged.desk);
        let stays = |before: &&Before| {
            let of = |lies: &&Lies| lies.window == before.window;
            now.iter().find(of).is_some_and(|lies| arranged.put.contains(lies))
        };
        for before in arranged.before.iter().filter(stays) {
            self.put_back_one(screen, before);
        }
        self.follow_splits(screen, arranged.desk, None);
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
    /// With `on`, has the windows that show on `screen`'s desktop go into
    /// the zones of a layout by how many there are, the last used first;
    /// without, gives them back the places they had.
    #[allow(dead_code, reason = "the shell's protocol asks for it")]
    pub fn arrange(&mut self, screen: &Output, on: bool) {
        if on {
            self.windows.arrange_on(&screen.name());
        } else {
            self.windows.put_back_arranged(&screen.name());
        }
        self.changed.windows = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_goes_by_how_many_windows_there_are() {
        assert_eq!(plan(0), Plan::Nothing);
        assert_eq!(plan(1), Plan::Maximize);
        assert_eq!(plan(2), Plan::Into(Layout::Halves));
        assert_eq!(plan(3), Plan::Into(Layout::Stacked));
        assert_eq!(plan(4), Plan::Into(Layout::Quarters));
        assert_eq!(plan(9), Plan::Into(Layout::Quarters));
    }
}
