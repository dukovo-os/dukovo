// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Spread (desktopd(8)): every window of the desktops that show, side by
//! side, on every screen at once. This model says where the windows go
//! ([`places`](mod@places)), which of them match what is typed, which one is
//! chosen, and what the window server is asked: the windows move as its
//! scenes. `panels/spread.rs` shows the field, the labels and the edge over
//! them.
//!
//! Places are in the lengths of a panel, which the person's text size makes
//! larger, so that the gaps and labels grow with the text; the scenes are in
//! the screen's points.

pub mod places;

use std::collections::HashSet;

use dukui::layout::{Point, Rect, Size, Vector};
use dukui::shell::{SceneKind, SceneStep, SceneTarget, SceneTold, ShellRequest, WHOLE};
use window_protocols::shell::ScreenId;

use self::places::{Direction, Shape, next, places};
use crate::taskbar;
use crate::views::{Area, Entry, present};

/// The most windows that one screen shows, the last used: more are too small
/// to tell apart.
const SPREAD_MOST: usize = 64;

/// How much of the picture behind the windows shows, of [`WHOLE`].
const GROUND: u32 = 350;

/// How much of a minimized window shows, as dimmed as its card in Alt+Tab.
const DIMMED: u32 = 600;

/// How much of a window shows that does not match what is typed.
const FADED: u32 = 120;

/// How long the windows take to move.
const MOVE_MS: u32 = 200;

/// The room at the top for the field, and at the edges.
pub const FIELD_ROW: f64 = 44.0;
const EDGE: f64 = 24.0;

/// One screen of Spread.
#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    /// The screen.
    pub screen: ScreenId,
    /// As the windows are laid out on it.
    area: Area,
    /// The windows on it that are not minimized.
    entries: Vec<Entry>,
    /// Where each of them goes, in lengths.
    places: Vec<Rect>,
    /// Whether the window server moves this screen's windows.
    scene: bool,
    /// Whether they are where they were last told to go.
    arrived: bool,
}

/// Spread while it is open, and while its windows go back.
#[derive(Clone, Debug, PartialEq)]
pub struct Spread {
    /// The screen whose panel has the keyboard and the field.
    screen: ScreenId,
    /// For the key that spreads one app's windows.
    only: Option<taskbar::Key>,
    /// The person's text size, as a factor.
    text: f64,
    boards: Vec<Board>,
    query: String,
    /// The windows that match the query, if something is typed.
    found: Option<HashSet<u64>>,
    chosen: Option<u64>,
    rest: Option<(u64, (i32, i32))>,
    moved: bool,
    closing: bool,
    /// Whether minimized windows are among them (`spread.minimized`).
    minimized: bool,
}

/// The windows of `entries` that the board of `screen` shows.
fn on_board(
    entries: &[Entry],
    screen: ScreenId,
    only: Option<&taskbar::Key>,
    minimized: bool,
) -> Vec<Entry> {
    entries
        .iter()
        .filter(|entry| entry.screen == screen && (minimized || !entry.minimized))
        .filter(|entry| only.is_none_or(|key| entry.key == *key))
        .take(SPREAD_MOST)
        .cloned()
        .collect()
}

/// Where each of `entries` goes within `room`, in lengths, at the person's
/// text size `text` as a factor.
pub(crate) fn arranged_places(room: Rect, entries: &[Entry], text: f64) -> Vec<Rect> {
    let shapes: Vec<Shape> = entries
        .iter()
        .map(|entry| Shape {
            id: entry.id,
            place: Rect::new(
                Point::new(entry.place.left() / text, entry.place.top() / text),
                Size::new(entry.place.width() / text, entry.place.height() / text),
            ),
        })
        .collect();
    places(room, &shapes)
}

/// What of `entry` moves a place, a label or what is over the window.
fn shown(entry: &Entry) -> (u64, &str, &str, Rect, (bool, bool), bool, bool) {
    let Entry { id, title, app, place, stuck, paused, private, minimized, .. } = entry;
    (*id, title, app, *place, (*stuck, *paused), *private, *minimized)
}

impl Board {
    /// The room that the windows lie in, in lengths: the screen less the
    /// taskbar, the field's row and the edges.
    fn room(&self, text: f64) -> Rect {
        let (top, whole) = (FIELD_ROW + EDGE, self.area.room(text));
        let size = Size::new(whole.width - 2.0 * EDGE, whole.height - top - EDGE);
        Rect::new(Point::new(EDGE, top), size)
    }

    fn set_entries(&mut self, entries: Vec<Entry>, text: f64) {
        self.places = arranged_places(self.room(text), &entries, text);
        self.entries = entries;
    }

    /// Where on the screen `place` of its panel lies, at the text size
    /// `text` as a factor.
    #[must_use]
    pub fn on_screen(&self, place: Rect, text: f64) -> Rect {
        self.area.on_screen(place, text)
    }

    /// Its windows, each with its place in the panel, in lengths.
    pub fn windows(&self) -> impl Iterator<Item = (&Entry, Rect)> {
        self.entries.iter().zip(self.places.iter().copied())
    }

    /// Whether its windows are where they were told to go, so that their
    /// labels show.
    #[must_use]
    pub fn arrived(&self) -> bool {
        self.arrived
    }
}

impl Spread {
    /// Spread over `areas`, with the field on `screen`, of the windows of
    /// `entries`, or with `only_app` those of the app of the present window.
    /// `text` is the person's text size as a factor.
    #[must_use]
    pub fn open(
        screen: ScreenId,
        areas: &[Area],
        entries: &[Entry],
        only_app: bool,
        text: f64,
    ) -> Spread {
        let present = present(entries).map(|at| &entries[at]);
        let only = present.filter(|_| only_app).map(|entry| entry.key.clone());
        let boards = areas
            .iter()
            .map(|&area| {
                let mut board = Board {
                    screen: area.screen,
                    area,
                    entries: Vec::new(),
                    places: Vec::new(),
                    scene: false,
                    arrived: false,
                };
                board.set_entries(on_board(entries, area.screen, only.as_ref(), false), text);
                board
            })
            .collect();
        let chosen = present.filter(|entry| !entry.minimized).map(|entry| entry.id);
        let mut spread = Spread {
            screen,
            only,
            text,
            boards,
            query: String::new(),
            found: None,
            chosen,
            rest: None,
            moved: false,
            closing: false,
            minimized: false,
        };
        spread.keep_choice();
        spread
    }

    /// Has minimized windows among them or not, of `entries`, before the
    /// scenes begin.
    pub fn set_minimized(&mut self, minimized: bool, entries: &[Entry]) {
        self.minimized = minimized;
        for board in &mut self.boards {
            let now = on_board(entries, board.screen, self.only.as_ref(), minimized);
            board.set_entries(now, self.text);
        }
        self.keep_choice();
    }

    /// The setting of the minimized windows is `minimized` while it is open:
    /// the screens whose windows it changes are laid out again.
    pub fn follow_minimized(&mut self, minimized: bool, entries: &[Entry]) -> Vec<ShellRequest> {
        if self.closing || minimized == self.minimized {
            return Vec::new();
        }
        self.set_minimized(minimized, entries);
        self.commit(|_| true)
    }

    /// The screen with the field and the keyboard.
    #[must_use]
    pub fn screen(&self) -> ScreenId {
        self.screen
    }

    /// The screens it covers.
    #[must_use]
    pub fn boards(&self) -> &[Board] {
        &self.boards
    }

    /// The board of `screen`, while it has a panel.
    #[must_use]
    pub fn board(&self, screen: ScreenId) -> Option<&Board> {
        self.boards.iter().find(|board| board.screen == screen)
    }

    /// Whether it is on its way out, with its panels empty.
    #[must_use]
    pub fn closing(&self) -> bool {
        self.closing
    }

    /// Whether it is done on every screen.
    #[must_use]
    pub fn over(&self) -> bool {
        self.boards.is_empty()
    }

    /// Whether any screen has a window.
    #[must_use]
    pub fn any_window(&self) -> bool {
        self.boards.iter().any(|board| !board.entries.is_empty())
    }

    /// What is typed in the field.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// The chosen window.
    #[must_use]
    pub fn chosen(&self) -> Option<&Entry> {
        self.windows().find(|entry| Some(entry.id) == self.chosen)
    }

    /// Whether the window `id` matches what is typed.
    #[must_use]
    pub fn matches(&self, id: u64) -> bool {
        self.found.as_ref().is_none_or(|found| found.contains(&id))
    }

    /// How many windows match, of how many there are.
    #[must_use]
    pub fn count(&self) -> (usize, usize) {
        let matching = self.windows().filter(|entry| self.matches(entry.id)).count();
        (matching, self.windows().count())
    }

    /// Every window, screen by screen, each screen's in the order of use.
    fn windows(&self) -> impl Iterator<Item = &Entry> {
        self.boards.iter().flat_map(|board| &board.entries)
    }

    /// Chooses the first window that matches where the chosen one does not.
    fn keep_choice(&mut self) {
        let fits = self.chosen().is_some_and(|entry| self.matches(entry.id));
        if !fits {
            let first = self.windows().find(|entry| self.matches(entry.id)).map(|entry| entry.id);
            self.chosen = first;
        }
    }

    /// The step that moves the windows of `board` to their places.
    fn step(&self, board: &Board) -> SceneStep {
        let targets = board.windows().map(|(entry, place)| SceneTarget {
            window: entry.id,
            place: board.area.target(place, self.text),
            strength: match (self.matches(entry.id), entry.minimized) {
                (false, _) => FADED,
                (true, true) => DIMMED,
                (true, false) => WHOLE,
            },
        });
        SceneStep { targets: targets.collect(), front: None, ground: GROUND, duration_ms: MOVE_MS }
    }

    /// The scenes of the screens that `which` picks, begun or moved on.
    fn commit(&mut self, which: impl Fn(&Board) -> bool) -> Vec<ShellRequest> {
        let picked: Vec<usize> = (0..self.boards.len())
            .filter(|&at| {
                let board = &self.boards[at];
                (board.scene || !board.entries.is_empty()) && which(board)
            })
            .collect();
        let requests = picked
            .iter()
            .map(|&at| {
                let board = &self.boards[at];
                ShellRequest::Scene(board.screen, SceneKind::Spread, self.step(board))
            })
            .collect();
        picked.iter().for_each(|&at| self.boards[at].scene = true);
        requests
    }

    /// Begins the scenes.
    pub fn begin(&mut self) -> Vec<ShellRequest> {
        self.commit(|_| true)
    }

    /// `query` is typed, which the windows of `found` match.
    pub fn typed(&mut self, query: &str, found: HashSet<u64>) -> Vec<ShellRequest> {
        if self.closing {
            return Vec::new();
        }
        query.clone_into(&mut self.query);
        self.found = (!query.trim().is_empty()).then_some(found);
        self.keep_choice();
        self.commit(|_| true)
    }

    /// The windows that match what is typed, each with its place among all
    /// screens in points.
    fn candidates(&self) -> (Vec<u64>, Vec<Rect>) {
        self.boards
            .iter()
            .flat_map(|board| {
                board.windows().map(move |(entry, place)| {
                    let (left, top) = board.area.at;
                    let place = board.on_screen(place, self.text);
                    let among = Vector::new(f64::from(left), f64::from(top));
                    (entry.id, Rect::new(place.origin + among, place.size))
                })
            })
            .filter(|(id, _)| self.matches(*id))
            .unzip()
    }

    /// An arrow was pressed.
    pub fn arrow(&mut self, direction: Direction) {
        let (ids, rects) = self.candidates();
        let from = ids.iter().position(|&id| Some(id) == self.chosen);
        if let Some(at) = from.and_then(|from| next(&rects, from, direction)) {
            self.chosen = Some(ids[at]);
        }
    }

    /// The pointer is over the window `id`, at `point` of it. It chooses
    /// only once it has moved from where it lay as Spread came.
    pub fn hover(&mut self, id: u64, point: (i32, i32)) {
        match self.rest {
            None => self.rest = Some((id, point)),
            Some(rest) => self.moved |= rest != (id, point),
        }
        if self.moved && self.matches(id) && !self.closing {
            self.chosen = Some(id);
        }
    }

    /// Shows the window `id`, if it matches, and closes.
    pub fn show(&mut self, id: u64) -> Vec<ShellRequest> {
        if self.closing || !self.matches(id) {
            return Vec::new();
        }
        let mut requests = vec![ShellRequest::Activate(id)];
        requests.extend(self.close());
        requests
    }

    /// Shows the chosen window.
    pub fn enter(&mut self) -> Vec<ShellRequest> {
        self.chosen.map_or_else(Vec::new, |id| self.show(id))
    }

    /// Asks the window `id` to close, if it matches.
    pub fn close_window(&mut self, id: u64) -> Vec<ShellRequest> {
        if self.closing || !self.matches(id) {
            return Vec::new();
        }
        if self.chosen == Some(id) {
            let ids: Vec<u64> =
                self.windows().map(|entry| entry.id).filter(|&id| self.matches(id)).collect();
            let at = ids.iter().position(|&other| other == id).unwrap_or(0);
            self.chosen = ids.get((at + 1) % ids.len().max(1)).copied();
        }
        vec![ShellRequest::Close(id)]
    }

    /// Delete with an empty field closes the chosen window.
    pub fn delete(&mut self) -> Vec<ShellRequest> {
        match self.chosen.filter(|_| self.query.is_empty()) {
            Some(id) => self.close_window(id),
            None => Vec::new(),
        }
    }

    /// Takes the windows back. A screen without a scene is done at once.
    pub fn close(&mut self) -> Vec<ShellRequest> {
        if self.closing {
            return Vec::new();
        }
        self.closing = true;
        self.boards.retain(|board| board.scene);
        let leave = |board: &Board| ShellRequest::LeaveScene(board.screen, MOVE_MS);
        self.boards.iter().map(leave).collect()
    }

    /// Takes the windows back at once, as something else opens over them.
    #[must_use]
    pub fn end(&self) -> Vec<ShellRequest> {
        let scenes = self.boards.iter().filter(|board| board.scene);
        scenes.map(|board| ShellRequest::EndScene(board.screen)).collect()
    }

    /// The window server told of the scene of `screen`.
    pub fn told(&mut self, screen: ScreenId, told: SceneTold) {
        match told {
            SceneTold::Arrived => {
                let closing = self.closing;
                if let Some(board) = self.boards.iter_mut().find(|board| board.screen == screen) {
                    board.arrived = !closing;
                }
            }
            // One that was asked for by the view before this one says nothing
            // of this.
            SceneTold::Left if !self.closing => {}
            SceneTold::Left | SceneTold::Closed => {
                self.boards.retain(|board| board.screen != screen);
                // A screen without windows has no scene to be told of: it is
                // done with the others, as when fingers took them back.
                if !self.boards.iter().any(|board| board.scene) {
                    self.boards.clear();
                }
            }
        }
    }

    /// The windows are now `entries`, of which what is typed matches those of
    /// `found`. Places are worked out again where something of a screen's
    /// windows changed.
    pub fn refresh(&mut self, entries: &[Entry], found: HashSet<u64>) -> Vec<ShellRequest> {
        if self.closing {
            return Vec::new();
        }
        let before = self.found.clone();
        if self.found.is_some() {
            self.found = Some(found);
        }
        let (only, text) = (self.only.clone(), self.text);
        let mut changed = Vec::new();
        for at in 0..self.boards.len() {
            let board = &self.boards[at];
            let now = on_board(entries, board.screen, only.as_ref(), self.minimized);
            let same = now.len() == board.entries.len()
                && now.iter().all(|e| board.entries.iter().any(|old| shown(old) == shown(e)));
            let found_before = |id| before.as_ref().is_none_or(|found| found.contains(&id));
            let faded = now.iter().any(|e| found_before(e.id) != self.matches(e.id));
            if same && !faded {
                continue;
            }
            changed.push(board.screen);
            self.boards[at].set_entries(now, text);
        }
        self.keep_choice();
        self.commit(|board| changed.contains(&board.screen))
    }

    /// The person's text size, as a factor.
    #[must_use]
    pub fn text(&self) -> f64 {
        self.text
    }

    /// The screens are now `areas`. One that is gone is done, one of
    /// another size has its windows laid out again, and Spread closes where
    /// the screen with the field is gone: no other panel has the keyboard.
    pub fn screens(&mut self, areas: &[Area]) -> Vec<ShellRequest> {
        self.boards.retain(|board| areas.iter().any(|area| area.screen == board.screen));
        if !areas.iter().any(|area| area.screen == self.screen) {
            return self.close();
        }
        let mut changed = Vec::new();
        for board in &mut self.boards {
            let Some(area) = areas.iter().find(|area| area.screen == board.screen) else {
                continue;
            };
            if board.area == *area {
                continue;
            }
            board.area = *area;
            let entries = std::mem::take(&mut board.entries);
            board.set_entries(entries, self.text);
            changed.push(board.screen);
        }
        if self.closing {
            return Vec::new();
        }
        self.commit(|board| changed.contains(&board.screen))
    }
}

#[cfg(test)]
mod tests;
