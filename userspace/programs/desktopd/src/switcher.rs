// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Alt+Tab's panel (desktopd(8)): which windows it lists, which one is
//! chosen, where each card or line lies in it, and what a key or the
//! pointer asks of the window server. It draws nothing:
//! `panels/switcher.rs` shows it.
//!
//! Lengths are those of a panel, which the person's text size makes larger,
//! so that the panel falls back to a list where the cards no longer fit.

use dukui::layout::{Point, Rect, Size};
use dukui::shell::ShellRequest;
use window_protocols::shell::ScreenId;

use crate::views::{Entry, present};

/// The most windows that show as cards: more are a list, which is read
/// faster than rows of small pictures.
pub const CARDS_MOST: usize = 24;

/// The share of the screen's width and height that the panel takes at most.
const SHARE: f64 = 0.8;

/// The room between the panel's edge and what is in it, its line included.
const EDGE: f64 = 11.0;

/// How far they are from its sides, which are wider.
const SIDE: f64 = 35.0;

/// The room between two cards, and between two rows.
const GAP: f64 = 8.0;

/// The room of a card between its edge and its picture, its line included.
pub const INSET: f64 = 7.0;

/// How high the icon and title over a picture are.
pub const TITLE: f64 = 20.0;

/// The room between the title and the picture.
pub const UNDER_TITLE: f64 = 5.0;

/// How high a card's picture is, and how narrow and wide it can be.
pub const PICTURE: f64 = 150.0;
const PICTURE_LEAST: f64 = 120.0;
const PICTURE_MOST: f64 = 324.0;

/// The shape of a window that has no size yet.
const SHAPE: f64 = 1.5;

/// How high a card is.
const CARD: f64 = INSET + TITLE + UNDER_TITLE + PICTURE + INSET;

/// How high a line of the list is, how wide the list is, and the room
/// around its lines.
const LINE: f64 = 28.0;
const LIST: f64 = 440.0;
const LIST_EDGE: f64 = 9.0;

/// What a key asks of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// Tab and the key above it, back with Shift, and the arrows to the sides:
    /// one window on or back.
    Step(i32),
    /// Up and Down: a row on or back.
    Row(i32),
    /// Home.
    First,
    /// End.
    Last,
    /// Delete, which closes the chosen window.
    Delete,
}

/// Where everything of the panel lies.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrangement {
    /// How large the panel is.
    pub size: Size,
    /// Whether the windows are cards, or else lines of a list.
    pub cards: bool,
    /// The windows that show, by their place among the entries, each with
    /// its box in the panel, in a language that is read from left to right.
    pub windows: Vec<(usize, Rect)>,
}

/// Alt+Tab's panel while it is open.
#[derive(Clone, Debug, PartialEq)]
pub struct Switcher {
    screen: ScreenId,
    /// For the key that goes through one app's windows.
    only: Option<crate::taskbar::Key>,
    /// The size of its screen.
    room: Size,
    entries: Vec<Entry>,
    chosen: usize,
    /// Where the pointer was first seen, on which window and at which point
    /// of it, until it moves from there.
    rest: Option<(u64, (i32, i32))>,
    moved: bool,
    /// The first line of the list that shows.
    first: usize,
    over: bool,
}

/// The windows of `entries` that the panel lists.
fn listed(entries: Vec<Entry>, only: Option<&crate::taskbar::Key>) -> Vec<Entry> {
    match only {
        Some(key) => entries.into_iter().filter(|entry| entry.key == *key).collect(),
        None => entries,
    }
}

/// Where the choice begins: `number` steps from the `present` window, or
/// from before the first and after the last where none has the keyboard.
fn start(entries: &[Entry], number: i32) -> usize {
    let present = entries.iter().position(|entry| entry.active && !entry.minimized);
    let from = match present {
        Some(at) => at as i64,
        None if number > 0 => -1,
        None => 0,
    };
    // At least one entry: the panel does not open without.
    (from + i64::from(number)).rem_euclid(entries.len() as i64) as usize
}

/// How wide the card of `entry` is, whose picture has the window's shape.
fn card_width(entry: &Entry) -> f64 {
    let (width, height) = (entry.place.width(), entry.place.height());
    let shape = if width > 0.0 && height > 0.0 { width / height } else { SHAPE };
    (PICTURE * shape).round().clamp(PICTURE_LEAST, PICTURE_MOST) + 2.0 * INSET
}

/// The cards in rows of at most `inner`, each row in the middle of the
/// widest; none if a card is wider than that.
fn rows(entries: &[Entry], inner: f64) -> Option<Arrangement> {
    let mut rows: Vec<(f64, Vec<(usize, f64)>)> = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let width = card_width(entry);
        if width > inner {
            return None;
        }
        match rows.last_mut() {
            Some((used, row)) if *used + GAP + width <= inner => {
                *used += GAP + width;
                row.push((at, width));
            }
            _ => rows.push((width, vec![(at, width)])),
        }
    }
    let widest = rows.iter().map(|row| row.0).fold(0.0, f64::max);
    let mut windows = Vec::with_capacity(entries.len());
    for (line, (used, row)) in rows.iter().enumerate() {
        let mut left = SIDE + ((widest - used) / 2.0).floor();
        let top = EDGE + line as f64 * (CARD + GAP);
        for &(at, width) in row {
            windows.push((at, Rect::new(Point::new(left, top), Size::new(width, CARD))));
            left += width + GAP;
        }
    }
    let height = rows.len() as f64 * (CARD + GAP) - GAP + 2.0 * EDGE;
    Some(Arrangement { size: Size::new(widest + 2.0 * SIDE, height), cards: true, windows })
}

impl Switcher {
    /// The panel on `screen`, of the size `room`, that lists `entries`, or
    /// with `only_app` those of the app of the present window, with the
    /// choice `number` steps from the present window. None where there is
    /// no window to list.
    #[must_use]
    pub fn open(
        screen: ScreenId,
        room: Size,
        entries: Vec<Entry>,
        only_app: bool,
        number: i32,
    ) -> Option<Switcher> {
        let only = present(&entries).filter(|_| only_app).map(|at| entries[at].key.clone());
        let entries = listed(entries, only.as_ref());
        if entries.is_empty() {
            return None;
        }
        let chosen = start(&entries, number);
        let mut switcher = Switcher {
            screen,
            only,
            room,
            entries,
            chosen,
            rest: None,
            moved: false,
            first: 0,
            over: false,
        };
        switcher.follow_choice();
        Some(switcher)
    }

    /// The screen it is on.
    #[must_use]
    pub fn screen(&self) -> ScreenId {
        self.screen
    }

    /// The windows it lists.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The chosen window.
    #[must_use]
    pub fn chosen(&self) -> Option<&Entry> {
        self.entries.get(self.chosen)
    }

    /// The place of the chosen window among the entries.
    #[must_use]
    pub fn chosen_at(&self) -> usize {
        self.chosen
    }

    /// Whether it is done and its panel is to close.
    #[must_use]
    pub fn over(&self) -> bool {
        self.over
    }

    /// Where everything of the panel lies.
    #[must_use]
    pub fn arrangement(&self) -> Arrangement {
        let most = Size::new(self.room.width * SHARE, self.room.height * SHARE);
        if self.entries.len() <= CARDS_MOST
            && let Some(cards) = rows(&self.entries, most.width - 2.0 * SIDE)
            && cards.size.height <= most.height
        {
            return cards;
        }
        self.lines(most)
    }

    /// The list, as far as it shows in `most`.
    fn lines(&self, most: Size) -> Arrangement {
        let width = LIST.min(most.width);
        let page = self.page().min(self.entries.len());
        let windows = (self.first..self.entries.len().min(self.first + page)).map(|at| {
            let top = LIST_EDGE + (at - self.first) as f64 * LINE;
            let line =
                Rect::new(Point::new(LIST_EDGE, top), Size::new(width - 2.0 * LIST_EDGE, LINE));
            (at, line)
        });
        let size = Size::new(width, page as f64 * LINE + 2.0 * LIST_EDGE);
        Arrangement { size, cards: false, windows: windows.collect() }
    }

    /// How many lines of the list show at once.
    fn page(&self) -> usize {
        let most = (self.room.height * SHARE - 2.0 * LIST_EDGE) / LINE;
        (most.max(1.0)) as usize
    }

    /// Scrolls the list so that the chosen line shows.
    fn follow_choice(&mut self) {
        let page = self.page();
        let most = self.entries.len().saturating_sub(page);
        self.first =
            self.first.min(self.chosen).max((self.chosen + 1).saturating_sub(page)).min(most);
    }

    fn choose(&mut self, at: usize) {
        self.chosen = at;
        self.follow_choice();
    }

    /// The place `by` windows on from the chosen one, around the ends.
    fn stepped(&self, by: i32) -> usize {
        let count = self.entries.len() as i64;
        (self.chosen as i64 + i64::from(by)).rem_euclid(count) as usize
    }

    /// The card a row `by` from the chosen one that lies nearest under or
    /// over it, or the chosen one where there is no such row.
    fn row_on(&self, by: i32) -> usize {
        let arrangement = self.arrangement();
        if !arrangement.cards {
            return self.stepped(by);
        }
        let cards = &arrangement.windows;
        let here = cards[self.chosen].1;
        let top = here.top() + f64::from(by.signum()) * (CARD + GAP);
        let away = |card: &Rect| (card.center().x - here.center().x).abs();
        cards
            .iter()
            .filter(|(_, card)| (card.top() - top).abs() < 1.0)
            .min_by(|a, b| away(&a.1).total_cmp(&away(&b.1)))
            .map_or(self.chosen, |(at, _)| *at)
    }

    /// A key was pressed in the panel.
    pub fn key(&mut self, key: Key) -> Vec<ShellRequest> {
        match key {
            Key::Step(by) => self.choose(self.stepped(by)),
            Key::Row(by) => self.choose(self.row_on(by)),
            Key::First => self.choose(0),
            Key::Last => self.choose(self.entries.len() - 1),
            Key::Delete => {
                return self.chosen().map(|e| e.id).map_or_else(Vec::new, |id| self.close(id));
            }
        }
        Vec::new()
    }

    /// The pointer is over the window `id`, at `point` of its card. It
    /// chooses only once it has moved from where it lay as the panel came.
    pub fn hover(&mut self, id: u64, point: (i32, i32)) {
        match self.rest {
            None => self.rest = Some((id, point)),
            Some(rest) => self.moved |= rest != (id, point),
        }
        if self.moved
            && let Some(at) = self.entries.iter().position(|entry| entry.id == id)
        {
            self.choose(at);
        }
    }

    /// Asks the window `id` to close. The choice goes on to the next one if
    /// it was chosen; the list loses the window only once the window server
    /// says so.
    pub fn close(&mut self, id: u64) -> Vec<ShellRequest> {
        if self.chosen().is_some_and(|entry| entry.id == id) {
            self.choose(self.stepped(1));
        }
        vec![ShellRequest::Close(id)]
    }

    /// Shows the window `id` and is done.
    pub fn show(&mut self, id: u64) -> Vec<ShellRequest> {
        self.over = true;
        vec![ShellRequest::Activate(id)]
    }

    /// What holds it chose again, with fingers that went further: the choice
    /// is `number` steps from the present window.
    pub fn hold(&mut self, number: i32) {
        self.choose(start(&self.entries, number));
    }

    /// Alt was let go: the chosen window shows.
    pub fn let_go(&mut self) -> Vec<ShellRequest> {
        match self.chosen().map(|entry| entry.id) {
            Some(id) => self.show(id),
            None => Vec::new(),
        }
    }

    /// Closes it and changes nothing.
    pub fn cancel(&mut self) {
        self.over = true;
    }

    /// The windows are now `entries`, of every app.
    pub fn refresh(&mut self, entries: Vec<Entry>) {
        let chosen = self.chosen().map(|entry| entry.id);
        self.entries = listed(entries, self.only.as_ref());
        if self.entries.is_empty() {
            self.over = true;
            return;
        }
        let kept = self.entries.iter().position(|entry| Some(entry.id) == chosen);
        // What was after a window that is gone has its place.
        self.choose(kept.unwrap_or(self.chosen.min(self.entries.len() - 1)));
    }
}

#[cfg(test)]
mod tests;
