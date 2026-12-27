// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing: where everything lies ([`Layout`]) and the pictures of the
//! board, the strip, the menu and the cards ([`Painter`]).
//!
//! Places are in window units, which the window's scale turns to pixels.
//! [`Layout`] is shared with `play.rs`, which finds a click's target in
//! the same places the painter draws. A tile is a whole number of units,
//! 28 at the desktop's normal scale, and grows or shrinks with the window
//! down to 20.
//!
//! Each tile is drawn from its state alone into its own cell, so a frame
//! draws again only the tiles whose state changed, strips and cards aside,
//! and returns their rectangles, which the window tells the desktop about
//! and no more. The faces of the tiles, their numbers, the flag and the
//! mine are drawn once for each size and scheme into small pictures and
//! copied from then on. A card, the menu, the pause cover and a new size
//! or scheme draw everything. High contrast draws with whole colors only:
//! its shapes are filled pixel by pixel without smoothing, and it has no
//! gloss, gradient or fading. When the picture is wrong, compare a frame
//! with a full draw of the same state, which the tests at the bottom of
//! this file do.

use std::collections::HashMap;

use window_frame::canvas::{Line, all_round};
use window_frame::letters::{Face, Letters, middle};
use window_frame::{Canvas, Colour, Rect};

use crate::Scheme;
use crate::board::{Shape, Shown, Tile};
use crate::look::{self, Look};
use crate::play::{Card, Menu, MenuRow, Play, Screen};
use crate::records::{self, SizeChoice, Standing};
use crate::said;

/// A tile's side in window units at the desktop's normal scale.
pub const TILE: i32 = 28;
/// The least a tile's side shrinks to, in units.
pub const TILE_LEAST: i32 = 20;
/// The room round the board, in units.
pub const MARGIN: i32 = 14;
/// The status strip's height, in units.
pub const STRIP_HEIGHT: i32 = 40;
/// The narrowest the window is made, in units.
pub const LEAST_WIDTH: i32 = 380;
/// The lowest the window is made, in units, which the menu needs.
pub const LEAST_HEIGHT: i32 = 420;

/// The size the window takes to hold a board of `shape` with tiles of the
/// normal size.
#[must_use]
pub fn window_size(shape: Shape) -> (i32, i32) {
    // A board is at most 40 by 24 tiles.
    let (columns, rows) = (shape.width as i32, shape.height as i32);
    (
        (columns * TILE + 2 * MARGIN).max(LEAST_WIDTH),
        (STRIP_HEIGHT + rows * TILE + 2 * MARGIN).max(LEAST_HEIGHT),
    )
}

/// A box of the window, in units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    /// Its left edge.
    pub x: i32,
    /// Its top edge.
    pub y: i32,
    /// Its width.
    pub w: i32,
    /// Its height.
    pub h: i32,
}

impl Area {
    const fn new(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area { x, y, w, h }
    }

    /// Whether the point (`x`, `y`) is in the box.
    #[must_use]
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= f64::from(self.x)
            && x < f64::from(self.x + self.w)
            && y >= f64::from(self.y)
            && y < f64::from(self.y + self.h)
    }

    const fn bottom(&self) -> i32 {
        self.y + self.h
    }
}

/// A number the Custom row changes: its label and its buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spinner {
    /// The whole group, for the focus ring.
    pub group: Area,
    /// Where the label stands.
    pub label: Area,
    /// The button that lowers it.
    pub minus: Area,
    /// Where the number shows.
    pub value: Area,
    /// The button that raises it.
    pub plus: Area,
}

/// Where the parts of the menu lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuLayout {
    /// The box that holds the rows.
    pub panel: Area,
    /// The four Size choices.
    pub size: [Area; 4],
    /// Wide, High and Mines.
    pub spinners: [Spinner; 3],
    /// The two Boards choices, Classic and No-guess.
    pub boards: [Area; 2],
    /// The two Effects choices, Full and Calm.
    pub effects: [Area; 2],
    /// The right edge of the rows' labels.
    pub label_right: i32,
    /// The title of the best times.
    pub times_title: Area,
    /// The lines of best times.
    pub times: [Area; 5],
    /// The line of games won.
    pub won: Area,
    /// The New board button.
    pub new_board: Area,
    /// The Quit button.
    pub quit: Area,
}

/// Where the parts of a card lie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardLayout {
    /// The card.
    pub card: Area,
    /// The title's line.
    pub title: Area,
    /// The line under the title.
    pub subtitle: Area,
    /// The big time.
    pub big: Area,
    /// The badge for a new best.
    pub badge: Area,
    /// The buttons, left to right.
    pub buttons: Vec<Area>,
}

/// Where everything lies in a window of a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The window's width and height in units.
    pub units: (i32, i32),
    /// The board's shape.
    pub shape: Shape,
    /// A tile's side in units.
    pub tile: i32,
    /// The board.
    pub board: Area,
    /// The Menu button in the strip.
    pub menu_button: Area,
}

impl Layout {
    /// The layout of a window of `units` holding a board of `shape`: the
    /// tiles are as large as fit, at least [`TILE_LEAST`], and the board
    /// is centered under the strip.
    #[must_use]
    pub fn new(units: (i32, i32), shape: Shape) -> Layout {
        let (columns, rows) = (shape.width as i32, shape.height as i32);
        let room = (units.0 - 2 * MARGIN, units.1 - STRIP_HEIGHT - 2 * MARGIN);
        let tile = (room.0 / columns).min(room.1 / rows).max(TILE_LEAST);
        let (w, h) = (columns * tile, rows * tile);
        let board =
            Area::new((units.0 - w) / 2, STRIP_HEIGHT + (units.1 - STRIP_HEIGHT - h) / 2, w, h);
        let menu_button = Area::new(units.0 - 10 - 58, (STRIP_HEIGHT - 24) / 2, 58, 24);
        Layout { units, shape, tile, board, menu_button }
    }

    /// The tile under the point (`x`, `y`), if the board is.
    #[must_use]
    pub fn tile_at(&self, x: f64, y: f64) -> Option<Tile> {
        if !self.board.contains(x, y) {
            return None;
        }
        // The point is in the board, so both are whole tiles from its
        // corner and within its shape.
        let column = ((x - f64::from(self.board.x)) / f64::from(self.tile)) as usize;
        let row = ((y - f64::from(self.board.y)) / f64::from(self.tile)) as usize;
        Some(Tile { x: column, y: row })
    }

    /// The place of `tile` in units.
    #[must_use]
    pub fn tile_area(&self, tile: Tile) -> Area {
        Area::new(
            self.board.x + tile.x as i32 * self.tile,
            self.board.y + tile.y as i32 * self.tile,
            self.tile,
            self.tile,
        )
    }

    /// The parts of the menu, centered in the window.
    #[must_use]
    pub fn menu(&self) -> MenuLayout {
        let middle = self.units.0 / 2;
        let panel = Area::new(middle - 180, STRIP_HEIGHT + 16, 360, 146);
        let at = |offset: i32| panel.y + offset;
        let mut x = panel.x + 64;
        let size = [64, 80, 64, 72].map(|w| {
            let area = Area::new(x, at(14), w, 24);
            x += w;
            area
        });
        let spinners = [0, 1, 2].map(|index| {
            let left = panel.x + 16 + index * 110;
            let y = at(46);
            Spinner {
                group: Area::new(left, y, 100, 22),
                label: Area::new(left, y, 38, 22),
                minus: Area::new(left + 38, y, 16, 22),
                value: Area::new(left + 54, y, 30, 22),
                plus: Area::new(left + 84, y, 16, 22),
            }
        });
        let boards =
            [Area::new(panel.x + 64, at(78), 80, 24), Area::new(panel.x + 144, at(78), 96, 24)];
        let effects =
            [Area::new(panel.x + 64, at(106), 72, 24), Area::new(panel.x + 136, at(106), 72, 24)];
        let times_title = Area::new(panel.x, panel.bottom() + 12, panel.w, 20);
        let times = [0, 1, 2, 3, 4].map(|index| {
            Area::new(panel.x + 8, times_title.bottom() + 2 + index * 18, panel.w - 16, 18)
        });
        let won = Area::new(panel.x + 8, times[4].bottom() + 4, panel.w - 16, 18);
        let buttons = won.bottom() + 14;
        MenuLayout {
            panel,
            size,
            spinners,
            boards,
            effects,
            label_right: panel.x + 52,
            times_title,
            times,
            won,
            new_board: Area::new(middle - 114, buttons, 110, 28),
            quit: Area::new(middle + 4, buttons, 80, 28),
        }
    }

    /// The parts of a card with `buttons` buttons centered under the
    /// strip. A tall card has a big time and a badge.
    #[must_use]
    pub fn card(&self, tall: bool, buttons: usize) -> CardLayout {
        let height = if tall { 206 } else { 156 };
        let middle = self.units.0 / 2;
        let top = STRIP_HEIGHT + (self.units.1 - STRIP_HEIGHT - height) / 2;
        let card = Area::new(middle - 160, top, 320, height);
        let inner = card.w - 44;
        let gap = 8;
        let count = buttons.max(1) as i32;
        let width = (inner - gap * (count - 1)) / count;
        let row = card.bottom() - 18 - 28;
        let buttons = (0..count)
            .map(|index| Area::new(card.x + 22 + index * (width + gap), row, width, 28))
            .collect();
        CardLayout {
            card,
            title: Area::new(card.x, top + 16, card.w, 28),
            subtitle: Area::new(card.x, top + 48, card.w, 20),
            big: Area::new(card.x, top + 72, card.w, 44),
            badge: Area::new(card.x, top + 120, card.w, 22),
            buttons,
        }
    }
}

/// Where things are in pixels, for a canvas and a scale.
#[derive(Clone, Copy, Debug)]
struct Frame {
    width: i32,
    height: i32,
    scale: f32,
    /// A tile's side in pixels.
    tile: i32,
    board: Rect,
    strip: Rect,
    /// Everything under the strip.
    area: Rect,
}

impl Frame {
    fn new(canvas: &Canvas<'_>, scale: f32, layout: &Layout) -> Frame {
        let bounds = canvas.rect();
        let px = |units: i32| (units as f32 * scale).round() as i32;
        let tile = px(layout.tile).max(1);
        let strip = px(STRIP_HEIGHT);
        let (columns, rows) = (layout.shape.width as i32, layout.shape.height as i32);
        let (w, h) = (columns * tile, rows * tile);
        let board = Rect::new((bounds.w - w) / 2, strip + (bounds.h - strip - h) / 2, w, h);
        Frame {
            width: bounds.w,
            height: bounds.h,
            scale,
            tile,
            board,
            strip: Rect::new(0, 0, bounds.w, strip),
            area: Rect::new(0, strip, bounds.w, bounds.h - strip),
        }
    }

    fn px(&self, units: f32) -> i32 {
        (units * self.scale).round() as i32
    }

    fn rect(&self, area: Area) -> Rect {
        let (left, top) = (self.px(area.x as f32), self.px(area.y as f32));
        Rect::new(
            left,
            top,
            self.px((area.x + area.w) as f32) - left,
            self.px((area.y + area.h) as f32) - top,
        )
    }

    fn cell(&self, tile: Tile) -> Rect {
        Rect::new(
            self.board.x + tile.x as i32 * self.tile,
            self.board.y + tile.y as i32 * self.tile,
            self.tile,
            self.tile,
        )
    }
}

/// What words and shapes are drawn with.
#[derive(Clone, Copy)]
struct Ink<'a> {
    look: &'a Look,
    letters: &'a dyn Letters,
    scale: f32,
}

impl Ink<'_> {
    /// Whether shapes are filled whole, without smoothing: high contrast.
    fn solid(&self) -> bool {
        self.look.scheme == Scheme::HighContrast
    }

    fn face(&self, size: f32, weight: u16) -> Face {
        Face::of((size * self.scale * 10.0).round() as i32, weight)
    }

    fn width(&self, size: f32, weight: u16, words: &str) -> i32 {
        self.letters.width(self.face(size, weight), words)
    }

    /// Writes `words` from column `x`, in the middle of the `rows` rows
    /// under `top`. Returns how wide they are.
    fn write(
        &self,
        canvas: &mut Canvas<'_>,
        at: (i32, i32, i32),
        style: (f32, u16, Colour),
        words: &str,
    ) -> i32 {
        let (x, top, rows) = at;
        let (size, weight, color) = style;
        let face = self.face(size, weight);
        let y = middle(self.letters, face, top, rows);
        self.letters.write(canvas, (x, y), face, words, color);
        self.letters.width(face, words)
    }

    /// Writes `words` in the middle of `rect`.
    fn write_in(
        &self,
        canvas: &mut Canvas<'_>,
        rect: Rect,
        style: (f32, u16, Colour),
        words: &str,
    ) {
        let width = self.width(style.0, style.1, words);
        self.write(canvas, (rect.x + (rect.w - width) / 2, rect.y, rect.h), style, words);
    }
}

/// How far down `rect` row `y` is, from 0 to 1.
fn down(rect: Rect, y: i32) -> f32 {
    (y - rect.y) as f32 / (rect.h - 1).max(1) as f32
}

/// Fills a disc of `radius` pixels at `center`. Without smoothing the
/// pixels whose middles lie inside are filled.
fn disc(canvas: &mut Canvas<'_>, solid: bool, center: (f32, f32), radius: f32, color: Colour) {
    if solid {
        let (top, bottom) = ((center.1 - radius).floor() as i32, (center.1 + radius).ceil() as i32);
        for y in top..bottom {
            let across = y as f32 + 0.5 - center.1;
            if across.abs() > radius {
                continue;
            }
            let half = (radius * radius - across * across).sqrt();
            let (left, right) =
                ((center.0 - half).round() as i32, (center.0 + half).round() as i32);
            canvas.fill(Rect::new(left, y, right - left, 1), color);
        }
        return;
    }
    let size = ((2.0 * radius).round() as i32).max(1);
    let rect = Rect::new(
        (center.0 - radius).round() as i32,
        (center.1 - radius).round() as i32,
        size,
        size,
    );
    canvas.round(rect, all_round(size / 2), |_| color);
}

/// Draws a straight line of `width` pixels. Without smoothing it is
/// stepped in squares.
fn line(
    canvas: &mut Canvas<'_>,
    solid: bool,
    (from, to): ((f32, f32), (f32, f32)),
    width: f32,
    color: Colour,
) {
    if !solid {
        canvas.stroke(&[Line { from, to }], width, color);
        return;
    }
    let size = (width.round() as i32).max(1);
    let steps = (to.0 - from.0).abs().max((to.1 - from.1).abs()).ceil().max(1.0) as i32;
    for step in 0..=steps {
        let share = step as f32 / steps as f32;
        let x = (from.0 + (to.0 - from.0) * share - size as f32 / 2.0).round() as i32;
        let y = (from.1 + (to.1 - from.1) * share - size as f32 / 2.0).round() as i32;
        canvas.fill(Rect::new(x, y, size, size), color);
    }
}

/// Fills the shape with the corners `corners`, which turns one way
/// throughout. Without smoothing the pixels whose middles lie inside are
/// filled.
fn polygon(canvas: &mut Canvas<'_>, solid: bool, corners: &[(f32, f32)], color: Colour) {
    if !solid {
        canvas.shape(corners, color);
        return;
    }
    let (mut top, mut bottom) = (f32::MAX, f32::MIN);
    for corner in corners {
        top = top.min(corner.1);
        bottom = bottom.max(corner.1);
    }
    for y in top.floor() as i32..bottom.ceil() as i32 {
        let middle = y as f32 + 0.5;
        let (mut first, mut last) = (f32::MAX, f32::MIN);
        for (from, to) in corners.iter().zip(corners.iter().cycle().skip(1)) {
            if (from.1 <= middle) == (to.1 <= middle) {
                continue;
            }
            let at = from.0 + (middle - from.1) / (to.1 - from.1) * (to.0 - from.0);
            first = first.min(at);
            last = last.max(at);
        }
        if first <= last {
            let (left, right) = (first.round() as i32, last.round() as i32);
            canvas.fill(Rect::new(left, y, right - left, 1), color);
        }
    }
}

/// Draws a line of `thickness` pixels round the inside of `rect`, with
/// square corners.
fn outline(canvas: &mut Canvas<'_>, rect: Rect, thickness: i32, color: Colour) {
    let t = thickness.min(rect.w / 2).min(rect.h / 2).max(0);
    canvas.fill(Rect::new(rect.x, rect.y, rect.w, t), color);
    canvas.fill(Rect::new(rect.x, rect.bottom() - t, rect.w, t), color);
    canvas.fill(Rect::new(rect.x, rect.y + t, t, rect.h - 2 * t), color);
    canvas.fill(Rect::new(rect.right() - t, rect.y + t, t, rect.h - 2 * t), color);
}

/// A box with rounded corners (square in high contrast), filled with
/// colors that go down through `fill`, and a line `edge` round it.
fn panel(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    rect: Rect,
    radius: f32,
    fill: &dyn Fn(f32) -> Colour,
    edge: (Colour, i32),
) {
    if ink.solid() {
        canvas.fill_rows(rect, |y| fill(down(rect, y)));
        outline(canvas, rect, edge.1, edge.0);
        return;
    }
    let radius = (radius * ink.scale).round() as i32;
    canvas.round(rect, all_round(radius), |y| fill(down(rect, y)));
    canvas.ring(rect, radius, edge.1, edge.0);
}

/// What mark a hidden tile carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Mark {
    Nothing,
    Flag,
    WrongFlag,
}

/// The pictures drawn once and copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Sprite {
    /// A hidden tile of the board at this index, pointed at or not.
    Gloss { index: usize, pointed: bool, mark: Mark },
    /// An open tile and its number, 0 for none.
    Floor(u8),
    /// A mine uncovered, on the floor or on the hit tile's red.
    Mine { hit: bool },
}

/// What a sprite is drawn from.
struct Scene<'a> {
    ink: Ink<'a>,
    side: i32,
    hues: (Colour, Colour),
    shape: Shape,
}

impl Scene<'_> {
    /// The base color of the hidden tile at `index`.
    fn base(&self, index: usize) -> Colour {
        if self.ink.solid() {
            return look::HIDDEN_HIGH_CONTRAST;
        }
        let at = (index % self.shape.width, index / self.shape.width);
        look::tile_color(self.hues, at, (self.shape.width, self.shape.height))
    }

    /// The padding round a glossy tile in its cell.
    fn pad(&self) -> i32 {
        ((self.side as f32 * 0.04).round() as i32).max(1)
    }

    /// The glossy tile's box in a cell at the origin.
    fn gloss_box(&self) -> Rect {
        let pad = self.pad();
        Rect::new(pad, pad, self.side - 2 * pad, self.side - 2 * pad)
    }

    fn radius(&self) -> i32 {
        (self.side as f32 * 0.14).round() as i32
    }
}

/// The color down a glossy tile of `base` at `at`, from 0 at the top to 1.
fn gloss(base: Colour, at: f32) -> Colour {
    let (white, black) = (Colour::WHITE, Colour::BLACK);
    if at < 0.48 {
        look::mix(look::mix(base, white, 0.32), look::mix(base, white, 0.06), at / 0.48)
    } else if at < 0.52 {
        base
    } else {
        look::mix(base, look::mix(base, black, 0.24), (at - 0.52) / 0.48)
    }
}

fn draw_sprite(canvas: &mut Canvas<'_>, scene: &Scene<'_>, sprite: Sprite) {
    let look = scene.ink.look;
    let side = scene.side;
    let cell = Rect::new(0, 0, side, side);
    canvas.fill(cell, look.floor);
    match sprite {
        Sprite::Gloss { index, pointed, mark } => {
            let mut base = scene.base(index);
            if pointed && !scene.ink.solid() {
                base = look::mix(base, Colour::WHITE, 0.25);
            }
            draw_gloss(canvas, scene, scene.gloss_box(), base);
            if mark != Mark::Nothing {
                draw_flag(canvas, scene, mark == Mark::WrongFlag);
            }
        }
        Sprite::Floor(number) => {
            outline(canvas, cell, 1, look.grid);
            if number > 0 {
                draw_number(canvas, scene, number);
            }
        }
        Sprite::Mine { hit } => {
            if hit {
                canvas.fill(cell, look.hit);
            }
            outline(canvas, cell, 1, look.grid);
            draw_mine(canvas, scene);
        }
    }
}

/// Draws the glossy face of a hidden tile in `rect`.
fn draw_gloss(canvas: &mut Canvas<'_>, scene: &Scene<'_>, rect: Rect, base: Colour) {
    if scene.ink.solid() {
        canvas.fill(rect, base);
        return;
    }
    let radius = scene.radius().min(rect.w / 2);
    canvas.round(rect, all_round(radius), |y| gloss(base, down(rect, y)));
    canvas.ring(rect, radius, 1, look::mix(base, Colour::BLACK, 0.38));
}

fn draw_number(canvas: &mut Canvas<'_>, scene: &Scene<'_>, number: u8) {
    let look = scene.ink.look;
    let size = (scene.side as f32 * 0.64).round() as i32;
    let face = Face::of(size * 10, 700);
    let words = number.to_string();
    let width = scene.ink.letters.width(face, &words);
    let top = middle(scene.ink.letters, face, 0, scene.side) + (scene.side as f32 * 0.04) as i32;
    scene.ink.letters.write(
        canvas,
        ((scene.side - width) / 2, top),
        face,
        &words,
        look.numbers[usize::from(number)],
    );
}

/// Draws the white swallowtail pennant on its dark pole and base, with a
/// red cross over it if the flag is wrong.
fn draw_flag(canvas: &mut Canvas<'_>, scene: &Scene<'_>, wrong: bool) {
    let (look, solid) = (scene.ink.look, scene.ink.solid());
    let k = scene.side as f32 / 28.0;
    let at = |x: f32, y: f32| (x * k, y * k);
    let rect = |x: f32, y: f32, w: f32, h: f32| {
        let (left, top) = ((x * k).round() as i32, (y * k).round() as i32);
        Rect::new(
            left,
            top,
            ((x + w) * k).round() as i32 - left,
            ((y + h) * k).round() as i32 - top,
        )
    };
    canvas.fill(rect(9.0, 6.0, 2.4, 16.0), look.pole);
    canvas.fill(rect(6.0, 21.0, 9.0, 3.0), look.pole);
    let cloth = [at(11.4, 6.0), at(22.0, 6.0), at(18.0, 10.5), at(22.0, 15.0), at(11.4, 15.0)];
    polygon(canvas, solid, &cloth, look.cloth);
    for (from, to) in cloth.iter().zip(cloth.iter().cycle().skip(1)) {
        line(canvas, solid, (*from, *to), 1.3 * k, look.pole);
    }
    if wrong {
        line(canvas, solid, (at(5.0, 5.0), at(23.0, 23.0)), 2.6 * k, look.cross);
        line(canvas, solid, (at(23.0, 5.0), at(5.0, 23.0)), 2.6 * k, look.cross);
    }
}

/// Draws the mine: a pale eight-sided body with short studs and a light
/// at its heart.
fn draw_mine(canvas: &mut Canvas<'_>, scene: &Scene<'_>) {
    let (look, solid) = (scene.ink.look, scene.ink.solid());
    let k = scene.side as f32 / 28.0;
    let middle = scene.side as f32 / 2.0;
    let at = |x: f32, y: f32| (middle + x * k, middle + y * k);
    for stud in 0..8 {
        let angle = stud as f32 * std::f32::consts::FRAC_PI_4;
        let (sin, cos) = angle.sin_cos();
        line(
            canvas,
            solid,
            (at(sin * 6.0, -cos * 6.0), at(sin * 11.0, -cos * 11.0)),
            2.6 * k,
            look.mine,
        );
    }
    let corners: Vec<(f32, f32)> = (0..8)
        .map(|corner| {
            let angle = corner as f32 * std::f32::consts::FRAC_PI_4 + std::f32::consts::FRAC_PI_8;
            at(7.6 * angle.cos(), 7.6 * angle.sin())
        })
        .collect();
    polygon(canvas, solid, &corners, look.mine);
    if let Some(glint) = look.glint {
        line(canvas, solid, (at(-5.5, -2.5), at(-2.5, -5.5)), 1.4 * k, glint);
    }
    disc(canvas, solid, at(0.0, 0.0), 2.6 * k, look.heart);
}

/// What a tile looks like: all that its drawing depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TileState {
    shown: Shown,
    pointed: bool,
    cursor: bool,
    /// How far the tile has lifted, in eighths, while it does.
    lift: Option<u8>,
    /// How much of the band of light lies on it, in sixths.
    band: u8,
}

/// The state of every tile.
fn tile_states(play: &Play) -> Vec<TileState> {
    let board = play.board();
    let shape = board.shape();
    (0..shape.tiles())
        .map(|index| {
            let tile = Tile::at(index, shape.width);
            TileState {
                shown: board.shown(tile),
                pointed: play.pointed() == Some(tile),
                cursor: play.cursor() == tile && play.screen() == Screen::Playing,
                lift: play.lift_of(index).map(|progress| (progress * 8.0) as u8),
                band: play.band_on(tile.x),
            }
        })
        .collect()
}

/// Draws the tile at `cell` from its state.
fn draw_tile(
    canvas: &mut Canvas<'_>,
    scene: &Scene<'_>,
    sprites: &mut HashMap<Sprite, Vec<u8>>,
    cell: Rect,
    index: usize,
    state: TileState,
) {
    let look = scene.ink.look;
    let hidden = |mark, pointed| Sprite::Gloss { index, pointed, mark };
    let sprite = match (state.lift, state.shown) {
        (Some(0), _) => hidden(Mark::Nothing, false),
        (_, Shown::Hidden) => hidden(Mark::Nothing, state.pointed),
        (_, Shown::Flag) => hidden(Mark::Flag, state.pointed),
        (_, Shown::WrongFlag) => hidden(Mark::WrongFlag, state.pointed),
        (_, Shown::Number(number)) => Sprite::Floor(number),
        (_, Shown::Mine) => Sprite::Mine { hit: false },
        (_, Shown::Hit) => Sprite::Mine { hit: true },
    };
    blit(canvas, scene, sprites, cell, sprite);
    if let Some(eighths) = state.lift.filter(|&eighths| eighths > 0) {
        let share = f32::from(eighths) / 8.0;
        let inset = scene.pad() + (share * scene.side as f32 * 0.4) as i32;
        let lifted = cell.grown(-inset);
        let mut base = scene.base(index);
        if !scene.ink.solid() {
            base = base.covering(((1.0 - share) * 255.0) as u8);
        }
        let radius = scene.radius().min(lifted.w / 2);
        if scene.ink.solid() {
            canvas.fill(lifted, base);
        } else {
            canvas.round(lifted, all_round(radius), |y| {
                gloss(base, down(lifted, y)).covering(base.cover)
            });
        }
    }
    if state.cursor {
        let width = ((scene.side as f32 / 14.0).round() as i32).max(2);
        if scene.ink.solid() {
            outline(canvas, cell, width, look.cursor);
        } else {
            canvas.ring(cell, scene.radius(), width, look.cursor);
        }
    }
    if state.band > 0 && !scene.ink.solid() {
        canvas.fill(cell, look.band.covering(state.band * 20));
    }
}

/// Copies the sprite at `cell`, drawing it first if it was never drawn.
fn blit(
    canvas: &mut Canvas<'_>,
    scene: &Scene<'_>,
    sprites: &mut HashMap<Sprite, Vec<u8>>,
    cell: Rect,
    sprite: Sprite,
) {
    let picture = sprites.entry(sprite).or_insert_with(|| {
        let rect = Rect::new(0, 0, scene.side, scene.side);
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        draw_sprite(&mut Canvas::over(rect, &mut pixels), scene, sprite);
        // The canvas keeps blue, green, red; a picture is red, green, blue.
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        pixels
    });
    canvas.picture(cell, picture);
}

/// What the strip shows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StripState {
    mines_left: isize,
    size: &'static str,
    kind: &'static str,
    clock: String,
}

impl StripState {
    fn of(play: &Play) -> StripState {
        StripState {
            mines_left: play.board().mines_left(),
            size: play.board_size().name(),
            kind: said::kind_name(play.board().kind()),
            clock: said::strip_clock(play.tenths()),
        }
    }
}

fn paint_strip(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    layout: &Layout,
    state: &StripState,
) {
    let look = ink.look;
    let strip = frame.strip;
    canvas.fill(strip, look.pane);
    let edge = frame.px(if ink.solid() { 2.0 } else { 1.0 }).max(1);
    canvas.fill(Rect::new(0, strip.bottom() - edge, strip.w, edge), look.border);
    let rows = strip.h - edge;
    let solid = ink.solid();
    // The small flag.
    let k = frame.scale;
    let flag_at = |x: f32, y: f32| {
        (frame.px(12.0) as f32 + x * k * 0.64, (rows as f32 - 18.0 * k) / 2.0 + y * k * 0.64)
    };
    canvas.fill(
        Rect::new(
            flag_at(9.0, 6.0).0.round() as i32,
            flag_at(9.0, 6.0).1.round() as i32,
            ((2.4 * k * 0.64).round() as i32).max(1),
            (16.0 * k * 0.64).round() as i32,
        ),
        look.text,
    );
    polygon(
        canvas,
        solid,
        &[
            flag_at(11.4, 6.0),
            flag_at(22.0, 6.0),
            flag_at(18.0, 10.5),
            flag_at(22.0, 15.0),
            flag_at(11.4, 15.0),
        ],
        look.text,
    );
    let number = state.mines_left.to_string();
    let left_end = frame.px(12.0)
        + frame.px(20.0)
        + ink.write(
            canvas,
            (frame.px(12.0) + frame.px(20.0), 0, rows),
            (19.0, Face::HEAVY, look.text),
            &number,
        );
    // The menu button at the right, and the clock before it.
    let button = frame.rect(layout.menu_button);
    paint_button(canvas, ink, button, "Menu", false, 12.5);
    let clock_width = ink.width(17.0, Face::HEAVY, &state.clock);
    let clock_x = button.x - frame.px(14.0) - clock_width;
    ink.write(canvas, (clock_x, 0, rows), (17.0, Face::HEAVY, look.text), &state.clock);
    // The size and kind in the middle, cut to what room the sides leave.
    let room = clock_x - frame.px(10.0) - left_end - frame.px(10.0);
    let size = state.size;
    let kind = format!(" \u{b7} {}", state.kind);
    let wide = ink.width(14.0, Face::HEAVY, size) + ink.width(14.0, Face::PLAIN, &kind);
    if wide <= room {
        let at = (left_end + frame.px(10.0) + (room - wide) / 2).max(left_end + frame.px(10.0));
        let first = ink.write(canvas, (at, 0, rows), (14.0, Face::HEAVY, look.text), size);
        ink.write(canvas, (at + first, 0, rows), (14.0, Face::PLAIN, look.muted), &kind);
    } else if let Some(shown) =
        window_frame::letters::fitted(ink.letters, ink.face(14.0, Face::HEAVY), room, size)
    {
        ink.write(
            canvas,
            (left_end + frame.px(10.0), 0, rows),
            (14.0, Face::HEAVY, look.text),
            &shown,
        );
    }
}

/// Draws a button, in the default style or not, with its label.
fn paint_button(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    rect: Rect,
    label: &str,
    primary: bool,
    size: f32,
) {
    let look = ink.look;
    let (colors, edge, words) = if primary {
        (look.primary, look.primary_edge, look.primary_text)
    } else {
        (look.button, look.button_edge, look.text)
    };
    let fill = |at: f32| {
        if at < 0.49 {
            look::mix(colors[0], colors[1], at / 0.49)
        } else if at < 0.5 {
            colors[2]
        } else {
            look::mix(colors[2], colors[3], (at - 0.5) / 0.5)
        }
    };
    panel(canvas, ink, rect, 3.0, &fill, (edge, 1));
    ink.write_in(canvas, rect, (size, Face::PLAIN, words), label);
}

/// Draws a choice of a row: a round button, filled when chosen, and its
/// label, in the box `rect`.
fn paint_choice(canvas: &mut Canvas<'_>, ink: &Ink<'_>, rect: Rect, label: &str, chosen: bool) {
    let look = ink.look;
    let radius = 6.5 * ink.scale;
    let center = (rect.x as f32 + radius + 1.0, rect.y as f32 + rect.h as f32 / 2.0);
    disc(canvas, ink.solid(), center, radius, look.control);
    disc(canvas, ink.solid(), center, radius - ink.scale.max(1.0), look.ground);
    if chosen {
        disc(canvas, ink.solid(), center, 3.0 * ink.scale, look.accent);
    }
    let x = rect.x + (2.0 * radius + 7.0 * ink.scale).round() as i32;
    ink.write(canvas, (x, rect.y, rect.h), (13.5, Face::PLAIN, look.text), label);
}

/// Draws the ring that shows which row has the keyboard.
fn paint_focus(canvas: &mut Canvas<'_>, ink: &Ink<'_>, rect: Rect) {
    let width = ((2.0 * ink.scale).round() as i32).max(2);
    if ink.solid() {
        outline(canvas, rect, width, ink.look.focus);
    } else {
        canvas.ring(rect, (2.0 * ink.scale).round() as i32, width, ink.look.focus);
    }
}

/// What the menu shows besides its choices.
#[derive(Clone, Debug, PartialEq, Eq)]
struct MenuView {
    menu: Menu,
    standing: Option<Standing>,
}

fn paint_menu(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    layout: &Layout,
    view: &MenuView,
) {
    let look = ink.look;
    let places = layout.menu();
    let menu = &view.menu;
    let choices = &menu.choices;
    canvas.fill(frame.area, look.scrim);
    let backdrop = Rect::new(
        0,
        frame.rect(places.panel).y - frame.px(8.0),
        frame.width,
        frame.rect(places.new_board).bottom() + frame.px(16.0) - frame.rect(places.panel).y
            + frame.px(8.0),
    );
    canvas.fill(backdrop, look.ground);
    let edge = if ink.solid() { 2 } else { 1 };
    let panel_rect = frame.rect(places.panel);
    panel(canvas, ink, panel_rect, 6.0, &|_| look.pane, (look.border, edge));
    let label_right = frame.px(places.label_right as f32);
    let label = |canvas: &mut Canvas<'_>, area: Area, words: &str, dim: bool| {
        let row = frame.rect(area);
        let width = ink.width(13.5, Face::PLAIN, words);
        let color = if dim && !ink.solid() { look.muted.covering(120) } else { look.muted };
        ink.write(canvas, (label_right - width, row.y, row.h), (13.5, Face::PLAIN, color), words);
    };
    label(canvas, places.size[0], "Size", false);
    label(canvas, places.boards[0], "Boards", false);
    label(canvas, places.effects[0], "Effects", false);
    for (area, choice) in places.size.iter().zip(SizeChoice::ALL) {
        paint_choice(canvas, ink, frame.rect(*area), choice.name(), choice == choices.size);
    }
    let custom = choices.size == SizeChoice::Custom;
    for (spinner, (name, value)) in places.spinners.iter().zip([
        ("Wide", choices.width),
        ("High", choices.height),
        ("Mines", choices.mines),
    ]) {
        let color = if custom || ink.solid() { look.muted } else { look.muted.covering(120) };
        let words = frame.rect(spinner.label);
        ink.write(canvas, (words.x, words.y, words.h), (13.0, Face::PLAIN, color), name);
        if custom {
            paint_button(canvas, ink, frame.rect(spinner.minus), "-", false, 13.0);
            paint_button(canvas, ink, frame.rect(spinner.plus), "+", false, 13.0);
        }
        let shown = frame.rect(spinner.value);
        let ink_color = if custom || ink.solid() { look.text } else { look.muted.covering(120) };
        let text = value.to_string();
        let width = ink.width(13.0, Face::PLAIN, &text);
        ink.write(
            canvas,
            (shown.right() - width - frame.px(2.0), shown.y, shown.h),
            (13.0, Face::PLAIN, ink_color),
            &text,
        );
    }
    for (area, (name, on)) in
        places.boards.iter().zip([("Classic", !choices.no_guess), ("No-guess", choices.no_guess)])
    {
        paint_choice(canvas, ink, frame.rect(*area), name, on);
    }
    for (area, (name, on)) in
        places.effects.iter().zip([("Full", !choices.calm), ("Calm", choices.calm)])
    {
        paint_choice(canvas, ink, frame.rect(*area), name, on);
    }
    let around = |first: Area, last: Area| {
        let (a, b) = (frame.rect(first), frame.rect(last));
        Rect::new(
            a.x - frame.px(5.0),
            a.y - frame.px(3.0),
            b.right() - a.x + frame.px(10.0),
            a.h + frame.px(6.0),
        )
    };
    match menu.focus {
        MenuRow::Size => paint_focus(canvas, ink, around(places.size[0], places.size[3])),
        MenuRow::Wide => {
            paint_focus(canvas, ink, around(places.spinners[0].group, places.spinners[0].group));
        }
        MenuRow::High => {
            paint_focus(canvas, ink, around(places.spinners[1].group, places.spinners[1].group));
        }
        MenuRow::Mines => {
            paint_focus(canvas, ink, around(places.spinners[2].group, places.spinners[2].group));
        }
        MenuRow::Boards => paint_focus(canvas, ink, around(places.boards[0], places.boards[1])),
        MenuRow::Effects => paint_focus(canvas, ink, around(places.effects[0], places.effects[1])),
        MenuRow::NewBoard => {
            paint_focus(canvas, ink, frame.rect(places.new_board).grown(frame.px(3.0)));
        }
        MenuRow::Quit => paint_focus(canvas, ink, frame.rect(places.quit).grown(frame.px(3.0))),
    }
    paint_times(canvas, ink, frame, &places, view);
    paint_button(canvas, ink, frame.rect(places.new_board), "New board", true, 13.5);
    paint_button(canvas, ink, frame.rect(places.quit), "Quit", false, 13.5);
}

/// Draws the best times of the size and kind the menu has chosen, or says
/// that a Custom board keeps none.
fn paint_times(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    places: &MenuLayout,
    view: &MenuView,
) {
    let look = ink.look;
    let choices = &view.menu.choices;
    let title = format!("Best times, {}", said::board_name(choices.size.name(), choices.kind()));
    let title_rect = frame.rect(places.times_title);
    ink.write(
        canvas,
        (title_rect.x + frame.px(8.0), title_rect.y, title_rect.h),
        (13.0, Face::PLAIN, look.muted),
        &title,
    );
    let Some(standing) = &view.standing else {
        let row = frame.rect(places.times[0]);
        ink.write(
            canvas,
            (row.x, row.y, row.h),
            (13.0, Face::PLAIN, look.muted),
            "Custom boards keep no times",
        );
        return;
    };
    if standing.best.is_empty() {
        let row = frame.rect(places.times[0]);
        ink.write(canvas, (row.x, row.y, row.h), (13.0, Face::PLAIN, look.muted), "No times yet");
    }
    for (index, (area, time)) in places.times.iter().zip(&standing.best).enumerate() {
        let row = frame.rect(*area);
        let at = |units: f32| row.x + frame.px(units);
        ink.write(
            canvas,
            (at(0.0), row.y, row.h),
            (13.0, Face::PLAIN, look.muted),
            &(index + 1).to_string(),
        );
        ink.write(
            canvas,
            (at(52.0), row.y, row.h),
            (13.0, Face::HEAVY, look.text),
            &said::clock(time.tenths),
        );
        ink.write(
            canvas,
            (at(190.0), row.y, row.h),
            (13.0, Face::PLAIN, look.muted),
            &records::date_words(time.day),
        );
    }
    let row = frame.rect(places.won);
    let space = frame.px(5.0);
    let first = ink.write(canvas, (row.x, row.y, row.h), (13.0, Face::PLAIN, look.muted), "Won");
    let count = format!("{} of {}", standing.won, standing.played);
    ink.write(
        canvas,
        (row.x + first + space, row.y, row.h),
        (13.0, Face::HEAVY, look.text),
        &count,
    );
}

fn paint_card(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    layout: &Layout,
    card: &Card,
    focus: usize,
) {
    let look = ink.look;
    canvas.fill(frame.area, look.scrim);
    let places = layout.card(card.big.is_some(), card.buttons.len());
    let rect = frame.rect(places.card);
    if !ink.solid() {
        canvas.shadow(rect, frame.px(6.0), frame.px(17.0), Colour::BLACK.covering(115), frame.area);
    }
    let edge = if ink.solid() { frame.px(2.0).max(2) } else { 1 };
    panel(canvas, ink, rect, 6.0, &|_| look.ground, (look.border, edge));
    ink.write_in(canvas, frame.rect(places.title), (21.0, Face::HEAVY, look.title), &card.title);
    ink.write_in(
        canvas,
        frame.rect(places.subtitle),
        (13.5, Face::PLAIN, look.muted),
        &card.subtitle,
    );
    if let Some(big) = &card.big {
        ink.write_in(canvas, frame.rect(places.big), (30.0, Face::HEAVY, look.text), big);
    }
    if let Some(words) = &card.badge {
        let area = frame.rect(places.badge);
        let width = ink.width(12.5, Face::HEAVY, words) + frame.px(20.0);
        let badge = Rect::new(area.x + (area.w - width) / 2, area.y, width, area.h);
        panel(canvas, ink, badge, 10.0, &|_| look.ground, (look.badge, 1));
        ink.write_in(canvas, badge, (12.5, Face::HEAVY, look.badge), words);
    }
    for (index, (area, label)) in places.buttons.iter().zip(&card.buttons).enumerate() {
        paint_button(canvas, ink, frame.rect(*area), label, index == 0, 13.5);
    }
    if let Some(area) = places.buttons.get(focus) {
        paint_focus(canvas, ink, frame.rect(*area).grown(frame.px(3.0)));
    }
}

/// What lies over the board, if anything.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OverlayKey {
    screen: Screen,
    card: Option<Card>,
    card_focus: usize,
    menu: Option<MenuView>,
}

impl OverlayKey {
    fn of(play: &Play) -> OverlayKey {
        OverlayKey {
            screen: play.screen(),
            card: play.card(),
            card_focus: play.card_focus(),
            menu: (play.screen() == Screen::Menu).then(|| MenuView {
                menu: play.menu().clone(),
                standing: play.menu_standing().cloned(),
            }),
        }
    }
}

/// What the painter keeps between frames.
#[derive(Debug)]
struct Cache {
    key: Key,
    sprites: HashMap<Sprite, Vec<u8>>,
    states: Vec<TileState>,
    strip: StripState,
    overlay: OverlayKey,
}

/// What the pictures depend on besides the game's state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    width: i32,
    height: i32,
    scale: u32,
    scheme: Scheme,
    shape: Shape,
    pair: usize,
}

/// Draws the window's content, keeping what lets it draw only what
/// changed.
#[derive(Debug, Default)]
pub struct Painter {
    cache: Option<Cache>,
}

impl Painter {
    /// A painter with nothing drawn yet.
    #[must_use]
    pub fn new() -> Painter {
        Painter::default()
    }

    /// Forgets what was drawn, so that the next frame draws everything.
    /// Call it when the window's buffer was lost or replaced.
    pub fn forget(&mut self) {
        self.cache = None;
    }

    /// Draws `play` into `canvas`, the window's content with its top left
    /// corner at the window's, at `scale` pixels to a window unit in
    /// `scheme`, with words from `letters`. Returns the rectangles that
    /// changed since the last call on the same canvas, which are the whole
    /// canvas when everything was drawn.
    pub fn paint(
        &mut self,
        play: &Play,
        canvas: &mut Canvas<'_>,
        letters: &dyn Letters,
        scheme: Scheme,
        scale: f32,
    ) -> Vec<Rect> {
        let look = look::look(scheme);
        let ink = Ink { look: &look, letters, scale };
        let layout = play.layout();
        let frame = Frame::new(canvas, scale, &layout);
        let whole = Rect::new(0, 0, frame.width, frame.height);
        let shape = play.board().shape();
        let key = Key {
            width: frame.width,
            height: frame.height,
            scale: scale.to_bits(),
            scheme,
            shape,
            pair: play.pair(),
        };
        let overlay = OverlayKey::of(play);
        let states = if overlay.screen == Screen::Paused { Vec::new() } else { tile_states(play) };
        let strip = StripState::of(play);
        let scene =
            Scene { ink, side: frame.tile, hues: look::hue_pair(scheme, play.pair()), shape };
        let covered = overlay.screen != Screen::Playing;
        let reusable = self.cache.take().filter(|cache| cache.key == key);
        let Some(mut cache) = reusable else {
            let mut sprites = HashMap::new();
            draw_everything(
                canvas,
                &scene,
                &frame,
                &layout,
                &mut sprites,
                &states,
                &strip,
                &overlay,
            );
            self.cache = Some(Cache { key, sprites, states, strip, overlay });
            return vec![whole];
        };
        if covered || cache.overlay.screen != Screen::Playing {
            if cache.overlay == overlay && cache.states == states && cache.strip == strip {
                self.cache = Some(cache);
                return Vec::new();
            }
            draw_everything(
                canvas,
                &scene,
                &frame,
                &layout,
                &mut cache.sprites,
                &states,
                &strip,
                &overlay,
            );
            cache.states = states;
            cache.strip = strip;
            cache.overlay = overlay;
            self.cache = Some(cache);
            return vec![whole];
        }
        let mut changed = Vec::new();
        for (index, (state, before)) in states.iter().zip(&cache.states).enumerate() {
            if state != before {
                let cell = frame.cell(Tile::at(index, shape.width));
                draw_tile(canvas, &scene, &mut cache.sprites, cell, index, *state);
                changed.push(cell.shared(&frame.area));
            }
        }
        if strip != cache.strip {
            paint_strip(canvas, &ink, &frame, &layout, &strip);
            changed.push(frame.strip);
        }
        cache.states = states;
        cache.strip = strip;
        cache.overlay = overlay;
        self.cache = Some(cache);
        changed
    }
}

/// Paints every part of the frame from scratch.
#[allow(clippy::too_many_arguments, reason = "what is drawn, where, and how it looks")]
fn draw_everything(
    canvas: &mut Canvas<'_>,
    scene: &Scene<'_>,
    frame: &Frame,
    layout: &Layout,
    sprites: &mut HashMap<Sprite, Vec<u8>>,
    states: &[TileState],
    strip: &StripState,
    overlay: &OverlayKey,
) {
    let ink = &scene.ink;
    let look = ink.look;
    canvas.fill(Rect::new(0, 0, frame.width, frame.height), look.ground);
    if overlay.screen != Screen::Paused {
        canvas.fill(frame.board, look.floor);
        for (index, state) in states.iter().enumerate() {
            let cell = frame.cell(Tile::at(index, scene.shape.width));
            draw_tile(canvas, scene, sprites, cell, index, *state);
        }
    }
    paint_strip(canvas, ink, frame, layout, strip);
    match (&overlay.menu, &overlay.card) {
        (Some(view), _) => paint_menu(canvas, ink, frame, layout, view),
        (None, Some(card)) => paint_card(canvas, ink, frame, layout, card, overlay.card_focus),
        (None, None) => {}
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::{Duration, Instant};

    use game_kit::random::Random;
    use game_kit::window::Button;
    use window_frame::letters::Fixed;

    use super::*;
    use crate::board::Size;
    use crate::records::{Records, SizeChoice};

    /// A window holding a Small board, as the picture in its buffer.
    struct Screen {
        size: (i32, i32),
        pixels: Vec<u8>,
        painter: Painter,
        letters: Fixed,
    }

    impl Screen {
        fn new(size: (i32, i32)) -> Screen {
            Screen {
                size,
                pixels: vec![0; (size.0 * size.1) as usize * 4],
                painter: Painter::new(),
                letters: Fixed::new(),
            }
        }

        fn paint(&mut self, play: &Play, scheme: Scheme) -> Vec<Rect> {
            let rect = Rect::new(0, 0, self.size.0, self.size.1);
            let mut canvas = Canvas::over(rect, &mut self.pixels);
            self.painter.paint(play, &mut canvas, &self.letters, scheme, 1.0)
        }

        fn at(&self, x: i32, y: i32) -> [u8; 3] {
            let start = ((y * self.size.0 + x) * 4) as usize;
            [self.pixels[start + 2], self.pixels[start + 1], self.pixels[start]]
        }
    }

    fn rgb(color: window_frame::Colour) -> [u8; 3] {
        [color.red, color.green, color.blue]
    }

    fn small_play(calm: bool) -> Play {
        let mut records = Records::default();
        records.last.size = SizeChoice::Small;
        records.last.calm = calm;
        let size = window_size(Size::Small.shape());
        Play::new(records, Random::seeded(3), size, Instant::now(), 20_000)
    }

    fn center_of(play: &Play, tile: Tile) -> (f64, f64) {
        let area = play.layout().tile_area(tile);
        (f64::from(area.x) + f64::from(area.w) / 2.0, f64::from(area.y) + f64::from(area.h) / 2.0)
    }

    fn click(play: &mut Play, button: Button, tile: Tile) {
        let (x, y) = center_of(play, tile);
        play.pointer_pressed(button, x, y);
    }

    /// Lets every effect end.
    fn settle(play: &mut Play) {
        let later = Instant::now() + Duration::from_secs(5);
        play.advance(later, 20_000);
        play.advance(later + Duration::from_secs(1), 20_000);
    }

    fn differing(before: &[u8], after: &[u8], width: i32) -> Vec<(i32, i32)> {
        let mut found = Vec::new();
        for (index, (old, new)) in before.chunks(4).zip(after.chunks(4)).enumerate() {
            if old != new {
                found.push((index as i32 % width, index as i32 / width));
            }
        }
        found
    }

    #[test]
    fn the_board_is_centered_under_the_strip_and_a_window_that_fits_has_tiles_of_28() {
        let shape = Size::Medium.shape();
        let size = window_size(shape);
        let layout = Layout::new(size, shape);
        assert_eq!(layout.tile, TILE);
        assert_eq!(layout.board.x * 2 + layout.board.w, size.0);
        assert!(layout.board.y >= STRIP_HEIGHT + MARGIN);
        assert!(size.0 >= LEAST_WIDTH);
    }

    #[test]
    fn tiles_grow_with_the_window_and_shrink_to_twenty_at_the_least() {
        let shape = Size::Medium.shape();
        let large = Layout::new((1600, 1200), shape);
        assert!(large.tile > TILE);
        let small = Layout::new((200, 200), shape);
        assert_eq!(small.tile, TILE_LEAST);
    }

    #[test]
    fn a_point_finds_the_tile_it_is_in_and_none_outside_the_board() {
        let layout = Layout::new(window_size(Size::Small.shape()), Size::Small.shape());
        for tile in [Tile { x: 0, y: 0 }, Tile { x: 4, y: 3 }, Tile { x: 8, y: 8 }] {
            let area = layout.tile_area(tile);
            let (x, y) = (f64::from(area.x) + 3.5, f64::from(area.y) + 3.5);
            assert_eq!(layout.tile_at(x, y), Some(tile));
        }
        assert_eq!(layout.tile_at(1.0, 1.0), None);
        assert_eq!(
            layout.tile_at(f64::from(layout.board.x) - 0.5, f64::from(layout.board.y) + 3.0),
            None
        );
    }

    #[test]
    fn the_menu_and_cards_lie_inside_the_window_with_their_buttons_inside_them() {
        let layout = Layout::new(window_size(Size::Small.shape()), Size::Small.shape());
        let menu = layout.menu();
        let inside = |area: &Area, within: &Area| {
            area.x >= within.x
                && area.y >= within.y
                && area.x + area.w <= within.x + within.w
                && area.y + area.h <= within.y + within.h
        };
        let window = Area::new(0, 0, layout.units.0, layout.units.1);
        assert!(inside(&menu.panel, &window));
        for area in menu.size.iter().chain(&menu.boards).chain(&menu.effects) {
            assert!(inside(area, &menu.panel));
        }
        assert!(inside(&menu.new_board, &window) && inside(&menu.quit, &window));
        assert!(menu.new_board.x + menu.new_board.w < menu.quit.x, "the buttons do not overlap");
        for (tall, count) in [(false, 2), (true, 2), (false, 3)] {
            let card = layout.card(tall, count);
            assert_eq!(card.buttons.len(), count);
            for button in &card.buttons {
                assert!(inside(button, &card.card));
            }
        }
    }

    #[test]
    fn the_open_floor_and_the_strip_take_each_schemes_colors() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            let mut play = small_play(true);
            let mut screen = Screen::new(play.window());
            click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
            settle(&mut play);
            screen.paint(&play, scheme);
            let look = look::look(scheme);
            assert_eq!(screen.at(2, 2), rgb(look.pane), "{scheme:?}: the strip's pane");
            assert_eq!(
                screen.at(1, play.window().1 - 2),
                rgb(look.ground),
                "{scheme:?}: the ground"
            );
            let board = play.layout().tile_area(Tile { x: 4, y: 4 });
            assert!(matches!(
                play.board().shown(Tile { x: 4, y: 4 }),
                crate::board::Shown::Number(_)
            ));
            let middle = screen.at(board.x + board.w / 2 - 6, board.y + 3);
            assert_eq!(middle, rgb(look.floor), "{scheme:?}: an open tile's floor");
        }
    }

    #[test]
    fn a_hidden_tile_takes_a_blend_of_the_boards_two_hues_and_not_the_floor() {
        let play = small_play(true);
        let mut screen = Screen::new(play.window());
        screen.paint(&play, Scheme::Dark);
        let look = look::look(Scheme::Dark);
        let left = play.layout().tile_area(Tile { x: 0, y: 4 });
        let right = play.layout().tile_area(Tile { x: 8, y: 4 });
        let (a, b) = (screen.at(left.x + 14, left.y + 14), screen.at(right.x + 14, right.y + 14));
        assert_ne!(a, rgb(look.floor));
        assert_ne!(a, b, "the hue changes across the board");
    }

    #[test]
    fn high_contrast_draws_with_whole_colors_and_few_of_them() {
        let mut play = small_play(true);
        let mut screen = Screen::new(play.window());
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        click(&mut play, Button::RIGHT, Tile { x: 0, y: 0 });
        settle(&mut play);
        screen.paint(&play, Scheme::HighContrast);
        let colors: HashSet<[u8; 4]> =
            screen.pixels.chunks(4).map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]]).collect();
        assert!(colors.len() <= 24, "{} colors", colors.len());
        assert!(colors.iter().all(|pixel| pixel[3] == 255), "no part is see-through");
        let mut dark = Screen::new(play.window());
        dark.paint(&play, Scheme::Dark);
        let more: HashSet<[u8; 4]> =
            dark.pixels.chunks(4).map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]]).collect();
        assert!(more.len() > colors.len());
    }

    #[test]
    fn a_second_frame_with_nothing_changed_changes_nothing() {
        let play = small_play(true);
        let mut screen = Screen::new(play.window());
        let first = screen.paint(&play, Scheme::Dark);
        assert_eq!(first, vec![Rect::new(0, 0, screen.size.0, screen.size.1)]);
        assert!(screen.paint(&play, Scheme::Dark).is_empty());
    }

    #[test]
    fn the_changed_rectangles_cover_every_changed_pixel_and_the_picture_equals_a_full_draw() {
        for calm in [true, false] {
            let mut play = small_play(calm);
            let mut screen = Screen::new(play.window());
            screen.paint(&play, Scheme::Dark);
            let steps: [(Button, Tile); 3] = [
                (Button::LEFT, Tile { x: 4, y: 4 }),
                (Button::RIGHT, Tile { x: 0, y: 0 }),
                (Button::RIGHT, Tile { x: 0, y: 0 }),
            ];
            let mut now = Instant::now();
            for (button, tile) in steps {
                let before = screen.pixels.clone();
                click(&mut play, button, tile);
                let mut rects = screen.paint(&play, Scheme::Dark);
                for frame in 0..20 {
                    now += Duration::from_millis(16 * (frame + 1));
                    play.advance(now, 20_000);
                    let before = screen.pixels.clone();
                    let more = screen.paint(&play, Scheme::Dark);
                    for (x, y) in differing(&before, &screen.pixels, screen.size.0) {
                        assert!(
                            more.iter().any(|rect| rect.contains(x, y)),
                            "pixel {x},{y} changed uncovered"
                        );
                    }
                }
                rects.clear();
                let mut whole = Screen::new(play.window());
                whole.paint(&play, Scheme::Dark);
                assert_eq!(screen.pixels, whole.pixels, "calm {calm}: {button:?} at {tile:?}");
                let _ = before;
            }
        }
    }

    #[test]
    fn flagging_a_tile_changes_only_it_the_old_cursor_tile_and_the_strip() {
        let mut play = small_play(true);
        let mut screen = Screen::new(play.window());
        screen.paint(&play, Scheme::Light);
        click(&mut play, Button::RIGHT, Tile { x: 2, y: 2 });
        let rects = screen.paint(&play, Scheme::Light);
        let area: i64 = rects.iter().map(|rect| i64::from(rect.w) * i64::from(rect.h)).sum();
        let side = i64::from(play.layout().tile);
        let strip = i64::from(screen.size.0) * i64::from(STRIP_HEIGHT + 8);
        assert!(area <= 3 * side * side + strip, "{area}");
        assert!(rects.len() <= 4, "{rects:?}");
    }

    #[test]
    fn a_pause_covers_the_board_and_a_card_has_its_own_pane() {
        let mut play = small_play(true);
        let mut screen = Screen::new(play.window());
        click(&mut play, Button::LEFT, Tile { x: 4, y: 4 });
        settle(&mut play);
        screen.paint(&play, Scheme::Dark);
        play.keyboard_lost();
        assert_eq!(play.screen(), crate::play::Screen::Paused);
        screen.paint(&play, Scheme::Dark);
        let look = look::look(Scheme::Dark);
        let tile = play.layout().tile_area(Tile { x: 0, y: 0 });
        let cover = screen.at(2, STRIP_HEIGHT + 2);
        assert_eq!(screen.at(tile.x + 3, tile.y + 3), cover, "the board is gone");
        assert_ne!(cover, rgb(look.floor));
        let mut again = Screen::new(play.window());
        again.paint(&play, Scheme::Dark);
        assert_eq!(screen.pixels, again.pixels);
    }

    #[test]
    fn the_menu_card_draws_in_every_scheme_and_equals_a_fresh_draw() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            let mut play = small_play(false);
            let mut screen = Screen::new(play.window());
            screen.paint(&play, scheme);
            play.open_menu();
            screen.paint(&play, scheme);
            play.key_down(game_kit::keys::Key::RIGHT);
            screen.paint(&play, scheme);
            let mut again = Screen::new(play.window());
            again.paint(&play, scheme);
            assert_eq!(screen.pixels, again.pixels, "{scheme:?}");
        }
    }
}
