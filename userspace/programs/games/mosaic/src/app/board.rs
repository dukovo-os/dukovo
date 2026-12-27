// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of a board: the strip, the board itself, and what stands beside
//! or over it.
//!
//! The board is two canvases on each other. The lower one draws the tiles
//! and is drawn again only when a tile changes. The upper one has what moves
//! under the hand: the ring, the tile under the pointer, the presses, the
//! keys and a node for each tile, by which a screen reader plays. A board
//! that has no room for tiles of 16 pixels, or that the person made larger,
//! lies in a scroll.

use std::sync::Arc;

use dukui::access::{Action, Role, State};
use dukui::layout::{Room, Size};
use dukui::prelude::*;
use dukui::render::Pose;
use dukui::widget::{KeyEvent, KeyPhase, PointerButton, PointerEvent, PointerKind, PointerPhase};
use dukui::{Canvas, CanvasCx, CanvasNode};

use super::cover;
use super::play::{Held, Played, Press, Reason, Winning};
use super::scenes;
use super::strip::{described, strip};
use super::window::{AppCommand, Mosaic};
use crate::draw::board::{KEYBOARD, ring};
use crate::draw::field::{LARGEST, SMALLEST};
use crate::draw::{Contrast, Easel, Field, Look, Marks, Shown};
use crate::preferences::Act;
use crate::rules::{Cell, Grid};
use crate::say;

/// The room round a board.
const AROUND: f64 = 8.0;
/// How much larger the tiles get each time.
const ZOOM: f64 = 1.25;
/// The narrowest page on which a loss is explained beside the board.
const BESIDE: f64 = 660.0;
/// How wide the plate that explains it is there, with the room round it.
const SIDE: f64 = 354.0;
/// The room for the plate under a picture that is won.
const UNDER: f64 = 122.0;

/// The page of the board on the table.
pub(super) fn page(window: &Mosaic) -> Element<AppCommand> {
    if window.played.is_none() {
        return Element::empty();
    }
    let area = responsive(|window: &Mosaic, room: Room| {
        window.played.as_ref().map_or_else(Element::empty, |played| area(window, played, room))
    });
    col![strip(), area.height(Length::Fill)].spacing(0.0).context_menu(Mosaic::game_menu)
}

/// What is under the strip.
fn area(window: &Mosaic, played: &Played, room: Room) -> Element<AppCommand> {
    let size = Size::new(room.width(), room.height());
    if played.paused && played.is_on() {
        return cover::paused();
    }
    if let Some(winning) = played.winning {
        return won(window, played, winning, size);
    }
    if played.is_lost() {
        return lost(window, played, size);
    }
    stack![scenes::ground(), table(window, played, size)]
        .overlay(cover::hint(window, played), Anchor::Bottom)
}

/// A board that was lost, with the reason beside it or, in a narrow window,
/// under it.
fn lost(window: &Mosaic, played: &Played, size: Size) -> Element<AppCommand> {
    let mut plate = match &played.reason {
        Reason::Told(told) => Some(cover::reason(told)),
        Reason::Looking { slow: true } => Some(cover::looking()),
        Reason::Looking { slow: false } | Reason::None => None,
    };
    let behind = scenes::beside(&played.seen);
    if size.width >= BESIDE {
        let board = table(window, played, Size::new(size.width - SIDE, size.height));
        let side = scroll(plate).width(Length::Fixed(SIDE)).height(Length::Fill);
        return stack![behind, row![board, side].spacing(0.0)].into_element();
    }
    // Bad luck shows nothing on the board, so the plate has the page.
    let has_steps = matches!(&played.reason, Reason::Told(told) if !told.steps.is_empty());
    if let Some(plate) = plate.take_if(|_| !has_steps) {
        return cover(plate).hiding(behind).into_element();
    }
    // The board keeps the upper part in sight.
    let high = (size.height * 0.5).max(size.height - 330.0);
    let board = table(window, played, Size::new(size.width, high));
    let plate = scroll(plate).align(Align::Center);
    stack![behind, col![board, plate.height(Length::Fill)].spacing(0.0)].into_element()
}

/// A board that is won: its picture spreads over it, takes its place and
/// gets the plate under it.
fn won(window: &Mosaic, played: &Played, winning: Winning, size: Size) -> Element<AppCommand> {
    let grid = played.seen.size.grid();
    let gold = played.seen.day.is_some();
    let frame = if gold { scenes::GOLD } else { 0.0 };
    let (from, to) = {
        let from = fitted(window, grid, size);
        let rest = Size::new(size.width - 2.0 * frame, size.height - UNDER - 2.0 * frame);
        (from, Field::fitting(grid, inner(rest)).min(LARGEST))
    };
    let (kept, seen) = (window.kept.clone(), Arc::clone(&played.seen));
    let picture = window.preferences.get().picture;
    let key = (played.number, winning, picture, size.width.to_bits(), size.height.to_bits());
    let board = canvas(move |painter, cx: &CanvasCx<'_, '_>| {
        let settled = winning.settled();
        // The picture is drawn for the size the board had, and only once it
        // is in its place for that.
        let rest = Size::new(size.width, size.height - UNDER);
        let place = Field::new(grid, to, rest, cx.scale());
        let start = Field::new(grid, from, size, cx.scale());
        let field = if settled >= 1.0 { place } else { start };
        let easel = Easel { kept: &kept, field, look: look(cx) };
        let marks = Marks::default();
        let won = Some((winning.last, winning.spread()));
        let shown = Shown { seen: &seen, picture, marks: &marks, held: &[], won };
        if settled > 0.0 && settled < 1.0 {
            let eased = 1.0 - (1.0 - settled).powi(3);
            easel.glide(painter, cx, &shown, &place, eased);
        } else {
            easel.draw(painter, cx, &shown);
        }
        if gold && settled > 0.0 {
            painter.opacity(settled as f32, |painter| scenes::gold(painter, place.rect()));
        }
    });
    let board = board.redraw_when(&key).describe(say::board(&played.seen)).id("board");
    let behind = scenes::beside(&played.seen).opacity(0.25 + 0.75 * winning.settled());
    let plate = (!winning.is_going()).then(|| cover::won(window, played));
    stack![scenes::ground(), behind, board.width(Length::Fill).height(Length::Fill)]
        .overlay(plate, Anchor::Bottom)
}

/// The room of `size` within the space round a board.
fn inner(size: Size) -> Size {
    Size::new((size.width - 2.0 * AROUND).max(1.0), (size.height - 2.0 * AROUND).max(1.0))
}

/// The side of a tile for a board of `grid` in `size`.
fn fitted(window: &Mosaic, grid: Grid, size: Size) -> f64 {
    let fits = Field::fitting(grid, inner(size)).clamp(SMALLEST, LARGEST);
    (fits * ZOOM.powi(i32::from(window.zoom))).min(LARGEST.max(fits))
}

/// How the canvas's window shows the board.
fn look(cx: &CanvasCx<'_, '_>) -> Look {
    Look::of(cx.scheme(), || Contrast {
        ground: cx.color(Token::Background),
        ink: cx.color(Token::Text),
        mark: cx.color(Token::Accent),
        line: cx.color(Token::Border),
    })
}

/// What of the board's tiles is drawn, and when it is drawn again.
#[derive(Clone, PartialEq)]
struct Drawn {
    number: u64,
    look: u32,
    picture: bool,
    held: Vec<Cell>,
    size: [u64; 3],
}

/// The board as it is played, or after a loss, in a view of `size`.
fn table(window: &Mosaic, played: &Played, size: Size) -> Element<AppCommand> {
    let grid = played.seen.size.grid();
    let cell = fitted(window, grid, size);
    let side = |count: u8| cell * f64::from(count) + 2.0 * AROUND;
    let whole = Size::new(size.width.max(side(grid.columns)), size.height.max(side(grid.rows)));
    let scrolls = whole.width > size.width || whole.height > size.height;
    let lie = move |scale: f64| Field::new(grid, cell, whole, scale);
    let held = played.held_down();
    let marks = match &played.reason {
        Reason::Told(told) => Marks { rings: told.rings.clone(), safe: told.safe.clone() },
        _ => Marks::default(),
    };
    let picture = window.preferences.get().picture;
    let key = Drawn {
        number: played.number,
        look: played.look,
        picture,
        held: held.clone(),
        size: [cell.to_bits(), whole.width.to_bits(), whole.height.to_bits()],
    };
    let (kept, seen) = (window.kept.clone(), Arc::clone(&played.seen));
    let tiles: Canvas<AppCommand> = canvas(move |painter, cx| {
        let easel = Easel { kept: &kept, field: lie(cx.scale()), look: look(cx) };
        let shown = Shown { seen: &seen, picture, marks: &marks, held: &held, won: None };
        easel.draw(painter, cx, &shown);
    });
    let tiles = tiles.redraw_when(&key);
    let (wide, high) = (Length::Fixed(whole.width), Length::Fixed(whole.height));
    let hand = hand(window, played, lie(window.kept.scale()), lie);
    let at = lie(window.kept.scale()).place(played.ring);
    // What scrolls into sight with the ring, in its place.
    let mark = Element::empty()
        .width(Length::Fixed(at.size.width))
        .height(Length::Fixed(at.size.height))
        .id("ring");
    let mark = col![mark].padding(Inset::of(0.0, 0.0).top(at.top()).start(at.left()));
    let board = stack![tiles.width(wide).height(high), mark, hand.width(wide).height(high)]
        .keep_direction()
        .width(wide)
        .height(high);
    if scrolls {
        scroll(board)
            .both()
            .id("board-scroll")
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
    } else {
        board
    }
}

/// What lies over the tiles and takes the presses and the keys. The tiles
/// lie as `field` has it, and on a display of another scale as `lie` says.
fn hand(
    window: &Mosaic,
    played: &Played,
    field: Field,
    lie: impl Fn(f64) -> Field + Copy + 'static,
) -> Element<AppCommand> {
    let (has_ring, at, is_on) = (played.has_ring, played.ring, played.is_on());
    let under = played.under.filter(|&cell| {
        played.held.is_none() && matches!(played.tile(cell), crate::rules::seen::Tile::Closed)
    });
    let shown = canvas(move |painter, cx: &CanvasCx<'_, '_>| {
        let field = lie(cx.scale());
        if let Some(cell) = under {
            scenes::lit(painter, field.place(cell));
        }
        if has_ring {
            let color = if cx.high_contrast() { cx.color(Token::Accent) } else { KEYBOARD };
            ring(painter, field.place(at), color);
        }
    });
    let (kept, rests) = (window.kept.clone(), window.kept.clone());
    let (before, is_held) = (played.under, played.held.is_some());
    let shown = shown
        .redraw_when(&(has_ring, at, under, field.cell.to_bits(), field.corner.x.to_bits()))
        .describe(described(played))
        .accessible(nodes(played, &field));
    let shown = if is_on {
        let keys = window.preferences.get().keys.clone();
        shown
            .on_pointer(move |event| pointed(&event, &lie(kept.scale()), before, is_held))
            .on_key(move |event| typed(&event, |code| keys.action(code)))
            .focusable()
            .gesture(long_press_at(move |at| AppCommand::LongPress(lie(rests.scale()).at(at))))
    } else {
        shown.into_element()
    };
    shown.own_focus_ring().id("board")
}

/// What a pointer over the board does. `before` is the tile it was over, and
/// a button is held where `is_held`.
fn pointed(
    event: &PointerEvent,
    field: &Field,
    before: Option<Cell>,
    is_held: bool,
) -> Option<AppCommand> {
    let cell = field.at(event.position());
    let is_touch = event.kind() == PointerKind::Touch;
    match event.phase() {
        PointerPhase::Down => {
            let other = match event.button() {
                None | Some(PointerButton::Primary) => false,
                Some(PointerButton::Secondary) => true,
                Some(_) => return None,
            };
            Some(AppCommand::Hold(Held { cell: cell?, other }))
        }
        PointerPhase::Up if is_held => Some(AppCommand::LetGo(cell)),
        PointerPhase::Move | PointerPhase::Enter if !is_touch && !is_held => {
            (cell != before).then_some(AppCommand::Over(cell))
        }
        PointerPhase::Leave | PointerPhase::Cancel => {
            (is_held || before.is_some()).then_some(AppCommand::NotHeld)
        }
        PointerPhase::Scroll if event.modifiers().control => {
            let up = event.scroll()?.delta().y < 0.0;
            Some(AppCommand::ZoomAt { cell, larger: up })
        }
        _ => None,
    }
}

/// What a key does on the board: the arrows, Home and End, the zoom, and
/// what the person's keys are for.
fn typed(event: &KeyEvent, act: impl Fn(KeyCode) -> Option<Act>) -> Option<AppCommand> {
    let modifiers = event.modifiers();
    if modifiers.alt || modifiers.logo {
        return None;
    }
    let step = |across, down| Some(AppCommand::Move { across, down, far: modifiers.control });
    match event.code() {
        KeyCode::ArrowLeft => return step(-1, 0),
        KeyCode::ArrowRight => return step(1, 0),
        KeyCode::ArrowUp => return step(0, -1),
        KeyCode::ArrowDown => return step(0, 1),
        KeyCode::Home | KeyCode::End => {
            let across = if event.code() == KeyCode::Home { -1 } else { 1 };
            let down = if modifiers.control { across } else { 0 };
            return Some(AppCommand::Move { across, down, far: true });
        }
        _ => {}
    }
    let act = act(event.code()).filter(|_| !modifiers.control)?;
    match (act, event.phase()) {
        (Act::Next, _) => Some(AppCommand::Next { back: modifiers.shift }),
        // A key that is held down opens and flags one tile only.
        (act, KeyPhase::Down) => Some(AppCommand::AtRing(act)),
        _ => None,
    }
}

/// A node for each tile, in its row, by which a screen reader finds and
/// presses it.
fn nodes(played: &Played, field: &Field) -> Vec<CanvasNode<AppCommand>> {
    let (seen, grid) = (&played.seen, field.grid);
    let told = match &played.reason {
        Reason::Told(told) => Some(told),
        _ => None,
    };
    let is_on = played.is_on();
    let tile = |cell: Cell| {
        let node = CanvasNode::new(field.place(cell), Role::GridCell)
            .key((cell.x, cell.y))
            .name(say::marked(seen, told.map(|told| &**told), cell))
            .states((cell == played.ring).then_some(State::Focused));
        if !is_on {
            return node;
        }
        node.actions([
            (Action::Default, AppCommand::Press(Press::Open(cell))),
            (Action::ShowMenu, AppCommand::Press(Press::Flag(cell))),
        ])
    };
    let row = |y: u8| {
        let first = field.place(Cell { x: 0, y });
        let wide = Size::new(field.size().width, field.cell);
        CanvasNode::new(Rect::new(first.origin, wide), Role::Row)
            .key(y)
            .name(t!("row", row = y + 1))
            .children((0..grid.columns).map(|x| tile(Cell { x, y })))
    };
    (0..grid.rows).map(row).collect()
}

impl Easel<'_> {
    /// Draws the picture on its way from the board to `place`, of which
    /// `part` is done.
    fn glide(
        &self,
        painter: &mut Painter<'_>,
        cx: &CanvasCx<'_, '_>,
        shown: &Shown<'_>,
        place: &Field,
        part: f64,
    ) {
        let (from, to) = (self.field.rect().center(), place.rect().center());
        let between = |from: f64, to: f64| from + (to - from) * part;
        let middle = Point::new(between(from.x, to.x), between(from.y, to.y));
        let sized = between(1.0, place.cell / self.field.cell);
        painter.sprite(&self.picture(shown, cx), Pose::at(middle).sized(sized));
    }
}
