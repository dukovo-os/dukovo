// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The windows that are kept on top, and how the windows lie over one
//! another.
//!
//! A window the person or its program keeps on top lies over every window
//! that is not, and under the desktop's panels. A full-screen window that
//! the person works in covers its whole screen, the kept windows with it:
//! a film is not to have a note over it. A kept window they turn to after
//! that lies over the full-screen one until they turn back.

use smithay::desktop::Window;
use window_frame::Shape;

use super::Windows;
use crate::titlebar::TitleBar;

/// Where a window lies among the others, from the back to the front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// A window that is not kept on top.
    Plain,
    /// One that is, on a screen that a full-screen window covers.
    KeptBelow,
    /// The full-screen window that covers its screen, and its dialogs.
    Covers,
    /// A window that is kept on top.
    Kept,
}

impl Windows {
    /// Whether `window` is kept on top: its program or the person keeps
    /// it, or a window it is a dialog of.
    pub(super) fn kept_above(&self, window: &Window) -> bool {
        self.with_parents(window).any(|window| TitleBar::of(window).above())
    }

    /// When the person last worked in `window`, a window it is a dialog of
    /// or a dialog of either.
    fn last_worked_in(&self, window: &Window) -> u64 {
        let family = self.family_of(&self.root(window));
        family.iter().filter_map(|window| Some(self.framed(window)?.used)).max().unwrap_or(0)
    }

    /// The full-screen window that covers the screen named `screen`: the
    /// one in front there of those that are not kept on top, if that is
    /// full screen or a dialog of one that is.
    fn covers(&self, screen: &str) -> Option<Window> {
        let on = |window: &&Window| {
            !self.kept_above(window)
                && self.framed(window).is_some_and(|framed| framed.screen == screen)
        };
        let front = self.space.elements().rev().find(on)?;
        let full = |window: &&Window| {
            self.framed(window).is_some_and(|framed| framed.layout.shape == Shape::Full)
        };
        self.with_parents(front).find(full).cloned()
    }

    fn rank(&self, window: &Window) -> Rank {
        let screen = self.framed(window).map_or("", |framed| &framed.screen);
        let covers = self.covers(screen);
        match (self.kept_above(window) && !self.yields_to_pane(window), covers) {
            (false, Some(full)) if self.with_parents(window).any(|of| *of == full) => Rank::Covers,
            (false, _) => Rank::Plain,
            (true, Some(full)) if self.last_worked_in(&full) > self.last_worked_in(window) => {
                Rank::KeptBelow
            }
            (true, _) => Rank::Kept,
        }
    }

    /// Has the windows lie over one another as those that are kept on top
    /// ask, each kind in the order it is in.
    pub fn restack(&mut self) {
        if !self.space.elements().any(|window| self.kept_above(window)) {
            return;
        }
        let now: Vec<Window> = self.space.elements().cloned().collect();
        let mut ranked: Vec<(Rank, Window)> =
            now.iter().map(|window| (self.rank(window), window.clone())).collect();
        ranked.sort_by_key(|(rank, _)| *rank);
        let first = now.iter().zip(&ranked).position(|(now, (_, then))| now != then);
        for (_, window) in ranked.iter().skip(first.unwrap_or(now.len())) {
            self.space.raise_element(window, false);
        }
    }

    /// The window the keyboard goes to when its window goes: the one in
    /// front that is not kept on top, which never takes it by itself, or
    /// else the one in front. Of one that lies in a place of an app's window
    /// it is that window, as nobody went into the place.
    pub fn next_for_keys(&self) -> Option<Window> {
        let ordinary = self.space.elements().rev().find(|window| !self.kept_above(window));
        let next = ordinary.cloned().or_else(|| self.front())?;
        let holder = self.pane_of(&next).and_then(|pane| self.parent(pane)).cloned();
        Some(holder.unwrap_or(next))
    }
}
