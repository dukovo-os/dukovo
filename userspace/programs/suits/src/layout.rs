// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where everything stands, in window units: the cards of each game's
//! table, the status strip's buttons, the end-of-game card and the menu.
//!
//! The drawing, the pointer and the keyboard's cursor all ask this module
//! where a pile or a button is, so what the player sees is what a click
//! hits. A [`Layout`] is made from the table as it is, because a long
//! column squeezes its cards (the face-down ones first, then the face-up
//! ones) to stay on the table.

use crate::pyramid;
use crate::rules::{Pile, PileId, PileKind, Table};
use crate::session::{Kind, Playing};
use crate::tripeaks;

/// How wide the window opens, in window units.
pub const WINDOW_WIDTH: i32 = 960;
/// How high the window opens.
pub const WINDOW_HEIGHT: i32 = 680;
/// The narrowest the window may be made: Spider's ten columns still have
/// cards of a readable size, and the strip holds its buttons.
pub const MIN_WIDTH: i32 = 800;
/// The lowest the window may be made: the menu still fits its rows.
pub const MIN_HEIGHT: i32 = 560;
/// The height of the status strip.
pub const STRIP_HEIGHT: f32 = 40.0;
/// A card is 5 wide by 7 tall.
pub const ASPECT: f32 = 1.4;

/// The gap between columns, as a part of a card's width.
const GAP: f32 = 0.28;
/// The gap between Spider's columns, which are many.
const SPIDER_GAP: f32 = 0.12;
/// The gap between FreeCell's columns.
const FREECELL_GAP: f32 = 0.2;
/// The gap between the cards of one row of TriPeaks or of Pyramid.
const ROW_GAP: f32 = 0.06;
/// How far each row of TriPeaks and of Pyramid steps down, as a part of a
/// card's height: a row lies over the lower half of the one above.
const ROW_STEP: f32 = 0.5;
/// The gap between Pyramid and the piles beside it, as a part of a card's
/// width.
const SIDE_GAP: f32 = 0.35;
/// The side margin, as a part of a card's width.
const MARGIN: f32 = 0.2;
/// Where cards of a column step to, as parts of a card's width: after a
/// face-down card, after a face-up one, and the least a squeezed column
/// steps by.
const DOWN_STEP: f32 = 0.1;
const UP_STEP: f32 = 0.28;
const LEAST_DOWN: f32 = 0.03;
const LEAST_UP: f32 = 0.05;

/// A rectangle in window units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    /// The left edge.
    pub x: f32,
    /// The top edge.
    pub y: f32,
    /// The width.
    pub w: f32,
    /// The height.
    pub h: f32,
}

impl Frame {
    /// The frame of `w` by `h` at (`x`, `y`).
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Frame {
        Frame { x, y, w, h }
    }

    /// The right edge.
    #[must_use]
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    /// The bottom edge.
    #[must_use]
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Whether the point is inside.
    #[must_use]
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    /// The middle.
    #[must_use]
    pub fn middle(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// The least frame holding both.
    #[must_use]
    pub fn union(&self, other: &Frame) -> Frame {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Frame::new(x, y, self.right().max(other.right()) - x, self.bottom().max(other.bottom()) - y)
    }

    /// The area both share.
    #[must_use]
    pub fn overlap(&self, other: &Frame) -> f32 {
        let across = self.right().min(other.right()) - self.x.max(other.x);
        let down = self.bottom().min(other.bottom()) - self.y.max(other.y);
        if across > 0.0 && down > 0.0 { across * down } else { 0.0 }
    }

    /// The frame moved by (`dx`, `dy`).
    #[must_use]
    pub fn moved(&self, dx: f32, dy: f32) -> Frame {
        Frame::new(self.x + dx, self.y + dy, self.w, self.h)
    }

    /// The frame grown by `by` on every side.
    #[must_use]
    pub fn grown(&self, by: f32) -> Frame {
        Frame::new(self.x - by, self.y - by, self.w + 2.0 * by, self.h + 2.0 * by)
    }
}

/// One pile and where its cards stand.
#[derive(Clone, Debug)]
pub struct Placed {
    /// The pile.
    pub id: PileId,
    /// Where its first card, or the empty place, stands.
    pub place: Frame,
    /// Where each card stands, the bottom first.
    pub cards: Vec<Frame>,
    /// Whether the cards of the pile show beside or over one another, so
    /// that each is drawn; the others show their top card.
    pub fanned: bool,
}

/// The table of a game, laid out.
#[derive(Clone, Debug)]
pub struct Layout {
    kind: Kind,
    card: (f32, f32),
    placed: Vec<Placed>,
    /// The rows the cursor moves along, the top row first.
    grid: Vec<Vec<PileId>>,
    /// The piles that show an empty place when they are empty.
    marked: Vec<PileId>,
}

impl Layout {
    /// The layout of `game` on a table of `area`.
    #[must_use]
    pub fn new(game: &Playing, area: Frame) -> Layout {
        let table = game.table();
        match game.kind() {
            Kind::Klondike => Layout::klondike(table, game.drawn(), area),
            Kind::Spider => Layout::spider(table, area),
            Kind::FreeCell => Layout::freecell(table, area),
            Kind::TriPeaks => Layout::tripeaks(table, area),
            Kind::Pyramid => Layout::pyramid(table, area),
        }
    }

    fn base(kind: Kind, card: (f32, f32)) -> Layout {
        Layout { kind, card, placed: Vec::new(), grid: Vec::new(), marked: Vec::new() }
    }

    /// Which game it is laid out for.
    #[must_use]
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// A card's size.
    #[must_use]
    pub fn card(&self) -> (f32, f32) {
        self.card
    }

    /// The piles, in the order they are drawn.
    #[must_use]
    pub fn placed(&self) -> &[Placed] {
        &self.placed
    }

    /// The rows of piles the cursor moves along.
    #[must_use]
    pub fn grid(&self) -> &[Vec<PileId>] {
        &self.grid
    }

    /// The piles that show an empty place when they are empty.
    #[must_use]
    pub fn marked(&self) -> &[PileId] {
        &self.marked
    }

    /// The pile `id`, if the layout has it.
    #[must_use]
    pub fn pile(&self, id: PileId) -> Option<&Placed> {
        self.placed.iter().find(|placed| placed.id == id)
    }

    /// Where card number `index` of pile `id` stands, or the pile's empty
    /// place for an index past its cards.
    #[must_use]
    pub fn card_frame(&self, id: PileId, index: usize) -> Option<Frame> {
        let placed = self.pile(id)?;
        Some(placed.cards.get(index).copied().unwrap_or(placed.place))
    }

    /// The frame round the cards of pile `id` from number `from` up to its
    /// top, or its empty place if it has none.
    #[must_use]
    pub fn span(&self, id: PileId, from: usize) -> Option<Frame> {
        let placed = self.pile(id)?;
        let mut cards = placed.cards.iter().skip(from);
        let Some(first) = cards.next() else { return Some(placed.place) };
        Some(cards.fold(*first, |all, card| all.union(card)))
    }

    /// The card under the point, topmost first: its pile and number.
    #[must_use]
    pub fn card_at(&self, x: f32, y: f32) -> Option<(PileId, usize)> {
        for placed in self.placed.iter().rev() {
            let shown = if placed.fanned { 0 } else { placed.cards.len().saturating_sub(1) };
            for index in (shown..placed.cards.len()).rev() {
                if placed.cards[index].contains(x, y) {
                    return Some((placed.id, index));
                }
            }
            // The empty places of the peaks and of Pyramid lie over cards of
            // the row above, which a click there is for.
            let shows_empty =
                placed.id.kind != PileKind::Column || self.marked.contains(&placed.id);
            if placed.cards.is_empty() && shows_empty && placed.place.contains(x, y) {
                return Some((placed.id, 0));
            }
        }
        None
    }

    /// The pile among `candidates` that `dropped` covers most, if it covers
    /// a quarter of a card of any.
    #[must_use]
    pub fn drop_target(&self, dropped: &Frame, candidates: &[PileId]) -> Option<PileId> {
        let least = self.card.0 * self.card.1 / 4.0;
        candidates
            .iter()
            .filter_map(|&id| {
                let area = dropped.overlap(&self.span(id, 0)?);
                (area >= least).then_some((id, area))
            })
            .max_by(|one, other| one.1.total_cmp(&other.1))
            .map(|(id, _)| id)
    }

    /// The pile next to `id` along its row, `step` places on, which is -1
    /// or 1, going round past the ends.
    #[must_use]
    pub fn along(&self, id: PileId, step: isize) -> Option<PileId> {
        let row = self.grid.iter().find(|row| row.contains(&id))?;
        let at = row.iter().position(|&one| one == id)? as isize;
        let next = (at + step).rem_euclid(row.len() as isize);
        row.get(next as usize).copied()
    }

    /// The pile in the row above or below `id`'s that stands nearest
    /// across, or `None` when `id` is in the top (or bottom) row.
    #[must_use]
    pub fn across(&self, id: PileId, up: bool) -> Option<PileId> {
        let at = self.grid.iter().position(|row| row.contains(&id))?;
        let row = if up { self.grid.get(at.checked_sub(1)?)? } else { self.grid.get(at + 1)? };
        let middle = self.pile(id)?.place.middle().0;
        row.iter().copied().min_by(|&one, &other| {
            let away = |pile: PileId| {
                self.pile(pile).map_or(f32::MAX, |placed| (placed.place.middle().0 - middle).abs())
            };
            away(one).total_cmp(&away(other))
        })
    }

    /// The width of a card and the side margin, for a row of `columns`
    /// columns with `gap` between, on a table of `width`.
    fn fit(columns: usize, gap: f32, width: f32) -> f32 {
        width / (columns as f32 + (columns as f32 - 1.0) * gap + 2.0 * MARGIN)
    }

    /// Lays a column of `pile` from (`x`, `y`) with `room` below `y`, and
    /// squeezes it to fit.
    fn column(pile: &Pile, x: f32, y: f32, card: (f32, f32), room: f32) -> Placed {
        let (w, h) = card;
        let downs = pile.len() - pile.up_count();
        let ups = pile.up_count();
        let (mut down, mut up) = (DOWN_STEP * w, UP_STEP * w);
        let reach = room - h;
        let natural = downs as f32 * down + ups.saturating_sub(1) as f32 * up;
        if natural > reach {
            if downs > 0 {
                down = ((reach - ups.saturating_sub(1) as f32 * up) / downs as f32)
                    .clamp(LEAST_DOWN * w, down);
            }
            let used = downs as f32 * down;
            if used + ups.saturating_sub(1) as f32 * up > reach && ups > 1 {
                up = ((reach - used) / (ups - 1) as f32).clamp(LEAST_UP * w, up);
            }
        }
        let mut cards = Vec::with_capacity(pile.len());
        let mut at = y;
        for slot in pile.cards() {
            cards.push(Frame::new(x, at, w, h));
            at += if slot.up { up } else { down };
        }
        Placed { id: pile.id(), place: Frame::new(x, y, w, h), cards, fanned: true }
    }

    /// A pile whose cards lie on one another at `place`, the top ones a
    /// little apart to show their number.
    fn heap(pile: &Pile, place: Frame, depth: f32) -> Placed {
        let count = pile.len();
        let cards = (0..count)
            .map(|index| {
                let below = (count - 1 - index).min(2) as f32;
                place.moved(-below * depth, -below * depth)
            })
            .collect();
        Placed { id: pile.id(), place, cards, fanned: false }
    }

    /// A pile whose last `shown` cards fan to the right.
    fn fan(pile: &Pile, place: Frame, shown: usize, step: f32) -> Placed {
        let count = pile.len();
        let cards = (0..count)
            .map(|index| {
                let from_top = count - 1 - index;
                let beside =
                    shown.saturating_sub(1).saturating_sub(from_top.min(shown.saturating_sub(1)));
                let across = if from_top < shown { beside as f32 * step } else { 0.0 };
                place.moved(across, 0.0)
            })
            .collect();
        Placed { id: pile.id(), place, cards, fanned: true }
    }

    fn klondike(table: &Table, drawn: usize, area: Frame) -> Layout {
        let by_width = Layout::fit(7, GAP, area.w);
        let by_height = area.h / (0.15 + 1.4 + 0.22 + 3.6 + 0.1);
        let w = by_width.min(by_height).floor().max(24.0);
        let card = (w, w * ASPECT);
        let gap = GAP * w;
        let left = area.x + (area.w - (7.0 * w + 6.0 * gap)) / 2.0;
        let x = |column: usize| left + column as f32 * (w + gap);
        let top = area.y + 0.15 * w;
        let columns_top = top + card.1 + 0.22 * w;
        let room = area.bottom() - columns_top - 0.1 * w;
        let mut layout = Layout::base(Kind::Klondike, card);
        let stock = PileId::new(PileKind::Stock, 0);
        let waste = PileId::new(PileKind::Waste, 0);
        let mut top_row = vec![stock, waste];
        for pile in table.piles() {
            let id = pile.id();
            let placed = match (id.kind, usize::from(id.number)) {
                (PileKind::Stock, _) => {
                    Layout::heap(pile, Frame::new(x(0), top, card.0, card.1), 1.2)
                }
                (PileKind::Waste, _) => {
                    Layout::fan(pile, Frame::new(x(1), top, card.0, card.1), drawn, 0.22 * w)
                }
                (PileKind::Foundation, number) => {
                    top_row.push(id);
                    Layout::heap(pile, Frame::new(x(3 + number), top, card.0, card.1), 0.0)
                }
                (_, number) => Layout::column(pile, x(number), columns_top, card, room),
            };
            layout.marked.push(id);
            layout.placed.push(placed);
        }
        layout.grid = vec![top_row, column_ids(table)];
        layout.order();
        layout
    }

    fn spider(table: &Table, area: Frame) -> Layout {
        let by_width = Layout::fit(10, SPIDER_GAP, area.w);
        let by_height = area.h / (0.15 + 1.4 + 0.3 + 3.2 + 0.1);
        let w = by_width.min(by_height).floor().max(24.0);
        let card = (w, w * ASPECT);
        let gap = SPIDER_GAP * w;
        let left = area.x + (area.w - (10.0 * w + 9.0 * gap)) / 2.0;
        let x = |column: usize| left + column as f32 * (w + gap);
        let top = area.y + 0.15 * w;
        let columns_top = top + card.1 + 0.3 * w;
        let room = area.bottom() - columns_top - 0.1 * w;
        let mut layout = Layout::base(Kind::Spider, card);
        let right = x(9);
        let mut top_row =
            vec![PileId::new(PileKind::Stock, 0), PileId::new(PileKind::Foundation, 0)];
        for pile in table.piles() {
            let id = pile.id();
            let placed = match (id.kind, usize::from(id.number)) {
                (PileKind::Stock, _) => {
                    Layout::heap(pile, Frame::new(x(0), top, card.0, card.1), 4.0)
                }
                (PileKind::Foundation, number) => {
                    let place = Frame::new(right - number as f32 * 0.2 * w, top, card.0, card.1);
                    Layout::heap(pile, place, 0.0)
                }
                (_, number) => Layout::column(pile, x(number), columns_top, card, room),
            };
            layout.placed.push(placed);
        }
        top_row.retain(|id| table.get(*id).is_some());
        layout.marked = vec![PileId::new(PileKind::Foundation, 0)];
        layout.marked.extend(column_ids(table));
        layout.grid = vec![top_row, column_ids(table)];
        layout.order();
        layout
    }

    fn freecell(table: &Table, area: Frame) -> Layout {
        let by_width = Layout::fit(8, FREECELL_GAP, area.w);
        let by_height = area.h / (0.15 + 1.4 + 0.24 + 3.6 + 0.1);
        let w = by_width.min(by_height).floor().max(24.0);
        let card = (w, w * ASPECT);
        let gap = FREECELL_GAP * w;
        let left = area.x + (area.w - (8.0 * w + 7.0 * gap)) / 2.0;
        let x = |column: usize| left + column as f32 * (w + gap);
        let top = area.y + 0.15 * w;
        let columns_top = top + card.1 + 0.24 * w;
        let room = area.bottom() - columns_top - 0.1 * w;
        let mut layout = Layout::base(Kind::FreeCell, card);
        let mut top_row = Vec::new();
        for pile in table.piles() {
            let id = pile.id();
            let placed = match (id.kind, usize::from(id.number)) {
                (PileKind::Cell, number) => {
                    top_row.push(id);
                    Layout::heap(pile, Frame::new(x(number), top, card.0, card.1), 0.0)
                }
                (PileKind::Foundation, number) => {
                    top_row.push(id);
                    Layout::heap(pile, Frame::new(x(4 + number), top, card.0, card.1), 0.0)
                }
                (_, number) => Layout::column(pile, x(number), columns_top, card, room),
            };
            layout.marked.push(id);
            layout.placed.push(placed);
        }
        layout.grid = vec![top_row, column_ids(table)];
        layout.order();
        layout
    }

    /// The peaks, centered, with the stock and the waste under them.
    fn tripeaks(table: &Table, area: Frame) -> Layout {
        let by_width = Layout::fit(10, ROW_GAP, area.w);
        let peaks_rows = 3.0 * ROW_STEP + 1.0;
        let by_height = area.h / (0.15 + peaks_rows * ASPECT + 0.3 + ASPECT + 0.1);
        let w = by_width.min(by_height).floor().max(24.0);
        let card = (w, w * ASPECT);
        let pitch = (1.0 + ROW_GAP) * w;
        let left = area.x + (area.w - (9.0 * pitch + w)) / 2.0;
        let height = (peaks_rows * ASPECT + 0.3 + ASPECT) * w;
        let top = area.y + ((area.h - height) / 2.0).max(0.15 * w);
        let under = top + peaks_rows * card.1 + 0.3 * w;
        let middle = area.x + area.w / 2.0;
        let mut layout = Layout::base(Kind::TriPeaks, card);
        for pile in table.piles() {
            let id = pile.id();
            let index = usize::from(id.number);
            let placed = match id.kind {
                PileKind::Stock => {
                    Layout::heap(pile, Frame::new(middle - 1.2 * w, under, card.0, card.1), 1.2)
                }
                PileKind::Waste => {
                    Layout::heap(pile, Frame::new(middle + 0.2 * w, under, card.0, card.1), 0.0)
                }
                _ => {
                    let (row, across) = tripeaks::spot(index);
                    let place = Frame::new(
                        left + across * pitch,
                        top + row as f32 * ROW_STEP * card.1,
                        card.0,
                        card.1,
                    );
                    Layout::heap(pile, place, 0.0)
                }
            };
            layout.placed.push(placed);
        }
        let mut stops = tripeaks::free_places(table);
        stops.push(PileId::new(PileKind::Stock, 0));
        layout.grid = vec![stops];
        layout.marked = vec![PileId::new(PileKind::Stock, 0), PileId::new(PileKind::Waste, 0)];
        layout
    }

    /// The pyramid, centered, with the stock and the waste on its left and
    /// the discard pile on its right.
    fn pyramid(table: &Table, area: Frame) -> Layout {
        let rows = pyramid::ROWS as f32;
        let wide = rows + (rows - 1.0) * ROW_GAP;
        let by_width = area.w / (wide + 2.0 * (1.0 + SIDE_GAP) + 2.0 * MARGIN);
        let by_height = area.h / (0.15 + ((rows - 1.0) * ROW_STEP + 1.0) * ASPECT + 0.1);
        let w = by_width.min(by_height).floor().max(24.0);
        let card = (w, w * ASPECT);
        let pitch = (1.0 + ROW_GAP) * w;
        let left = area.x + (area.w - (wide * w)) / 2.0;
        let height = ((rows - 1.0) * ROW_STEP + 1.0) * card.1;
        let top = area.y + ((area.h - height) / 2.0).max(0.15 * w);
        let mut layout = Layout::base(Kind::Pyramid, card);
        for pile in table.piles() {
            let id = pile.id();
            let index = usize::from(id.number);
            let placed = match id.kind {
                PileKind::Stock => Layout::heap(
                    pile,
                    Frame::new(left - (1.0 + SIDE_GAP) * w, top, card.0, card.1),
                    1.2,
                ),
                PileKind::Waste => Layout::heap(
                    pile,
                    Frame::new(left - (1.0 + SIDE_GAP) * w, top + card.1 + 0.3 * w, card.0, card.1),
                    0.0,
                ),
                PileKind::Foundation => Layout::heap(
                    pile,
                    Frame::new(left + wide * w + SIDE_GAP * w, top, card.0, card.1),
                    0.0,
                ),
                _ => {
                    let (row, across) = pyramid::spot(index);
                    let place = Frame::new(
                        left + across * pitch,
                        top + row as f32 * ROW_STEP * card.1,
                        card.0,
                        card.1,
                    );
                    Layout::heap(pile, place, 0.0)
                }
            };
            layout.placed.push(placed);
        }
        let mut stops = pyramid::free_piles(table);
        stops.push(PileId::new(PileKind::Stock, 0));
        layout.grid = vec![stops];
        layout.marked = vec![
            PileId::new(PileKind::Stock, 0),
            PileId::new(PileKind::Waste, 0),
            pyramid::DISCARD,
        ];
        layout
    }

    /// Puts the piles in the order they are drawn: the piles that lie
    /// over others last. Spider's foundations lie over one another, the
    /// first on top.
    fn order(&mut self) {
        if self.kind == Kind::Spider {
            self.placed.sort_by_key(|placed| {
                (placed.id.kind == PileKind::Foundation)
                    .then_some(std::cmp::Reverse(placed.id.number))
            });
        }
    }
}

/// The column piles of `table`.
fn column_ids(table: &Table) -> Vec<PileId> {
    table.of(PileKind::Column).iter().map(Pile::id).collect()
}

/// The buttons of the status strip.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StripButton {
    /// Takes back the last move.
    Undo,
    /// Does the last move taken back again.
    Redo,
    /// Shows a move.
    Hint,
    /// Deals again.
    NewDeal,
    /// Goes to the menu.
    Menu,
}

impl StripButton {
    /// The words on the button.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            StripButton::Undo => "Undo",
            StripButton::Redo => "Redo",
            StripButton::Hint => "Hint",
            StripButton::NewDeal => "New deal",
            StripButton::Menu => "Menu",
        }
    }

    /// The buttons of a game's strip, left to right.
    pub const ALL: [StripButton; 5] = [
        StripButton::Undo,
        StripButton::Redo,
        StripButton::Hint,
        StripButton::NewDeal,
        StripButton::Menu,
    ];
}

/// The width of a button with `label`.
fn button_width(label: &str) -> f32 {
    22.0 + 8.0 * label.chars().count() as f32
}

/// The frames of the strip's buttons for a window `width` wide, from the
/// right edge in.
#[must_use]
pub fn strip_buttons(width: f32) -> Vec<(StripButton, Frame)> {
    let mut right = width - 10.0;
    let mut frames: Vec<(StripButton, Frame)> = StripButton::ALL
        .iter()
        .rev()
        .map(|&button| {
            let w = button_width(button.label());
            right -= w;
            let frame = Frame::new(right, 8.0, w, STRIP_HEIGHT - 16.0);
            right -= 8.0;
            (button, frame)
        })
        .collect();
    frames.reverse();
    frames
}

/// The table's area in a window of `size`: all of it under the strip.
#[must_use]
pub fn table_area(size: (f32, f32)) -> Frame {
    Frame::new(0.0, STRIP_HEIGHT, size.0, (size.1 - STRIP_HEIGHT).max(0.0))
}

/// The end-of-game card on a table of `area`, for `lines` rows of words
/// between its subtitle and its buttons.
#[must_use]
pub fn card_frame(area: Frame, lines: usize) -> Frame {
    let h = 100.0 + 24.0 * lines as f32;
    let w = 340.0_f32.min(area.w - 24.0).max(200.0);
    Frame::new(area.x + (area.w - w) / 2.0, area.bottom() - h - 34.0, w, h)
}

/// The frames of the `count` buttons of a card, along its bottom edge.
#[must_use]
pub fn card_buttons(card: &Frame, count: usize) -> Vec<Frame> {
    let gap = 10.0;
    let w =
        ((card.w - 32.0 - gap * (count.saturating_sub(1)) as f32) / count.max(1) as f32).min(110.0);
    let total = w * count as f32 + gap * count.saturating_sub(1) as f32;
    let left = card.x + (card.w - total) / 2.0;
    (0..count)
        .map(|at| Frame::new(left + at as f32 * (w + gap), card.bottom() - 46.0, w, 30.0))
        .collect()
}

/// What a row of the menu is, for laying it out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Row {
    /// The games' tiles.
    Games,
    /// A row of this many choices.
    Chips(usize),
    /// A button.
    Button,
}

/// Where the menu's parts stand.
#[derive(Clone, Debug, Default)]
pub struct MenuPlan {
    /// The title's line.
    pub title: Frame,
    /// The games' tiles.
    pub tiles: Vec<Frame>,
    /// The panel the choices are on.
    pub panel: Frame,
    /// For each row given, in order: the label's frame (a default frame
    /// for the games and the buttons) and the frames of its choices or its
    /// button.
    pub rows: Vec<(Frame, Vec<Frame>)>,
    /// The line of help under the buttons.
    pub help: Frame,
}

const TILE_HEIGHT: f32 = 152.0;
const CHOICE_ROW: f32 = 28.0;
const CHIP_WIDTH: f32 = 112.0;
const LABEL_WIDTH: f32 = 92.0;

impl MenuPlan {
    /// The plan for a window of `size` whose menu has `rows`, in order:
    /// the games first, then the choices, then the buttons.
    #[must_use]
    pub fn new(size: (f32, f32), rows: &[Row]) -> MenuPlan {
        let choices = rows.iter().filter(|row| matches!(row, Row::Chips(_))).count();
        let panel_h = 24.0 + CHOICE_ROW * choices as f32;
        let total = 40.0 + 12.0 + TILE_HEIGHT + 14.0 + panel_h + 16.0 + 32.0 + 12.0 + 16.0;
        let mut y = ((size.1 - total) / 2.0).max(6.0);
        let mut plan = MenuPlan { title: Frame::new(0.0, y, size.0, 40.0), ..MenuPlan::default() };
        y += 52.0;
        let games = Kind::ALL.len() as f32;
        let tile_w = 196.0_f32.min((size.0 - 48.0 - (games - 1.0) * 16.0) / games);
        let left = (size.0 - (games * tile_w + (games - 1.0) * 16.0)) / 2.0;
        plan.tiles = (0..Kind::ALL.len())
            .map(|at| Frame::new(left + at as f32 * (tile_w + 16.0), y, tile_w, TILE_HEIGHT))
            .collect();
        y += TILE_HEIGHT + 14.0;
        let panel_w = 620.0_f32.min(size.0 - 24.0);
        plan.panel = Frame::new((size.0 - panel_w) / 2.0, y, panel_w, panel_h);
        let mut row_y = y + 12.0;
        let buttons = rows.iter().filter(|row| **row == Row::Button).count();
        let button_w = 120.0;
        let button_left =
            (size.0 - (button_w * buttons as f32 + 10.0 * buttons.saturating_sub(1) as f32)) / 2.0;
        let mut button_at = 0;
        let buttons_y = y + panel_h + 16.0;
        for row in rows {
            match *row {
                Row::Games => plan.rows.push((Frame::default(), Vec::new())),
                Row::Chips(count) => {
                    let label = Frame::new(plan.panel.x + 14.0, row_y, LABEL_WIDTH, CHOICE_ROW);
                    let chips = (0..count)
                        .map(|at| {
                            Frame::new(
                                plan.panel.x
                                    + 14.0
                                    + LABEL_WIDTH
                                    + 8.0
                                    + at as f32 * (CHIP_WIDTH + 8.0),
                                row_y + 2.0,
                                CHIP_WIDTH,
                                CHOICE_ROW - 4.0,
                            )
                        })
                        .collect();
                    plan.rows.push((label, chips));
                    row_y += CHOICE_ROW;
                }
                Row::Button => {
                    let frame = Frame::new(
                        button_left + button_at as f32 * (button_w + 10.0),
                        buttons_y,
                        button_w,
                        32.0,
                    );
                    button_at += 1;
                    plan.rows.push((Frame::default(), vec![frame]));
                }
            }
        }
        plan.help = Frame::new(0.0, buttons_y + 32.0 + 12.0, size.0, 16.0);
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::SuitCount;
    use crate::klondike::{Draw, Options, Scoring};
    use crate::pyramid::Passes;
    use crate::session::{Deal, Session};

    fn session(deal: Deal) -> Session {
        Session::new(deal).unwrap()
    }

    const DEALS: [Deal; 5] = [
        Deal::Klondike {
            seed: 3,
            options: Options { draw: Draw::Three, scoring: Scoring::Standard },
        },
        Deal::Spider { seed: 3, suits: SuitCount::Four },
        Deal::FreeCell { number: 11982, cells: 4 },
        Deal::TriPeaks { seed: 3, wrap: true },
        Deal::Pyramid { seed: 3, passes: Passes::Three },
    ];

    fn inside(outer: &Frame, inner: &Frame) -> bool {
        inner.x >= outer.x - 0.01
            && inner.y >= outer.y - 0.01
            && inner.right() <= outer.right() + 0.01
            && inner.bottom() <= outer.bottom() + 0.01
    }

    #[test]
    fn every_card_of_every_game_stands_on_the_table_at_the_least_size_and_larger() {
        for size in [(800.0, 560.0), (960.0, 680.0), (1600.0, 900.0)] {
            let area = table_area(size);
            for deal in DEALS {
                let session = session(deal);
                let layout = Layout::new(session.game(), area);
                for placed in layout.placed() {
                    for card in &placed.cards {
                        let outer = area.grown(2.0);
                        assert!(inside(&outer, card), "{deal:?} at {size:?}: {card:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn cards_are_five_by_seven_and_grow_with_the_window() {
        let small = Layout::new(session(DEALS[0]).game(), table_area((800.0, 560.0)));
        let large = Layout::new(session(DEALS[0]).game(), table_area((1600.0, 900.0)));
        for layout in [&small, &large] {
            let (w, h) = layout.card();
            assert!((h / w - 1.4).abs() < 0.01);
        }
        assert!(large.card().0 > small.card().0);
    }

    #[test]
    fn a_long_column_squeezes_its_face_down_cards_before_its_face_up_ones() {
        use crate::testing::table;
        let long = table(&[(
            PileKind::Column,
            "~2S ~3S ~4S ~5S ~6S ~7S KH QS JH TS 9H 8S 7H 6S 5H 4S 3H 2D AS",
        )]);
        let pile = long.pile(PileId::new(PileKind::Column, 0));
        let card = (100.0, 140.0);
        let spacing = |room: f32, at: usize| {
            let cards = Layout::column(pile, 0.0, 0.0, card, room).cards;
            cards[at + 1].y - cards[at].y
        };
        // With room to spare both steps are what they are made of.
        assert!((spacing(2000.0, 0) - 10.0).abs() < 0.01);
        assert!((spacing(2000.0, 8) - 28.0).abs() < 0.01);
        // A little less room takes it from the face-down cards.
        assert!(spacing(510.0, 0) < 10.0);
        assert!((spacing(510.0, 8) - 28.0).abs() < 0.01);
        // Room too short for those takes it from the face-up ones, and the
        // last card still ends on the table.
        assert!(spacing(380.0, 8) < 28.0);
        let squeezed = Layout::column(pile, 0.0, 0.0, card, 380.0);
        assert!(squeezed.cards.last().unwrap().bottom() <= 380.01);
    }

    #[test]
    fn the_card_under_the_point_is_the_topmost() {
        let area = table_area((960.0, 680.0));
        let session = session(DEALS[0]);
        let layout = Layout::new(session.game(), area);
        let column = PileId::new(PileKind::Column, 6);
        let top = session.table().pile(column).len() - 1;
        let frame = layout.card_frame(column, top).unwrap();
        let (x, y) = frame.middle();
        assert_eq!(layout.card_at(x, y), Some((column, top)));
        let under = layout.card_frame(column, top - 1).unwrap();
        assert_eq!(layout.card_at(under.x + 3.0, under.y + 2.0), Some((column, top - 1)));
        assert_eq!(layout.card_at(-5.0, -5.0), None);
    }

    #[test]
    fn the_cursor_moves_along_a_row_and_across_to_the_nearest_pile() {
        let layout = Layout::new(session(DEALS[0]).game(), table_area((960.0, 680.0)));
        let stock = PileId::new(PileKind::Stock, 0);
        let waste = PileId::new(PileKind::Waste, 0);
        assert_eq!(layout.along(stock, 1), Some(waste));
        assert_eq!(layout.along(stock, -1), Some(PileId::new(PileKind::Foundation, 3)));
        let below = layout.across(stock, false).unwrap();
        assert_eq!(below, PileId::new(PileKind::Column, 0));
        assert_eq!(layout.across(below, true), Some(stock));
        assert_eq!(layout.across(below, false), None);
    }

    #[test]
    fn a_drop_goes_to_the_candidate_it_covers_most_and_to_none_when_it_covers_none() {
        let layout = Layout::new(session(DEALS[0]).game(), table_area((960.0, 680.0)));
        let one = PileId::new(PileKind::Column, 1);
        let two = PileId::new(PileKind::Column, 2);
        let over = layout.span(one, 0).unwrap().moved(8.0, 4.0);
        assert_eq!(layout.drop_target(&over, &[one, two]), Some(one));
        assert_eq!(layout.drop_target(&over, &[two]), None);
    }

    #[test]
    fn the_strip_buttons_stand_in_a_row_inside_the_window() {
        let buttons = strip_buttons(800.0);
        assert_eq!(buttons.len(), StripButton::ALL.len());
        for pair in buttons.windows(2) {
            assert!(pair[0].1.right() < pair[1].1.x);
        }
        assert!(buttons.last().unwrap().1.right() <= 800.0);
    }

    /// The frames of the places of the peaks or the pyramid, numbered.
    fn places(layout: &Layout) -> Vec<Frame> {
        (0..28)
            .map(|number| layout.pile(PileId::new(PileKind::Column, number)).unwrap().place)
            .collect()
    }

    #[test]
    fn the_cards_of_the_peaks_overlap_exactly_the_cards_that_cover_them() {
        for size in [(800.0, 560.0), (960.0, 680.0), (1600.0, 900.0)] {
            let session = session(DEALS[3]);
            let layout = Layout::new(session.game(), table_area(size));
            let frames = places(&layout);
            let (w, h) = layout.card();
            for (one, a) in frames.iter().enumerate() {
                for (two, b) in frames.iter().enumerate().skip(one + 1) {
                    let covered =
                        covering_of(one).contains(&two) || covering_of(two).contains(&one);
                    assert_eq!(a.overlap(b) > 0.0, covered, "{one} and {two} at {size:?}");
                }
            }
            // The upper card is covered by half a card across and half a
            // card down.
            let overlap = frames[0].overlap(&frames[3]);
            assert!((overlap / (w * h) - 0.25).abs() < 0.02, "a quarter of a card at {size:?}");
        }
    }

    /// The places that cover place `upper` of the peaks, by the geometry
    /// of the rows: those of the next row whose middles are half a card
    /// away.
    fn covering_of(upper: usize) -> Vec<usize> {
        let (row, across) = crate::tripeaks::spot(upper);
        (0..28)
            .filter(|&other| {
                let (below, over) = crate::tripeaks::spot(other);
                below == row + 1 && (over - across).abs() < 0.9
            })
            .collect()
    }

    #[test]
    fn the_stock_and_the_waste_stand_centered_under_the_peaks() {
        for size in [(800.0, 560.0), (960.0, 680.0), (1600.0, 900.0)] {
            let area = table_area(size);
            let layout = Layout::new(session(DEALS[3]).game(), area);
            let stock = layout.pile(PileId::new(PileKind::Stock, 0)).unwrap().place;
            let waste = layout.pile(PileId::new(PileKind::Waste, 0)).unwrap().place;
            let lowest = places(&layout).iter().map(Frame::bottom).fold(0.0, f32::max);
            assert!(stock.y >= lowest && waste.y >= lowest, "under the bottom row at {size:?}");
            assert!(stock.right() < waste.x);
            let middle = (stock.x + waste.right()) / 2.0;
            assert!((middle - (area.x + area.w / 2.0)).abs() < 1.0, "centered at {size:?}");
            let widest = places(&layout)[18..].iter().map(Frame::right).fold(0.0, f32::max);
            let first = places(&layout)[18].x;
            assert!(((first + widest) / 2.0 - (area.x + area.w / 2.0)).abs() < 1.0);
        }
    }

    #[test]
    fn the_cards_of_the_pyramid_overlap_the_row_above_by_half_a_card_and_stand_centered() {
        for size in [(800.0, 560.0), (960.0, 680.0), (1600.0, 900.0)] {
            let area = table_area(size);
            let session = session(DEALS[4]);
            let layout = Layout::new(session.game(), area);
            let frames = places(&layout);
            let (w, h) = layout.card();
            for (index, a) in frames.iter().enumerate() {
                let (row, across) = crate::pyramid::spot(index);
                for (other, b) in frames.iter().enumerate().skip(index + 1) {
                    let (below, over) = crate::pyramid::spot(other);
                    let covers = below == row + 1 && (over - across).abs() < 0.9;
                    assert_eq!(a.overlap(b) > 0.0, covers, "{index} and {other} at {size:?}");
                }
            }
            assert!(
                (frames[3].y - frames[0].y - h * 0.5 * 2.0).abs() < 0.5,
                "a row steps half a card"
            );
            assert!((frames[0].overlap(&frames[1]) / (w * h) - 0.25).abs() < 0.02);
            let middle = frames[0].x + w / 2.0;
            assert!((middle - (area.x + area.w / 2.0)).abs() < 1.0, "centered at {size:?}");
            for id in [
                PileId::new(PileKind::Stock, 0),
                PileId::new(PileKind::Waste, 0),
                PileId::new(PileKind::Foundation, 0),
            ] {
                let place = layout.pile(id).unwrap().place;
                assert!(frames.iter().all(|frame| frame.overlap(&place) == 0.0), "{id:?}");
            }
        }
    }

    #[test]
    fn the_cursor_visits_the_free_cards_then_the_stock_in_both_games() {
        let session = session(DEALS[3]);
        let layout = Layout::new(session.game(), table_area((960.0, 680.0)));
        let stops: Vec<PileId> = layout.grid().iter().flatten().copied().collect();
        assert_eq!(stops.len(), 11, "ten cards of the bottom row and the stock");
        assert_eq!(stops[0], PileId::new(PileKind::Column, 18));
        assert_eq!(stops[10], PileId::new(PileKind::Stock, 0));
        assert_eq!(layout.along(stops[10], 1), Some(stops[0]), "the row goes round");
        let session = self::session(DEALS[4]);
        let layout = Layout::new(session.game(), table_area((960.0, 680.0)));
        let stops: Vec<PileId> = layout.grid().iter().flatten().copied().collect();
        assert_eq!(stops.len(), 8, "seven cards of the bottom row and the stock");
        assert_eq!(layout.pile(stops[0]).unwrap().id.kind, PileKind::Column);
    }

    #[test]
    fn a_click_on_a_cleared_place_reaches_the_card_it_lies_over() {
        use crate::testing::table;
        use crate::tripeaks::{self, TriPeaks};
        let mut spec = vec![(PileKind::Stock, ""), (PileKind::Waste, "7H")];
        for number in 0..28 {
            let cards = match number {
                9 => "~3C",
                19 => "5S",
                _ => "",
            };
            spec.push((PileKind::Column, cards));
        }
        let game =
            Playing::TriPeaks(TriPeaks::from_table(table(&spec), tripeaks::Options { wrap: true }));
        let layout = Layout::new(&game, table_area((960.0, 680.0)));
        let upper = layout.card_frame(PileId::new(PileKind::Column, 9), 0).unwrap();
        let cleared = layout.pile(PileId::new(PileKind::Column, 18)).unwrap().place;
        let (x, y) = ((upper.x + cleared.right()) / 2.0, (upper.bottom() + cleared.y) / 2.0);
        assert!(cleared.contains(x, y) && upper.contains(x, y));
        assert_eq!(layout.card_at(x, y), Some((PileId::new(PileKind::Column, 9), 0)));
    }

    #[test]
    fn the_menu_fits_the_least_window_with_the_most_rows() {
        let mut rows = vec![Row::Games];
        rows.extend([Row::Chips(2); 3]);
        rows.extend([Row::Chips(2), Row::Chips(3), Row::Chips(2)]);
        rows.extend([Row::Button; 3]);
        let plan = MenuPlan::new((800.0, 560.0), &rows);
        let window = Frame::new(0.0, 0.0, 800.0, 560.0);
        assert!(inside(&window, &plan.help.grown(-0.5)) || plan.help.bottom() <= 560.0);
        for (_, chips) in &plan.rows {
            for chip in chips {
                assert!(inside(&window, chip));
            }
        }
        for tile in &plan.tiles {
            assert!(inside(&window, tile));
        }
    }
}
