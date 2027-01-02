// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Carries what the app asks of its Terminals to the window server, and says
//! with each frame where they are (ADR 1476).
//!
//! A frame names the panes that are at another place than in the last one
//! ([`Frame::panes`]), so the window server moves a Terminal and the app's own
//! picture around it at once. An app with no pane asks the window server
//! nothing here, and its tree is not walked. Where a Terminal stands wrong,
//! compare [`WindowHost::place_panes`] with what `WAYLAND_DEBUG=1` shows before
//! the frame's commit.
//!
//! [`Frame::panes`]: crate::render::Frame::panes

use std::collections::BTreeMap;

use dukui_platform::Platform;
use dukui_platform::terminal_pane::{Answer, LEAST, Placed, Told};
use dukui_render::geometry::{Rect, Size};

use super::surfaces::FIRST;
use super::{AppHost, Common, WindowHost};
use crate::terminal_pane::{CannotOpen, PaneAsk, Shown, TerminalState};
use crate::{Origin, log};

/// The panes of a window.
#[derive(Debug, Default)]
pub(super) struct Panes {
    /// What the window server was told of each: which opening of it has its
    /// place, and where that is.
    told: BTreeMap<u32, (u32, [i32; 4])>,
    /// One was opened, so its place is told with the next frame.
    pub(super) due: bool,
    /// One is in something that scrolls on its own: each frame tells where it
    /// is.
    pub(super) moving: bool,
}

impl WindowHost {
    /// Takes what the commands of this window asked of its panes to the window
    /// server.
    pub(super) fn send_pane_asks<P: Platform>(&mut self, app: &mut Common<P>) {
        for ask in app.runtime.take_pane_asks(self.root) {
            match ask {
                PaneAsk::Open(ask) if !app.platform.shows_terminals() => {
                    log::info(format_args!("this system shows no Terminal in an app's window"));
                    app.runtime.refuse_terminal(self.root, ask, CannotOpen::NotHere);
                }
                PaneAsk::Open(ask) => {
                    let waker = app.shared.pictures.waker();
                    app.runtime.open_terminal(self.root, ask, waker);
                }
                PaneAsk::Line(ask) => {
                    let Some((pane, number, line)) = app.runtime.line_to_send(ask) else {
                        continue;
                    };
                    if let Err(error) = app.platform.line_in_pane(pane, number, &line) {
                        log::info(format_args!("no line goes to Terminal: {error}"));
                        app.runtime.pane_told(pane, Told::Answer(number, Answer::NotNow));
                    }
                }
                PaneAsk::Back { pane, .. } if pane.state() != TerminalState::OwnWindow => {
                    log::info(format_args!(
                        "cx.bring_back is for a Terminal that has a window of its own, and this \
                         one is {:?}",
                        pane.state()
                    ));
                }
                PaneAsk::Back { pane, .. } => {
                    if let Err(error) = app.platform.take_pane_back(pane.number) {
                        log::info(format_args!("the Terminal does not come back: {error}"));
                    }
                }
            }
        }
    }

    /// The panes that are at another place than in the last frame, each with
    /// its place in points, and which element has each.
    pub(super) fn place_panes<P: Platform>(&mut self, app: &mut Common<P>) -> Vec<Placed> {
        let shown = self.tree.panes();
        if shown.is_empty() && self.panes.told.is_empty() {
            return Vec::new();
        }
        let mut now = BTreeMap::new();
        let mut paths: Vec<&[usize]> = Vec::new();
        for shown in &shown {
            let Some(opening) = app.runtime.pane_opening(shown.pane, self.root) else {
                self.tree.pane_is_at(shown, false);
                continue;
            };
            let first = !now.contains_key(&shown.pane);
            self.tree.pane_is_at(shown, first);
            if first {
                let [_, _, width, height] = self.points(shown.place);
                app.runtime.pane_is_small(shown.pane, width < LEAST.0 || height < LEAST.1);
                now.insert(shown.pane, (opening, self.pane_place(shown)));
                paths.push(&shown.path);
            } else {
                log::debug(format_args!(
                    "two elements of a window are for one pane: the first has the Terminal"
                ));
            }
        }
        // The render thread would scroll it on by a clock of its own, and the
        // Terminal would follow a frame later.
        self.panes.moving = self.tree.go_by_frames(&paths);
        let mut placed: Vec<Placed> = now
            .iter()
            .filter(|(pane, place)| self.panes.told.get(pane) != Some(place))
            .map(|(pane, (_, place))| Placed { pane: *pane, place: *place })
            .collect();
        let gone = self.panes.told.keys().filter(|pane| !now.contains_key(pane));
        placed.extend(gone.map(|pane| Placed { pane: *pane, place: Placed::AWAY }));
        self.panes.told = now;
        self.panes.due = false;
        placed
    }

    /// Where the window server was last told that each pane is.
    #[cfg(feature = "testing")]
    pub(crate) fn pane_places(&self) -> impl Iterator<Item = (u32, [i32; 4])> + '_ {
        self.panes.told.iter().map(|(pane, (_, place))| (*pane, *place))
    }

    /// Where the pane of `shown` is in the window's points: what shows of the
    /// element, unless that is too little for a Terminal or is not in front.
    fn pane_place(&self, shown: &Shown) -> [i32; 4] {
        // A dialog and a popup are surfaces of their own over the window.
        let apart = shown.path.first().is_some_and(|layer| *layer >= FIRST);
        if apart || self.tree.behind_modal(&shown.path) {
            return Placed::AWAY;
        }
        let Some(seen) = self.tree.part_that_shows(&shown.path, shown.place) else {
            return Placed::AWAY;
        };
        let seen = match self.bar_at_foot() {
            // The bar about a step to undo stands over the window's foot, and
            // would be under the Terminal.
            Some(bar) if bar.intersect(&seen).is_some() => {
                let high = (bar.top() - seen.top()).max(0.0);
                Rect::new(seen.origin, Size::new(seen.width(), high))
            }
            _ => seen,
        };
        let place = self.points(seen);
        let [_, _, width, height] = place;
        if width < LEAST.0 || height < LEAST.1 { Placed::AWAY } else { place }
    }

    /// `rect`, which is in logical pixels, in the window's points, with each
    /// edge at the nearest.
    fn points(&self, rect: Rect) -> [i32; 4] {
        let text_size = self.tree.env().text_size;
        #[expect(clippy::cast_possible_truncation, reason = "a place in a window")]
        let at = |logical: f64| (logical * text_size).round() as i32;
        let (left, top) = (at(rect.left()), at(rect.top()));
        [left, top, at(rect.right()) - left, at(rect.bottom()) - top]
    }
}

impl<P: Platform> AppHost<P> {
    /// Takes the folders that are open now to the window server, each with the
    /// pane that it is for.
    pub(super) fn open_panes(&mut self) {
        for (root, ask, folder) in self.app.runtime.take_open_folders() {
            let window = self.windows.iter_mut().find(|window| window.open && window.root == root);
            // What a window that closed asked for is gone with it.
            let Some(window) = window else { continue };
            let app = &mut self.app;
            let pane = ask.pane.number;
            match app.platform.open_pane(pane, window.id, &folder.path, &folder.open) {
                Ok(link) => {
                    app.runtime.terminal_asked(root, &ask, link);
                    // The window server has its place from the next frame on.
                    window.panes.due = true;
                }
                Err(error) => {
                    log::info(format_args!("no Terminal can be asked for: {error}"));
                    app.runtime.refuse_terminal(root, ask, CannotOpen::NotNow);
                }
            }
        }
    }

    /// Takes in what the window server told of the pane `pane`.
    pub(super) fn pane_told(&mut self, pane: u32, told: Told) {
        if told != Told::CommandEnded {
            return self.app.runtime.pane_told(pane, told);
        }
        for window in &self.windows {
            let shown = window.tree.panes();
            let ended = shown.iter().filter(|shown| shown.pane == pane);
            for (shown, view) in ended.zip(&window.view) {
                if let Some(act) = &shown.ended {
                    self.app.runtime.send_act(window.root, view, &shown.path, act, Origin::App);
                }
            }
        }
    }
}
