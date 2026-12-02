// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing: where everything lies ([`Layout`]) and the pictures of the
//! menu, the field and the cards ([`Painter`]).
//!
//! Places are in window units, which the window's scale turns to pixels.
//! [`Layout`] is shared with `play.rs`, which finds a click's target in
//! the same places the painter draws.
//!
//! The field's ground and its stars are painted into a layer of their
//! own, and again only when the stars have drifted a pixel, the size or
//! the scheme changed. A frame copies back from the layer the places
//! where moving things were, draws the moving things between their last
//! two steps, and returns the rectangles it changed, so the window tells
//! the desktop about those and no more. A card, the menu and a new size
//! or scheme draw everything. The shapes of the ship, the drones, the
//! capsules and the bosses' parts are drawn once for each size and scheme
//! and copied from then on. High contrast draws with whole colors only:
//! its shapes are filled pixel by pixel without smoothing, and it has no
//! glow, gradient or fading. When the picture is wrong, compare a frame
//! with a full draw of the same state, which the tests at the bottom of
//! this file do.

use std::collections::HashMap;

use window_frame::canvas::{Line, all_round};
use window_frame::letters::{Face, Letters, middle};
use window_frame::{Canvas, Colour, Rect};

use crate::Scheme;
use crate::bosses::{Boss, Kind as BossKind, Part, WARNING_STEPS};
use crate::game::Game;
use crate::look::{self, Hue, Look};
use crate::play::{MenuRow, Play, SKY_STEPS_PER_UNIT, Screen, Shard};
use crate::said;
use crate::world::{
    FIELD_HEIGHT as FIELD_UNITS_DOWN, FIELD_WIDTH as FIELD_UNITS_ACROSS, Kind, Power, UNIT,
};

/// The window's width in units when it opens.
pub const WINDOW_WIDTH: u32 = 468;
/// The window's height in units when it opens.
pub const WINDOW_HEIGHT: u32 = 680;
/// The status strip's height in units.
pub const STRIP_HEIGHT: f32 = 40.0;
/// The least space in units kept above and below the field, so that the
/// glows never reach the strip.
pub const FIELD_MARGIN: f32 = 4.0;
/// The window's least width in units: the field at three quarters size.
pub const MIN_WIDTH: u32 = 315;
/// The window's least height in units: the field at three quarters size
/// under the strip, with its margins.
pub const MIN_HEIGHT: u32 = 468;

const FIELD_WIDTH: f32 = FIELD_UNITS_ACROSS as f32;
const FIELD_HEIGHT: f32 = FIELD_UNITS_DOWN as f32;

/// A rectangle in window units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    /// The left edge.
    pub x: f32,
    /// The top edge.
    pub y: f32,
    /// The width.
    pub w: f32,
    /// The height.
    pub h: f32,
}

impl Area {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Area {
        Area { x, y, w, h }
    }

    /// Whether the point (`x`, `y`) is inside.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// The horizontal middle.
    pub fn middle(&self) -> f32 {
        self.x + self.w / 2.0
    }
}

/// Where the parts of the menu lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuLayout {
    /// The little picture of a dart, a kite, a bolt and the ship.
    pub logo: Area,
    /// Where the title's words start, and the line they stand on.
    pub title: Area,
    /// The box that holds the three rows.
    pub panel: Area,
    /// The Start at row, label and choice.
    pub start_row: Area,
    /// The Speed row.
    pub speed_row: Area,
    /// The Effects row.
    pub effects_row: Area,
    /// The Start at choice.
    pub start_at: Area,
    /// The three speed choices.
    pub speed: [Area; 3],
    /// The two Effects choices, Full and Calm.
    pub effects: [Area; 2],
    /// The right edge of the labels of the rows.
    pub label_right: f32,
    /// The lines with the best score and the furthest stage.
    pub best: Area,
    /// The Play button.
    pub play: Area,
    /// The Quit button.
    pub quit: Area,
    /// The line of hints.
    pub hint: Area,
}

/// How tall a card is and what it holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CardShape {
    /// A title and a line, no buttons: a stage's card.
    Plain,
    /// A title, a line and two buttons: the Paused card.
    Short,
    /// A title, a line, a big number, two lines of pairs and two buttons.
    Tall,
}

/// Where the parts of a card lie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardLayout {
    /// The card.
    pub card: Area,
    /// The title's line.
    pub title: Area,
    /// The line under the title.
    pub subtitle: Area,
    /// The big number.
    pub big: Area,
    /// The lines of pairs.
    pub lines: [Area; 2],
    /// The default button.
    pub primary: Area,
    /// The other button.
    pub secondary: Area,
}

/// Where everything lies in a window of a size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The window's width in units.
    pub width: f32,
    /// The window's height in units.
    pub height: f32,
    field: Area,
    field_scale: f32,
}

impl Layout {
    /// The layout of a window `width` by `height` units: the field keeps
    /// its shape, is scaled to fill what is left under the strip and is
    /// centered.
    pub fn new(width: f32, height: f32) -> Layout {
        let room = (height - STRIP_HEIGHT - 2.0 * FIELD_MARGIN).max(1.0);
        let field_scale = (width / FIELD_WIDTH).min(room / FIELD_HEIGHT).max(0.01);
        let (w, h) = (FIELD_WIDTH * field_scale, FIELD_HEIGHT * field_scale);
        let field =
            Area::new((width - w) / 2.0, STRIP_HEIGHT + (height - STRIP_HEIGHT - h) / 2.0, w, h);
        Layout { width, height, field, field_scale }
    }

    /// The field's place.
    pub fn field(&self) -> Area {
        self.field
    }

    /// How many window units a field unit is.
    pub fn field_scale(&self) -> f32 {
        self.field_scale
    }

    /// Where the window's `x` is across the field, in field units.
    pub fn field_x(&self, x: f32) -> f32 {
        (x - self.field.x) / self.field_scale
    }

    /// The parts of the menu, centered in the window.
    pub fn menu(&self) -> MenuLayout {
        let middle = self.width / 2.0;
        let top = ((self.height - 352.0) / 2.0).max(8.0);
        let logo = Area::new(middle - 150.0, top, 64.0, 56.0);
        let title = Area::new(logo.x + 74.0, top, 230.0, 56.0);
        let panel = Area::new(middle - 152.0, top + 76.0, 304.0, 142.0);
        let at = |index: f32| panel.y + 18.0 + index * 40.0;
        let row = |index: f32| Area::new(panel.x + 10.0, at(index), 284.0, 28.0);
        let choices_at = panel.x + 88.0;
        let mut x = choices_at;
        let speed = [76.0, 70.0, 52.0].map(|w| {
            let area = Area::new(x, at(1.0), w, 28.0);
            x += w;
            area
        });
        let effects = [
            Area::new(choices_at, at(2.0), 62.0, 28.0),
            Area::new(choices_at + 62.0, at(2.0), 62.0, 28.0),
        ];
        let best = Area::new(middle - 150.0, panel.y + 142.0 + 14.0, 300.0, 46.0);
        let buttons = best.y + 46.0 + 12.0;
        MenuLayout {
            logo,
            title,
            panel,
            start_row: row(0.0),
            speed_row: row(1.0),
            effects_row: row(2.0),
            start_at: Area::new(choices_at, at(0.0), 150.0, 28.0),
            speed,
            effects,
            label_right: panel.x + 76.0,
            best,
            play: Area::new(middle - 108.0, buttons, 104.0, 28.0),
            quit: Area::new(middle + 4.0, buttons, 104.0, 28.0),
            hint: Area::new(0.0, buttons + 28.0 + 14.0, self.width, 16.0),
        }
    }

    /// The parts of a card of `shape` centered over the field.
    pub fn card(&self, shape: CardShape) -> CardLayout {
        let height = match shape {
            CardShape::Plain => 84.0,
            CardShape::Short => 127.0,
            CardShape::Tall => 222.0,
        };
        let middle = self.field.middle();
        let top = self.field.y + (self.field.h - height) / 2.0;
        let card = Area::new(middle - 150.0, top, 300.0, height);
        let buttons = top + height - 16.0 - 26.0;
        CardLayout {
            card,
            title: Area::new(card.x, top + 16.0, card.w, 28.0),
            subtitle: Area::new(card.x, top + 48.0, card.w, 20.0),
            big: Area::new(card.x, top + 74.0, card.w, 44.0),
            lines: [
                Area::new(card.x, top + 124.0, card.w, 20.0),
                Area::new(card.x, top + 146.0, card.w, 20.0),
            ],
            primary: Area::new(middle - 104.0, buttons, 100.0, 26.0),
            secondary: Area::new(middle + 4.0, buttons, 100.0, 26.0),
        }
    }
}

/// Where things are in pixels, for a canvas and a scale.
#[derive(Clone, Copy, Debug)]
struct Frame {
    width: i32,
    height: i32,
    scale: f32,
    layout: Layout,
    /// The field, in pixels.
    field: Rect,
    /// Pixels in a field unit.
    k: f32,
    /// Everything under the status strip.
    area: Rect,
    strip: Rect,
}

impl Frame {
    /// The frame of a canvas whose top left corner is the window's.
    fn new(canvas: &Canvas<'_>, scale: f32) -> Frame {
        let bounds = canvas.rect();
        let layout = Layout::new(bounds.w as f32 / scale, bounds.h as f32 / scale);
        let place = layout.field();
        let edge = |units: f32| (units * scale).round() as i32;
        let (left, top) = (edge(place.x), edge(place.y));
        let field =
            Rect::new(left, top, edge(place.x + place.w) - left, edge(place.y + place.h) - top);
        let strip_height = edge(STRIP_HEIGHT);
        Frame {
            width: bounds.w,
            height: bounds.h,
            scale,
            layout,
            field,
            k: field.w as f32 / FIELD_WIDTH,
            area: Rect::new(0, strip_height, bounds.w, bounds.h - strip_height),
            strip: Rect::new(0, 0, bounds.w, strip_height),
        }
    }

    fn px(&self, units: f32) -> i32 {
        (units * self.scale).round() as i32
    }

    fn rect(&self, area: Area) -> Rect {
        let (left, top) = (self.px(area.x), self.px(area.y));
        Rect::new(left, top, self.px(area.x + area.w) - left, self.px(area.y + area.h) - top)
    }

    /// Where a place of the field, in 256ths of a unit, is in pixels.
    fn place(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.field.x as f32 + x / UNIT as f32 * self.k,
            self.field.y as f32 + y / UNIT as f32 * self.k,
        )
    }

    /// Where a point of the field, in units, is in pixels.
    fn units(&self, x: f32, y: f32) -> (f32, f32) {
        (self.field.x as f32 + x * self.k, self.field.y as f32 + y * self.k)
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

/// `from` and `to` mixed, `share` of the way to `to`.
fn lerp(from: Colour, to: Colour, share: f32) -> Colour {
    look::mix(from, to, share)
}

/// A color that goes through `stops`, each a place from 0 to 1 and a
/// color, at `at`.
fn along(stops: &[(f32, Colour)], at: f32) -> Colour {
    for pair in stops.windows(2) {
        let ((from_at, from), (to_at, to)) = (pair[0], pair[1]);
        if at <= to_at {
            return lerp(from, to, (at - from_at) / (to_at - from_at));
        }
    }
    stops[stops.len() - 1].1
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
/// stepped in squares and kept inside `clip`.
fn line(
    canvas: &mut Canvas<'_>,
    solid: bool,
    (from, to): ((f32, f32), (f32, f32)),
    width: f32,
    color: Colour,
    clip: Rect,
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
        canvas.fill(Rect::new(x, y, size, size).shared(&clip), color);
    }
}

/// Fills the shape with the corners `corners`, which turns one way
/// throughout. Without smoothing the pixels whose middles lie inside
/// are filled.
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

/// Writes pairs of a quiet label and the bold words after it, on one
/// line, in the middle of `rect`.
fn paint_pairs(canvas: &mut Canvas<'_>, ink: &Ink<'_>, rect: Rect, pairs: &[(String, String)]) {
    let look = ink.look;
    let gap = (14.0 * ink.scale).round() as i32;
    let space = (4.0 * ink.scale).round() as i32;
    let width = |pair: &(String, String)| {
        ink.width(13.5, Face::PLAIN, &pair.0) + space + ink.width(13.5, Face::HEAVY, &pair.1)
    };
    let total: i32 = pairs.iter().map(width).sum::<i32>() + gap * (pairs.len() as i32 - 1).max(0);
    let mut x = rect.x + (rect.w - total) / 2;
    for pair in pairs {
        x += ink.write(canvas, (x, rect.y, rect.h), (13.5, Face::PLAIN, look.muted), &pair.0)
            + space;
        x += ink.write(canvas, (x, rect.y, rect.h), (13.5, Face::HEAVY, look.text), &pair.1) + gap;
    }
}

/// Draws a button, in the default style or not, with its label.
fn paint_button(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    area: Area,
    label: &str,
    primary: bool,
) {
    let look = ink.look;
    let rect = frame.rect(area);
    let (colors, edge, words) = if primary {
        (look.primary, look.primary_edge, look.primary_text)
    } else {
        (look.button, look.button_edge, look.text)
    };
    let fill = |at: f32| {
        if at < 0.49 {
            lerp(colors[0], colors[1], at / 0.49)
        } else if at < 0.5 {
            colors[2]
        } else {
            lerp(colors[2], colors[3], (at - 0.5) / 0.5)
        }
    };
    panel(canvas, ink, rect, 3.0, &fill, (edge, 1));
    ink.write_in(canvas, rect, (13.5, Face::PLAIN, words), label);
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

/// How many times across and down a pixel of a smooth shape is sampled.
const SAMPLES: u32 = 4;

/// Whether the point (`x`, `y`) is inside the shape with the corners
/// `pts`, which may bulge inwards.
fn inside_polygon(pts: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut last = pts.len() - 1;
    for (index, &(xi, yi)) in pts.iter().enumerate() {
        let (xj, yj) = pts[last];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        last = index;
    }
    inside
}

/// Fills the shape with the corners `pts` with the colors `color_at`
/// gives for the middle of each pixel. Without smoothing a pixel is
/// filled when its middle is inside.
fn fill_polygon(
    canvas: &mut Canvas<'_>,
    solid: bool,
    pts: &[(f32, f32)],
    color_at: &dyn Fn(f32, f32) -> Colour,
) {
    let (mut left, mut top, mut right, mut bottom) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in pts {
        (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x), bottom.max(y));
    }
    let around = Rect::new(
        left.floor() as i32,
        top.floor() as i32,
        (right.ceil() - left.floor()) as i32,
        (bottom.ceil() - top.floor()) as i32,
    );
    let bounds = around.shared(&canvas.rect());
    if bounds.is_empty() {
        return;
    }
    let across = if solid { 1 } else { SAMPLES };
    let mut picture = Vec::with_capacity(Canvas::bytes_of(&bounds));
    for y in bounds.y..bounds.bottom() {
        for x in bounds.x..bounds.right() {
            let mut held = 0;
            for down in 0..across {
                for side in 0..across {
                    let at_x = x as f32 + (side as f32 + 0.5) / across as f32;
                    let at_y = y as f32 + (down as f32 + 0.5) / across as f32;
                    held += u32::from(inside_polygon(pts, at_x, at_y));
                }
            }
            if held == 0 {
                picture.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let color = color_at(x as f32 + 0.5, y as f32 + 0.5);
            let cover = u32::from(color.cover) * held / (across * across);
            picture.extend_from_slice(&[color.red, color.green, color.blue, cover as u8]);
        }
    }
    canvas.picture(bounds, &picture);
}

/// The corners of an ellipse about (`x`, `y`) with the radii `rx` and
/// `ry`, turned `turn` radians.
fn ellipse(x: f32, y: f32, rx: f32, ry: f32, turn: f32) -> Vec<(f32, f32)> {
    let (sin, cos) = turn.sin_cos();
    (0..28)
        .map(|index| {
            let angle = index as f32 / 28.0 * std::f32::consts::TAU;
            let (px, py) = (rx * angle.cos(), ry * angle.sin());
            (x + px * cos - py * sin, y + px * sin + py * cos)
        })
        .collect()
}

/// The corners of a regular hexagon of radius `radius` about (`x`, `y`),
/// with a corner at the top and bottom.
fn hexagon(x: f32, y: f32, radius: f32) -> Vec<(f32, f32)> {
    (0..6)
        .map(|index| {
            let angle = (60.0 * index as f32 + 30.0).to_radians();
            (x + radius * angle.cos(), y + radius * angle.sin())
        })
        .collect()
}

/// The corners of a box with rounded corners.
fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Vec<(f32, f32)> {
    let mut corners = Vec::new();
    for (cx, cy, start) in [
        (x + w - radius, y + radius, -90.0_f32),
        (x + w - radius, y + h - radius, 0.0),
        (x + radius, y + h - radius, 90.0),
        (x + radius, y + radius, 180.0),
    ] {
        for step in 0..=4 {
            let angle = (start + step as f32 * 22.5).to_radians();
            corners.push((cx + radius * angle.cos(), cy + radius * angle.sin()));
        }
    }
    corners
}

/// A box's four corners.
fn boxed(x: f32, y: f32, w: f32, h: f32) -> Vec<(f32, f32)> {
    vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

/// The points of a curve from `from` to `to` bent by two control points.
fn curve(from: (f32, f32), c1: (f32, f32), c2: (f32, f32), to: (f32, f32)) -> Vec<(f32, f32)> {
    (0..=8)
        .map(|step| {
            let t = step as f32 / 8.0;
            let u = 1.0 - t;
            let part = |a: f32, b: f32, c: f32, d: f32| {
                u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
            };
            (part(from.0, c1.0, c2.0, to.0), part(from.1, c1.1, c2.1, to.1))
        })
        .collect()
}

/// A pen that draws the pieces of the game about a point: shapes are
/// given in field units from that point and scaled by `k` pixels a unit.
struct Brush<'c, 'd> {
    canvas: &'c mut Canvas<'d>,
    look: &'c Look,
    k: f32,
    at: (f32, f32),
}

impl Brush<'_, '_> {
    fn solid(&self) -> bool {
        self.look.scheme == Scheme::HighContrast
    }

    fn pts(&self, local: &[(f32, f32)]) -> Vec<(f32, f32)> {
        local.iter().map(|&(x, y)| (self.at.0 + x * self.k, self.at.1 + y * self.k)).collect()
    }

    /// The colors of a gloss on `base`, lighter at the top.
    fn gloss(&self, base: Colour) -> [(f32, Colour); 3] {
        let lift = if self.look.scheme == Scheme::Dark { 0.32 } else { 0.22 };
        [
            (0.0, lerp(base, Colour::WHITE, lift)),
            (0.5, base),
            (1.0, lerp(base, Colour::BLACK, 0.25)),
        ]
    }

    /// Draws a line of `width` units through `local`, closed if asked.
    fn path(&mut self, local: &[(f32, f32)], width: f32, color: Colour, closed: bool) {
        let pts = self.pts(local);
        let count = if closed { pts.len() } else { pts.len() - 1 };
        let width = (width * self.k).max(1.0);
        if self.solid() {
            let clip = self.canvas.rect();
            for index in 0..count {
                let pair = (pts[index], pts[(index + 1) % pts.len()]);
                line(self.canvas, true, pair, width, color, clip);
            }
        } else {
            let lines: Vec<Line> = (0..count)
                .map(|index| Line { from: pts[index], to: pts[(index + 1) % pts.len()] })
                .collect();
            self.canvas.stroke(&lines, width, color);
        }
    }

    /// Fills `local` with a gloss on `base` (`whole` in high contrast)
    /// and draws its edge.
    fn glossy(&mut self, local: &[(f32, f32)], base: Colour, whole: Colour) {
        let pts = self.pts(local);
        let (top, bottom) = pts.iter().fold((f32::MAX, f32::MIN), |(top, bottom), point| {
            (top.min(point.1), bottom.max(point.1))
        });
        let solid = self.solid();
        let stops = self.gloss(base);
        fill_polygon(self.canvas, solid, &pts, &|_, y| {
            if solid { whole } else { along(&stops, (y - top) / (bottom - top).max(1.0)) }
        });
        let edge = if solid { Colour::BLACK } else { lerp(base, Colour::BLACK, 0.45) };
        self.path(local, if solid { 1.4 } else { 1.0 }, edge, true);
    }

    /// Fills `local` with brushed steel lit by `lift` (0 to 1), or in high
    /// contrast black with a white edge.
    fn steel(&mut self, local: &[(f32, f32)], lift: f32) {
        let base = lerp(self.look.steel, Colour::WHITE, lift * 0.35);
        if self.solid() {
            let pts = self.pts(local);
            fill_polygon(self.canvas, true, &pts, &|_, _| Colour::BLACK);
            self.path(local, 1.6, Colour::WHITE, true);
            return;
        }
        let pts = self.pts(local);
        let (top, bottom) = pts.iter().fold((f32::MAX, f32::MIN), |(top, bottom), point| {
            (top.min(point.1), bottom.max(point.1))
        });
        let stops = [
            (0.0, lerp(base, Colour::WHITE, 0.35)),
            (0.5, base),
            (1.0, lerp(base, Colour::BLACK, 0.3)),
        ];
        fill_polygon(self.canvas, false, &pts, &|_, y| {
            along(&stops, (y - top) / (bottom - top).max(1.0))
        });
        self.path(local, 1.0, lerp(base, Colour::BLACK, 0.45), true);
    }

    /// Fills `local` with one color.
    fn flat(&mut self, local: &[(f32, f32)], color: Colour) {
        let pts = self.pts(local);
        let solid = self.solid();
        fill_polygon(self.canvas, solid, &pts, &|_, _| color);
    }

    fn disc(&mut self, x: f32, y: f32, radius: f32, color: Colour) {
        let center = (self.at.0 + x * self.k, self.at.1 + y * self.k);
        let solid = self.solid();
        disc(self.canvas, solid, center, radius * self.k, color);
    }
}

/// How far a boss's part is lit by its warning, in fifths: 0 to 4.
fn lit_level(part: &Part) -> u8 {
    (part.warning * 4 / WARNING_STEPS).min(4) as u8
}

/// The pieces that are drawn once for a size and a scheme and copied
/// after that.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Piece {
    Ship,
    Drone(Kind, bool),
    Capsule(Power),
    LanternBody { open: bool, lit: u8 },
    Pod(u8),
    LoomFrame,
    Shuttle(u8),
    Moon(u8),
    OrreryCore(u8),
    Wing { right: bool, lit: u8 },
    Bar(u8),
    Crown(u8),
}

impl Piece {
    /// How far the piece reaches from its middle: left, up, right and
    /// down, in units.
    fn reach(self) -> (f32, f32, f32, f32) {
        match self {
            Piece::Ship => (16.0, 14.0, 16.0, 26.0),
            Piece::Drone(..) => (14.0, 24.0, 14.0, 16.0),
            Piece::Capsule(_) => (16.0, 11.0, 16.0, 11.0),
            Piece::LanternBody { .. } => (50.0, 62.0, 50.0, 50.0),
            Piece::Pod(_) => (15.0, 19.0, 15.0, 19.0),
            Piece::LoomFrame => (200.0, 60.0, 200.0, 40.0),
            Piece::Shuttle(_) => (35.0, 17.0, 35.0, 17.0),
            Piece::Moon(_) => (13.0, 13.0, 13.0, 13.0),
            Piece::OrreryCore(_) => (35.0, 26.0, 35.0, 26.0),
            Piece::Wing { .. } => (34.0, 24.0, 34.0, 24.0),
            Piece::Bar(_) => (64.0, 6.0, 64.0, 6.0),
            Piece::Crown(_) => (24.0, 70.0, 24.0, 56.0),
        }
    }
}

const SHIP_OUTLINE: [(f32, f32); 11] = [
    (0.0, -12.0),
    (4.0, -4.0),
    (14.0, 6.0),
    (14.0, 10.0),
    (5.0, 8.0),
    (3.0, 12.0),
    (-3.0, 12.0),
    (-5.0, 8.0),
    (-14.0, 10.0),
    (-14.0, 6.0),
    (-4.0, -4.0),
];

/// Draws the ship about the brush's point: an arrowhead with its core
/// marked by the cockpit and, in the dark, a soft engine glow.
fn draw_ship(brush: &mut Brush<'_, '_>) {
    let look = *brush.look;
    let k = brush.k;
    if brush.solid() {
        brush.flat(&SHIP_OUTLINE, look.ship_top);
        brush.path(&SHIP_OUTLINE, 1.5, look.ship_edge, true);
        brush.flat(&[(0.0, -6.0), (2.4, 0.0), (0.0, 3.0), (-2.4, 0.0)], Colour::BLACK);
        return;
    }
    if look.scheme == Scheme::Dark {
        let center = (brush.at.0, brush.at.1 + 14.0 * k);
        let reach = (9.0 * k).ceil() as i32 + 1;
        let area = Rect::new(
            center.0.round() as i32 - reach,
            center.1.round() as i32 - reach,
            2 * reach,
            2 * reach,
        );
        brush.canvas.round_each(area, 0, |x, y| {
            let at = (x as f32 + 0.5 - center.0).hypot(y as f32 + 0.5 - center.1);
            let share = ((9.0 * k - at) / (8.0 * k)).clamp(0.0, 1.0);
            Colour::rgb(0x8F_D0FF).covering((share * 0.7 * 255.0).round() as u8)
        });
    }
    let lift = if look.scheme == Scheme::Dark { 0.4 } else { 0.2 };
    let stops = [
        (0.0, lerp(look.ship_top, Colour::WHITE, lift)),
        (0.5, look.ship_top),
        (1.0, look.ship_bottom),
    ];
    let pts = brush.pts(&SHIP_OUTLINE);
    let (top, bottom) = (brush.at.1 - 12.0 * k, brush.at.1 + 12.0 * k);
    fill_polygon(brush.canvas, false, &pts, &|_, y| along(&stops, (y - top) / (bottom - top)));
    brush.path(&SHIP_OUTLINE, 1.0, look.ship_edge, true);
    brush.path(&[(0.0, -9.0), (-3.0, -2.0)], 1.0, Colour::WHITE.covering(140), false);
    let cockpit = if look.scheme == Scheme::Dark { look.field_top } else { look.field_bottom };
    brush.flat(&ellipse(0.0, -1.0, 2.2, 4.0, 0.0), cockpit);
}

/// Draws the drone `kind` about the brush's point.
fn draw_drone(brush: &mut Brush<'_, '_>, kind: Kind, cracked: bool) {
    let look = *brush.look;
    let base = look::drone_color(look.scheme, kind);
    let solid = brush.solid();
    let dark = |share: f32| if solid { Colour::BLACK } else { lerp(base, Colour::BLACK, share) };
    match kind {
        Kind::Dart => {
            let wings =
                [(-11.0, -8.0), (0.0, 1.0), (11.0, -8.0), (11.0, -2.0), (0.0, 9.0), (-11.0, -2.0)];
            brush.glossy(&wings, base, base);
            let dot = if solid { Colour::BLACK } else { lerp(base, Colour::WHITE, 0.65) };
            brush.disc(0.0, -3.5, 2.0, dot);
        }
        Kind::Kite => {
            let tail = curve((0.0, -10.0), (3.0, -14.0), (-3.0, -17.0), (0.0, -21.0));
            let tail_color = if solid { base } else { lerp(base, Colour::BLACK, 0.2) };
            brush.path(&tail, 1.4, tail_color, false);
            for y in [-14.0_f32, -19.0] {
                brush.flat(&[(0.0, y), (3.0, y - 2.0), (3.0, y + 2.0)], base);
                brush.flat(&[(0.0, y), (-3.0, y - 2.0), (-3.0, y + 2.0)], base);
            }
            brush.glossy(&[(0.0, -10.0), (9.0, 0.0), (0.0, 12.0), (-9.0, 0.0)], base, base);
            brush.path(&[(0.0, -10.0), (0.0, 12.0)], 1.0, dark(0.35), false);
            brush.path(&[(-9.0, 0.0), (9.0, 0.0)], 1.0, dark(0.35), false);
        }
        Kind::Seed => {
            for x in [-4.0_f32, 4.0] {
                brush.flat(
                    &ellipse(x, -11.0, 2.4, 3.6, x / 10.0),
                    if solid { base } else { dark(0.15) },
                );
            }
            brush.glossy(&ellipse(0.0, 0.0, 10.0, 11.0, 0.0), base, base);
            let seam = curve((0.0, -10.0), (-2.0, -3.0), (2.0, 3.0), (0.0, 10.0));
            brush.path(&seam, 1.3, dark(0.4), false);
        }
        Kind::Prism => {
            brush.glossy(&hexagon(0.0, 0.0, 14.0), base, base);
            brush.path(&hexagon(0.0, 0.0, 9.0), 1.4, dark(0.4), true);
            let dot = if solid { Colour::BLACK } else { lerp(base, Colour::WHITE, 0.7) };
            brush.disc(0.0, 0.0, 3.0, dot);
            if cracked {
                let crack = [(-6.0, -12.0), (-3.0, -6.0), (-6.0, -1.0), (-2.0, 5.0), (-4.0, 12.0)];
                brush.path(&crack, 1.3, dark(0.55), false);
            }
        }
    }
}

type Segment = ((f32, f32), (f32, f32));

/// The strokes of the icon of `power`, in units from its middle.
fn icon_segments(power: Power) -> Vec<Segment> {
    let closed = |pts: &[(f32, f32)]| -> Vec<Segment> {
        (0..pts.len()).map(|index| (pts[index], pts[(index + 1) % pts.len()])).collect()
    };
    match power {
        Power::Twin => vec![((-3.0, -5.0), (-3.0, 5.0)), ((3.0, -5.0), (3.0, 5.0))],
        Power::Fan => {
            vec![((0.0, 5.0), (-5.5, -4.5)), ((0.0, 5.0), (0.0, -5.5)), ((0.0, 5.0), (5.5, -4.5))]
        }
        Power::Rapid => vec![
            ((-5.0, 0.5), (0.0, -4.5)),
            ((0.0, -4.5), (5.0, 0.5)),
            ((-5.0, 5.0), (0.0, 0.0)),
            ((0.0, 0.0), (5.0, 5.0)),
        ],
        Power::Shield => closed(&hexagon(0.0, 0.0, 5.6)),
        Power::Life => {
            let mut lines = closed(&[(-2.0, -5.0), (2.0, 4.0), (-6.0, 4.0)]);
            lines.push(((5.0, -4.5), (5.0, -0.5)));
            lines.push(((3.0, -2.5), (7.0, -2.5)));
            lines
        }
    }
}

/// Draws the icon of `power` with its middle at `center`, `k` pixels to
/// the icon's unit, in `color`.
fn icon(
    canvas: &mut Canvas<'_>,
    solid: bool,
    power: Power,
    center: (f32, f32),
    k: f32,
    color: Colour,
) {
    let clip = canvas.rect();
    let at = |(x, y): (f32, f32)| (center.0 + x * k, center.1 + y * k);
    for (from, to) in icon_segments(power) {
        line(canvas, solid, (at(from), at(to)), 1.7 * k, color, clip);
    }
}

/// Draws a capsule about the brush's point: a pebble with the icon of
/// its power, in the power's color.
fn draw_capsule(brush: &mut Brush<'_, '_>, power: Power) {
    let look = *brush.look;
    let k = brush.k;
    let (width, height) = (30.0 * k, 19.0 * k);
    let rect = Rect::new(
        (brush.at.0 - width / 2.0).round() as i32,
        (brush.at.1 - height / 2.0).round() as i32,
        width.round() as i32,
        height.round() as i32,
    );
    let radius = rect.h / 2;
    if brush.solid() {
        let middle = brush.at.1;
        let ends = [rect.x as f32 + radius as f32, rect.right() as f32 - radius as f32];
        for x in ends {
            disc(brush.canvas, true, (x, middle), radius as f32, look.pebble);
        }
        brush
            .canvas
            .fill(Rect::new(rect.x + radius, rect.y, rect.w - 2 * radius, rect.h), look.pebble);
        icon(brush.canvas, true, power, brush.at, k, Colour::BLACK);
        return;
    }
    let rim = look::power_color(look.scheme, power);
    let (lift, sink) = if look.scheme == Scheme::Dark { (0.12, 0.25) } else { (0.0, 0.06) };
    let top = lerp(look.pebble, Colour::WHITE, lift);
    let bottom = lerp(look.pebble, Colour::BLACK, sink);
    brush.canvas.round(rect, all_round(radius), |y| lerp(top, bottom, down(rect, y)));
    brush.canvas.ring(rect, radius, ((1.8 * k).round() as i32).max(1), rim);
    icon(brush.canvas, false, power, brush.at, k, rim);
}

/// Draws one of the pieces of a boss about the brush's point. `lit` is
/// how far the part is into its warning, in fifths.
fn draw_piece(brush: &mut Brush<'_, '_>, piece: Piece) {
    let look = *brush.look;
    let scheme = look.scheme;
    let solid = brush.solid();
    let hue =
        |hue: Hue, lit: u8| lerp(look::hue(scheme, hue), Colour::WHITE, f32::from(lit) * 0.09);
    let whole = |color: u32| Colour::rgb(color);
    let lift = |lit: u8| f32::from(lit) * 0.25;
    match piece {
        Piece::Ship => draw_ship(brush),
        Piece::Drone(kind, cracked) => draw_drone(brush, kind, cracked),
        Piece::Capsule(power) => draw_capsule(brush, power),
        Piece::LanternBody { open, lit } => {
            for d in [-1.0_f32, 1.0] {
                let x = d * 34.0 - if d < 0.0 { 14.0 } else { 0.0 };
                brush.steel(&boxed(x, -3.0, 14.0, 6.0), 0.0);
            }
            let handle: Vec<(f32, f32)> = (0..=8)
                .map(|step| {
                    let angle = step as f32 / 8.0 * std::f32::consts::PI;
                    (9.0 * angle.cos(), -50.0 - 9.0 * angle.sin())
                })
                .collect();
            let handle_color =
                if solid { Colour::WHITE } else { lerp(look.steel, Colour::BLACK, 0.2) };
            brush.path(&handle, 3.0, handle_color, false);
            brush.steel(&hexagon(0.0, 0.0, 46.0), lift(lit));
            if solid {
                brush.path(&hexagon(0.0, 0.0, 46.0), 2.0, Colour::WHITE, true);
            }
            let amber = hue(Hue::Amber, lit);
            if open {
                let glow = if solid { whole(0xFF_D166) } else { lerp(amber, Colour::WHITE, 0.5) };
                brush.disc(0.0, 0.0, 16.0, glow);
            }
            for index in -2..=2_i32 {
                let (y, half) = (index as f32 * 12.0, 30.0 - index.abs() as f32 * 4.0);
                let thick = if open { 3.0 } else { 7.0 };
                let shutter = rounded(-half, y - thick / 2.0, 2.0 * half, thick, thick.min(2.0));
                brush.glossy(&shutter, amber, whole(0xFF_D166));
            }
        }
        Piece::Pod(lit) => {
            let violet = hue(Hue::Violet, lit);
            brush.glossy(&rounded(-13.0, -17.0, 26.0, 34.0, 9.0), violet, whole(0x6F_E7FF));
            let nozzle = if solid { Colour::BLACK } else { lerp(violet, Colour::BLACK, 0.55) };
            brush.disc(0.0, 12.0, 4.0, nozzle);
        }
        Piece::LoomFrame => {
            let warp = if solid { Colour::WHITE } else { look.star.covering(89) };
            let mut x = -170.0_f32;
            while x <= 170.0 {
                brush.path(&[(x, -22.0), (x, 12.0)], 1.0, warp, false);
                x += 14.0;
            }
            brush.steel(&rounded(-180.0, -31.0, 360.0, 10.0, 3.0), 0.0);
            brush.steel(&rounded(-180.0, 12.0, 360.0, 10.0, 3.0), 0.0);
            let tooth = if solid { Colour::WHITE } else { lerp(look.steel, Colour::BLACK, 0.2) };
            let mut x = -170.0_f32;
            while x <= 170.0 {
                brush.flat(&[(x - 3.0, 22.0), (x + 3.0, 22.0), (x, 28.0)], tooth);
                x += 14.0;
            }
            let teal = look::hue(scheme, Hue::Teal);
            for d in [-1.0_f32, 1.0] {
                brush.glossy(
                    &rounded(d * 188.0 - 10.0, -46.0, 20.0, 82.0, 6.0),
                    teal,
                    whole(0x7C_FF9B),
                );
                let knob = lerp(teal, Colour::WHITE, 0.2);
                brush.glossy(&ellipse(d * 188.0, -46.0, 7.0, 7.0, 0.0), knob, whole(0x7C_FF9B));
            }
        }
        Piece::Shuttle(lit) => {
            let coral = hue(Hue::Coral, lit);
            let mut outline = curve((-32.0, 0.0), (-20.0, -15.0), (20.0, -15.0), (32.0, 0.0));
            outline.extend(curve((32.0, 0.0), (20.0, 15.0), (-20.0, 15.0), (-32.0, 0.0)));
            outline.dedup();
            brush.glossy(&outline, coral, whole(0xFF_D166));
            let seam = if solid { Colour::BLACK } else { lerp(coral, Colour::BLACK, 0.45) };
            brush.path(&[(-18.0, 0.0), (18.0, 0.0)], 1.6, seam, false);
            let dot = if solid { Colour::BLACK } else { lerp(coral, Colour::WHITE, 0.6) };
            brush.disc(0.0, 0.0, 3.5, dot);
        }
        Piece::Moon(lit) => {
            let amber = hue(Hue::Amber, lit);
            brush.glossy(&ellipse(0.0, 0.0, 11.0, 11.0, 0.0), amber, whole(0xFF_D166));
            let crater = if solid { Colour::BLACK } else { lerp(amber, Colour::BLACK, 0.3) };
            brush.disc(-3.0, -2.0, 2.2, crater);
            brush.disc(4.0, 3.0, 1.6, crater);
        }
        Piece::OrreryCore(lit) => {
            let violet = hue(Hue::Violet, lit);
            brush.glossy(&ellipse(0.0, 0.0, 24.0, 24.0, 0.0), violet, whole(0x6F_E7FF));
            if solid {
                brush.path(&ellipse(0.0, 0.0, 24.0, 24.0, 0.0), 2.0, Colour::WHITE, true);
            }
            let ring = if solid { Colour::WHITE } else { look::hue(scheme, Hue::Teal) };
            brush.path(&ellipse(0.0, 0.0, 32.0, 7.0, -0.3), 2.5, ring, true);
        }
        Piece::Wing { right, lit } => {
            let d = if right { 1.0_f32 } else { -1.0 };
            let (ox, oy) = (d * 47.0, 14.0);
            let shift = |pts: &[(f32, f32)]| -> Vec<(f32, f32)> {
                pts.iter().map(|&(x, y)| (x - ox, y - oy)).collect()
            };
            let violet = hue(Hue::Violet, lit);
            let blade = [(d * 16.0, -6.0), (d * 78.0, 20.0), (d * 70.0, 34.0), (d * 16.0, 18.0)];
            brush.glossy(&shift(&blade), violet, whole(0x6F_E7FF));
            let tip = ellipse(d * 72.0, 30.0, 8.0, 8.0, 0.0);
            brush.glossy(&shift(&tip), hue(Hue::Amber, lit), whole(0xFF_D166));
        }
        Piece::Bar(lit) => brush.steel(&rounded(-62.0, -4.0, 124.0, 8.0, 3.0), lift(lit)),
        Piece::Crown(lit) => {
            let coral = hue(Hue::Coral, lit);
            let body = [
                (0.0, -62.0),
                (18.0, -40.0),
                (18.0, 30.0),
                (0.0, 50.0),
                (-18.0, 30.0),
                (-18.0, -40.0),
            ];
            brush.glossy(&body, coral, whole(0xFF_D166));
            let spike = if solid { Colour::WHITE } else { lerp(coral, Colour::WHITE, 0.3) };
            for d in [-1.0_f32, 0.0, 1.0] {
                let top = if d == 0.0 { -66.0 } else { -58.0 };
                brush.flat(
                    &[(d * 12.0, top), (d * 12.0 + 4.0, -48.0), (d * 12.0 - 4.0, -48.0)],
                    spike,
                );
            }
            let core =
                if solid { Colour::BLACK } else { lerp(hue(Hue::Amber, lit), Colour::WHITE, 0.55) };
            brush.disc(0.0, 10.0, 8.0, core);
            let arcs = if solid { whole(0x7C_FF9B) } else { look::hue(scheme, Hue::Teal) };
            for start in [-0.9_f32, 2.25] {
                let arc: Vec<(f32, f32)> = (0..=6)
                    .map(|step| {
                        let angle = start + 1.1 * step as f32 / 6.0;
                        (20.0 * angle.cos(), 10.0 + 20.0 * angle.sin())
                    })
                    .collect();
                brush.path(&arc, 4.0, arcs, false);
            }
        }
    }
}

/// A piece drawn once, as red, green, blue and cover for each pixel, to
/// copy onto the canvas with its middle at (`ox`, `oy`).
#[derive(Debug)]
struct Sprite {
    ox: i32,
    oy: i32,
    w: i32,
    h: i32,
    rgba: Vec<u8>,
}

impl Sprite {
    /// Draws `piece` at `k` pixels a unit.
    fn of(look: &Look, piece: Piece, k: f32) -> Sprite {
        const PAD: i32 = 3;
        let (left, up, right, below) = piece.reach();
        let (ox, oy) = ((left * k).ceil() as i32 + PAD, (up * k).ceil() as i32 + PAD);
        let (w, h) = (ox + (right * k).ceil() as i32 + PAD, oy + (below * k).ceil() as i32 + PAD);
        let area = Rect::new(0, 0, w, h);
        let mut pixels = vec![0; Canvas::bytes_of(&area)];
        {
            let mut canvas = Canvas::over(area, &mut pixels);
            let mut brush = Brush { canvas: &mut canvas, look, k, at: (ox as f32, oy as f32) };
            draw_piece(&mut brush, piece);
        }
        let mut rgba = Vec::with_capacity(pixels.len());
        for pixel in pixels.as_chunks::<4>().0 {
            let [blue, green, red, cover] = *pixel;
            let straight = |part: u8| {
                if cover == 0 {
                    0
                } else {
                    (u32::from(part) * 255 / u32::from(cover)).min(255) as u8
                }
            };
            rgba.extend_from_slice(&[straight(red), straight(green), straight(blue), cover]);
        }
        Sprite { ox, oy, w, h, rgba }
    }

    /// Puts the sprite on `canvas` with its middle at `center`, only
    /// where it is inside `clip`, and returns the pixels it covers.
    fn put(&self, canvas: &mut Canvas<'_>, center: (f32, f32), clip: Rect) -> Rect {
        let rect = Rect::new(
            center.0.round() as i32 - self.ox,
            center.1.round() as i32 - self.oy,
            self.w,
            self.h,
        );
        // The field's edge clips a sprite, and the canvas is larger than
        // the field, so the canvas's own clipping is not enough.
        let seen = rect.shared(&clip);
        if seen.is_empty() {
            return rect;
        }
        if seen == rect {
            canvas.picture(rect, &self.rgba);
            return rect;
        }
        let mut part = Vec::with_capacity(Canvas::bytes_of(&seen));
        for y in seen.y..seen.bottom() {
            let start = (((y - rect.y) * rect.w + (seen.x - rect.x)) as usize) * 4;
            part.extend_from_slice(&self.rgba[start..start + seen.w as usize * 4]);
        }
        canvas.picture(seen, &part);
        rect
    }
}

/// The pieces drawn so far at one size and in one scheme.
#[derive(Debug, Default)]
struct Sprites {
    made_for: Option<(u32, Scheme)>,
    pieces: HashMap<Piece, Sprite>,
}

impl Sprites {
    /// Puts `piece` on `canvas` with its middle at `center`, drawing it
    /// first if it was not drawn at this size and in this scheme.
    fn put(
        &mut self,
        canvas: &mut Canvas<'_>,
        ink: &Ink<'_>,
        (k, clip): (f32, Rect),
        piece: Piece,
        center: (f32, f32),
    ) -> Rect {
        let made_for = (k.to_bits(), ink.look.scheme);
        if self.made_for != Some(made_for) {
            self.pieces.clear();
            self.made_for = Some(made_for);
        }
        let piece = if ink.solid() { whole_piece(piece) } else { piece };
        self.pieces
            .entry(piece)
            .or_insert_with(|| Sprite::of(ink.look, piece, k))
            .put(canvas, center, clip)
    }
}

/// `piece` without the brightening of a warning, which high contrast
/// does with a ring instead.
fn whole_piece(piece: Piece) -> Piece {
    match piece {
        Piece::LanternBody { open, .. } => Piece::LanternBody { open, lit: 0 },
        Piece::Pod(_) => Piece::Pod(0),
        Piece::Shuttle(_) => Piece::Shuttle(0),
        Piece::Moon(_) => Piece::Moon(0),
        Piece::OrreryCore(_) => Piece::OrreryCore(0),
        Piece::Wing { right, .. } => Piece::Wing { right, lit: 0 },
        Piece::Bar(_) => Piece::Bar(0),
        Piece::Crown(_) => Piece::Crown(0),
        other => other,
    }
}

/// Draws one of the ship's bolts about `center`: a thin bar going up,
/// with a soft blue glow in the dark.
fn draw_bolt(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    (k, clip): (f32, Rect),
    center: (f32, f32),
) -> Rect {
    let look = ink.look;
    let reach = (10.0 * k).ceil() as i32 + 2;
    let round = (center.0.round() as i32, center.1.round() as i32);
    let area = Rect::new(round.0 - reach, round.1 - reach, 2 * reach, 2 * reach);
    if ink.solid() {
        let width = (3.0 * k).round().max(2.0) as i32;
        let bar = Rect::new(
            round.0 - width / 2,
            round.1 - (6.0 * k).round() as i32,
            width,
            (12.0 * k).round() as i32,
        );
        canvas.fill(bar.shared(&clip), look.bolt);
        return area;
    }
    if look.scheme == Scheme::Dark {
        let (near, far) = (k, 10.0 * k);
        canvas.round_each(area.shared(&clip), 0, |x, y| {
            let at = (x as f32 + 0.5 - center.0).hypot(y as f32 + 0.5 - center.1);
            let share = ((far - at) / (far - near)).clamp(0.0, 1.0);
            Colour::rgb(0x8F_D0FF).covering((share * 0.45 * 255.0).round() as u8)
        });
    }
    let (half_width, half_height) = (1.5 * k, 6.0 * k);
    let body = Rect::new(
        (center.0 - half_width).round() as i32,
        (center.1 - half_height).round() as i32,
        (2.0 * half_width).round().max(1.0) as i32,
        (2.0 * half_height).round() as i32,
    );
    if body.shared(&clip) == body {
        canvas.round(body, all_round(body.w / 2), |_| look.bolt);
    } else {
        canvas.fill(body.shared(&clip), look.bolt);
    }
    area
}

/// Draws one of the enemy's shots about `center`: a small diamond going
/// down, with an edge to tell it from the ship's bolts.
fn draw_shot(canvas: &mut Canvas<'_>, ink: &Ink<'_>, k: f32, center: (f32, f32)) -> Rect {
    let look = ink.look;
    let at = |x: f32, y: f32| (center.0 + x * k, center.1 + y * k);
    let corners = [at(0.0, -6.0), at(4.0, 0.0), at(0.0, 6.0), at(-4.0, 0.0)];
    polygon(canvas, ink.solid(), &corners, look.shot);
    if let (Some(edge), false) = (look.shot_edge, ink.solid()) {
        let lines: Vec<Line> = (0..4)
            .map(|index| Line { from: corners[index], to: corners[(index + 1) % 4] })
            .collect();
        canvas.stroke(&lines, k.max(1.0), edge);
    }
    let reach = (7.0 * k).ceil() as i32 + 2;
    Rect::new(
        center.0.round() as i32 - reach,
        center.1.round() as i32 - reach,
        2 * reach,
        2 * reach,
    )
}

/// Draws a piece of a drone that went down, fading as it ages.
fn draw_shard(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    shard: &Shard,
    fraction: f32,
) -> Rect {
    let center = frame
        .place(between(shard.prev_x, shard.x, fraction), between(shard.prev_y, shard.y, fraction));
    let radius = shard.size as f32 / 2.0 * frame.k;
    let (sin, cos) = (shard.angle as f32).to_radians().sin_cos();
    let corners = [(-1.0, -0.5), (0.9, -0.8), (0.6, 0.7), (-0.7, 0.5)].map(|(x, y): (f32, f32)| {
        (center.0 + (x * cos - y * sin) * radius, center.1 + (x * sin + y * cos) * radius)
    });
    let base = look::drone_color(ink.look.scheme, shard.kind);
    let color = lerp(base, Colour::WHITE, 0.25).covering(shard.cover());
    polygon(canvas, false, &corners, color);
    let reach = (radius * 1.3).ceil() as i32 + 2;
    Rect::new(
        center.0.round() as i32 - reach,
        center.1.round() as i32 - reach,
        2 * reach,
        2 * reach,
    )
}

/// Draws the glow of a part about to fire at `center`, `intensity` of
/// the way (0 to 1) to its brightest, or in high contrast a ring.
fn draw_warning(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    center: (f32, f32),
    radius: f32,
    intensity: f32,
) -> Rect {
    let look = ink.look;
    let reach = radius.ceil() as i32 + 3;
    let round = (center.0.round() as i32, center.1.round() as i32);
    let area = Rect::new(round.0 - reach, round.1 - reach, 2 * reach, 2 * reach);
    if ink.solid() {
        let ring: Vec<(f32, f32)> = (0..36)
            .map(|step| {
                let angle = step as f32 / 36.0 * std::f32::consts::TAU;
                (center.0 + radius * angle.cos(), center.1 + radius * angle.sin())
            })
            .collect();
        for index in 0..ring.len() {
            let pair = (ring[index], ring[(index + 1) % ring.len()]);
            line(canvas, true, pair, 2.5 * ink.scale.max(1.0), look.warning, area);
        }
        return area;
    }
    let top = if look.scheme == Scheme::Dark { 0.55 } else { 0.35 };
    canvas.round_each(area, 0, |x, y| {
        let at = (x as f32 + 0.5 - center.0).hypot(y as f32 + 0.5 - center.1);
        let share = (1.0 - at / radius).clamp(0.0, 1.0) * intensity * top;
        look.warning.covering((share * 255.0).round() as u8)
    });
    area
}

/// A moving thing's place between its last two steps.
fn between(before: i32, now: i32, fraction: f32) -> f32 {
    before as f32 + (now - before) as f32 * fraction
}

/// Where a thing that moves is, in pixels, `fraction` of the way from
/// its place before the last step to its place now.
fn spot(frame: &Frame, place: &crate::world::Place, fraction: f32) -> (f32, f32) {
    frame.place(
        between(place.before_x, place.x, fraction),
        between(place.before_y, place.y, fraction),
    )
}

/// Draws the boss, its warnings and its thread marks, and returns the
/// pixels it touched.
fn draw_boss(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    sprites: &mut Sprites,
    frame: &Frame,
    boss: &Boss,
    fraction: f32,
    touched: &mut Vec<Rect>,
) {
    let look = ink.look;
    let k = frame.k;
    for mark in boss.marks() {
        let left = frame.units(mark.from as f32, 0.0).0.round() as i32;
        let right = frame.units(mark.to as f32, 0.0).0.round() as i32;
        let top = frame.units(0.0, 100.0).1.round() as i32;
        let column = Rect::new(left, top, right - left, frame.field.bottom() - top);
        if ink.solid() {
            let edge = (2.0 * ink.scale).round().max(2.0) as i32;
            canvas.fill(Rect::new(column.x, column.y, edge, column.h), look.mark);
            canvas.fill(Rect::new(column.right() - edge, column.y, edge, column.h), look.mark);
        } else {
            let share = 0.5 + 0.5 * mark.warning as f32 / WARNING_STEPS as f32;
            let color = look.mark.covering((f32::from(look.mark.cover) * share).round() as u8);
            canvas.fill(column, color);
        }
        touched.push(column);
    }
    let parts = boss.parts();
    let warn =
        |canvas: &mut Canvas<'_>, part: &Part, center: (f32, f32), touched: &mut Vec<Rect>| {
            if part.warning == 0 || !part.is_alive() {
                return;
            }
            let radius =
                (part.half.w.max(part.half.h) as f32 / UNIT as f32 * 0.7).clamp(22.0, 60.0);
            let intensity = part.warning as f32 / WARNING_STEPS as f32;
            touched.push(draw_warning(canvas, ink, center, radius * k, intensity));
        };
    let mut put =
        |canvas: &mut Canvas<'_>, piece: Piece, center: (f32, f32), touched: &mut Vec<Rect>| {
            touched.push(sprites.put(canvas, ink, (k, frame.field), piece, center));
        };
    match boss.kind() {
        BossKind::Lantern => {
            let lamp = &parts[2];
            let lamp_at = spot(frame, &lamp.place, fraction);
            warn(canvas, lamp, lamp_at, touched);
            if lamp.is_alive() {
                put(
                    canvas,
                    Piece::LanternBody { open: boss.is_open(), lit: lit_level(lamp) },
                    lamp_at,
                    touched,
                );
            }
            for pod in &parts[..2] {
                let at = spot(frame, &pod.place, fraction);
                warn(canvas, pod, at, touched);
                if pod.is_alive() {
                    put(canvas, Piece::Pod(lit_level(pod)), at, touched);
                }
            }
        }
        BossKind::Loom => {
            put(canvas, Piece::LoomFrame, frame.units(210.0, 62.0), touched);
            let shuttle = &parts[0];
            let at = spot(frame, &shuttle.place, fraction);
            warn(canvas, shuttle, at, touched);
            if shuttle.is_alive() {
                put(canvas, Piece::Shuttle(lit_level(shuttle)), at, touched);
            }
        }
        BossKind::Orrery => {
            let core = &parts[3];
            let middle = spot(frame, &core.place, fraction);
            let ring_color = if ink.solid() { Colour::WHITE } else { look.star.covering(115) };
            for dash in 0..24 {
                let from = (dash as f32 * 15.0).to_radians();
                let to = ((dash as f32 * 15.0) + 7.0).to_radians();
                let at = |angle: f32| {
                    (middle.0 + 58.0 * k * angle.cos(), middle.1 + 58.0 * k * angle.sin())
                };
                let width = ink.scale.max(1.0);
                line(canvas, ink.solid(), (at(from), at(to)), width, ring_color, frame.area);
            }
            touched.push(Rect::new(
                (middle.0 - 62.0 * k).floor() as i32,
                (middle.1 - 62.0 * k).floor() as i32,
                (124.0 * k).ceil() as i32 + 2,
                (124.0 * k).ceil() as i32 + 2,
            ));
            warn(canvas, core, middle, touched);
            if core.is_alive() {
                put(canvas, Piece::OrreryCore(lit_level(core)), middle, touched);
            }
            for moon in &parts[..3] {
                let at = spot(frame, &moon.place, fraction);
                warn(canvas, moon, at, touched);
                if moon.is_alive() {
                    put(canvas, Piece::Moon(lit_level(moon)), at, touched);
                }
            }
        }
        BossKind::Zenith => {
            let mut walk = |canvas: &mut Canvas<'_>,
                            part: &Part,
                            piece: Piece,
                            down: f32,
                            touched: &mut Vec<Rect>| {
                if !part.is_alive() {
                    return;
                }
                let mut at = spot(frame, &part.place, fraction);
                at.1 += down * k;
                warn(canvas, part, at, touched);
                put(canvas, piece, at, touched);
            };
            walk(
                canvas,
                &parts[0],
                Piece::Wing { right: false, lit: lit_level(&parts[0]) },
                0.0,
                touched,
            );
            walk(
                canvas,
                &parts[1],
                Piece::Wing { right: true, lit: lit_level(&parts[1]) },
                0.0,
                touched,
            );
            walk(canvas, &parts[2], Piece::Bar(lit_level(&parts[2])), 0.0, touched);
            walk(canvas, &parts[3], Piece::Crown(lit_level(&parts[3])), 6.0, touched);
            for plate in boss.plates() {
                let at = spot(frame, plate, fraction);
                let rect = Rect::new(
                    (at.0 - 10.0 * k).round() as i32,
                    (at.1 - 10.0 * k).round() as i32,
                    (20.0 * k).round() as i32,
                    (20.0 * k).round() as i32,
                );
                if ink.solid() {
                    canvas.fill(rect, Colour::WHITE);
                    canvas
                        .fill(rect.grown(-(ink.scale.round().max(1.0) as i32 * 2)), Colour::BLACK);
                } else {
                    let steel = look.steel;
                    canvas.round(rect, all_round((2.0 * k).round() as i32), |y| {
                        lerp(
                            lerp(steel, Colour::WHITE, 0.35),
                            lerp(steel, Colour::BLACK, 0.3),
                            down(rect, y),
                        )
                    });
                    canvas.ring(
                        rect,
                        (2.0 * k).round() as i32,
                        1,
                        lerp(steel, Colour::BLACK, 0.45),
                    );
                }
                touched.push(rect.grown(1));
            }
        }
    }
}

/// Draws the ship, with the ring that shows its protection and the
/// hexagon of a Shield, and returns the pixels it touched.
fn draw_ship_with_rings(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    sprites: &mut Sprites,
    frame: &Frame,
    game: &Game,
    fraction: f32,
    touched: &mut Vec<Rect>,
) {
    let look = ink.look;
    let ship = &game.world().ship;
    let center = frame.place(between(ship.before_x, ship.x, fraction), ship.y() as f32);
    let k = frame.k;
    if game.is_ship_out() {
        return;
    }
    if ship.is_protected() {
        let mut brush = Brush { canvas: &mut *canvas, look, k, at: center };
        let ring = ellipse(0.0, 0.0, 21.0, 21.0, 0.0);
        brush.path(&ring, 1.6, look.ring, true);
        touched.push(Rect::new(
            (center.0 - 24.0 * k).floor() as i32,
            (center.1 - 24.0 * k).floor() as i32,
            (48.0 * k).ceil() as i32 + 2,
            (48.0 * k).ceil() as i32 + 2,
        ));
    }
    if ship.shield {
        let color = look::power_color(look.scheme, Power::Shield);
        let color = if ink.solid() { look.ring } else { color };
        let mut brush = Brush { canvas: &mut *canvas, look, k, at: center };
        brush.path(&hexagon(0.0, 0.0, 22.0), 2.0, color, true);
        touched.push(Rect::new(
            (center.0 - 25.0 * k).floor() as i32,
            (center.1 - 25.0 * k).floor() as i32,
            (50.0 * k).ceil() as i32 + 2,
            (50.0 * k).ceil() as i32 + 2,
        ));
    }
    touched.push(sprites.put(canvas, ink, (k, frame.field), Piece::Ship, center));
}

/// Draws everything that moves, between its last two steps by
/// `fraction`, and returns the rectangles it may have touched.
fn draw_moving(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    sprites: &mut Sprites,
    frame: &Frame,
    play: &Play,
    game: &Game,
    fraction: f32,
) -> Vec<Rect> {
    let mut touched = Vec::new();
    let world = game.world();
    if let Some(boss) = game.boss() {
        draw_boss(canvas, ink, sprites, frame, boss, fraction, &mut touched);
    }
    for drone in &world.drones {
        let piece = Piece::Drone(drone.kind, drone.is_cracked());
        touched.push(sprites.put(
            canvas,
            ink,
            (frame.k, frame.field),
            piece,
            spot(frame, &drone.place, fraction),
        ));
    }
    for capsule in &world.capsules {
        let piece = Piece::Capsule(capsule.power);
        touched.push(sprites.put(
            canvas,
            ink,
            (frame.k, frame.field),
            piece,
            spot(frame, &capsule.place, fraction),
        ));
    }
    for shot in &world.shots {
        touched.push(draw_shot(canvas, ink, frame.k, spot(frame, &shot.place, fraction)));
    }
    draw_ship_with_rings(canvas, ink, sprites, frame, game, fraction, &mut touched);
    for bolt in &world.bolts {
        touched.push(draw_bolt(
            canvas,
            ink,
            (frame.k, frame.field),
            spot(frame, &bolt.place, fraction),
        ));
    }
    if !ink.solid() {
        for shard in play.shards() {
            touched.push(draw_shard(canvas, ink, frame, shard, fraction));
        }
    }
    touched.into_iter().map(|rect| rect.shared(&frame.area)).collect()
}

/// Everything about the status strip that its picture depends on.
#[derive(Clone, Debug, PartialEq)]
struct StripState {
    score: u32,
    stage: u32,
    name: &'static str,
    /// The boss's name, how many pixels of its bar are filled, and where
    /// each notch lies.
    boss: Option<(&'static str, i32, Vec<i32>)>,
    lives: u32,
    bars: [i32; 3],
}

/// The timed powers, in the order their bars show.
const TIMED: [Power; 3] = [Power::Twin, Power::Fan, Power::Rapid];

impl StripState {
    fn of(frame: &Frame, game: &Game) -> StripState {
        let bar = frame.px(36.0);
        let mut bars = [-1; 3];
        for (slot, power) in bars.iter_mut().zip(TIMED) {
            if let Some(timer) = game.timer(power) {
                *slot = (i64::from(bar) * i64::from(timer.left) / i64::from(timer.total)) as i32;
            }
        }
        let wide = frame.px(118.0);
        let boss = game.boss().map(|boss| {
            let total = i64::from(boss.total().max(1));
            let at = |strength: u32| (i64::from(wide) * i64::from(strength) / total) as i32;
            let notches = boss.notches();
            let inner = notches[..notches.len().saturating_sub(1)].iter().map(|&n| at(n)).collect();
            (boss.kind().name(), at(boss.left()), inner)
        });
        StripState {
            score: game.score(),
            stage: game.stage(),
            name: game.stage_name(),
            boss,
            lives: game.lives(),
            bars,
        }
    }
}

/// Paints the status strip: the score at the left, the stage in the
/// middle or a boss's name over its bar of strength, and at the right a
/// bar for each timed power and the lives as small ships.
fn paint_strip(canvas: &mut Canvas<'_>, ink: &Ink<'_>, frame: &Frame, state: &StripState) {
    let look = ink.look;
    let strip = frame.strip;
    canvas.fill(strip, look.pane);
    let edge = frame.px(if ink.solid() { 2.0 } else { 1.0 }).max(1);
    canvas.fill(Rect::new(0, strip.bottom() - edge, strip.w, edge), look.border);
    let rows = strip.h - edge;
    let mut x = frame.px(12.0);
    x += ink.write(canvas, (x, 0, rows), (13.0, Face::PLAIN, look.muted), "Score") + frame.px(6.0);
    ink.write(canvas, (x, 0, rows), (19.0, Face::HEAVY, look.text), &said::grouped(state.score));
    if let Some((name, filled, notches)) = &state.boss {
        let wide = frame.px(118.0);
        let (bar_h, left) = (frame.px(6.0).max(2), (frame.width - wide) / 2);
        let name_rows = frame.px(18.0);
        let top = frame.px(6.0);
        let width = ink.width(13.0, Face::HEAVY, name);
        ink.write(
            canvas,
            ((frame.width - width) / 2, top, name_rows),
            (13.0, Face::HEAVY, look.text),
            name,
        );
        let bar = Rect::new(left, top + name_rows + frame.px(3.0), wide, bar_h);
        if ink.solid() {
            outline(canvas, bar, 1, look.border);
            canvas.fill(
                Rect::new(bar.x + 1, bar.y + 1, (*filled - 2).max(0), bar.h - 2),
                look.strength,
            );
            for notch in notches {
                canvas.fill(Rect::new(bar.x + notch - 1, bar.y, 2, bar.h), look.text);
            }
        } else {
            let radius = bar.h / 2;
            canvas.round(bar, all_round(radius), |_| look.sunken);
            canvas.round(
                Rect::new(bar.x, bar.y, (*filled).max(0), bar.h),
                all_round(radius),
                |_| look.strength,
            );
            canvas.ring(bar, radius, 1, look.border);
            for notch in notches {
                canvas.fill(Rect::new(bar.x + notch, bar.y, 1, bar.h), look.text.covering(180));
            }
        }
    } else {
        let number = format!("Stage {}", state.stage);
        let title = format!(" \u{b7} {}", state.name);
        let wide = ink.width(14.0, Face::HEAVY, &number) + ink.width(14.0, Face::PLAIN, &title);
        let at = (frame.width - wide) / 2;
        let first = ink.write(canvas, (at, 0, rows), (14.0, Face::HEAVY, look.text), &number);
        ink.write(canvas, (at + first, 0, rows), (14.0, Face::PLAIN, look.muted), &title);
    }
    let middle = rows as f32 / 2.0;
    let mini = frame.scale * 0.46;
    let width = frame.px(14.0);
    let mut right = frame.width - frame.px(12.0);
    for _ in 0..state.lives {
        let center = ((right - width / 2) as f32, middle);
        let mut brush = Brush { canvas: &mut *canvas, look, k: mini, at: center };
        draw_ship(&mut brush);
        right -= width + frame.px(3.0);
    }
    right -= frame.px(9.0);
    for (power, filled) in TIMED.iter().zip(state.bars).rev() {
        if filled < 0 {
            continue;
        }
        let full = frame.px(36.0);
        let bar = Rect::new(right - full, (rows - frame.px(6.0)) / 2, full, frame.px(6.0).max(2));
        let radius = bar.h / 2;
        if ink.solid() {
            outline(canvas, bar, 1, look.border);
            canvas
                .fill(Rect::new(bar.x + 1, bar.y + 1, (filled - 2).max(0), bar.h - 2), look.accent);
        } else {
            canvas.round(bar, all_round(radius), |_| look.sunken);
            canvas.ring(bar, radius, 1, look.border);
            canvas.round(Rect::new(bar.x, bar.y, filled.max(0), bar.h), all_round(radius), |_| {
                look.accent
            });
        }
        let color = if ink.solid() { look.accent } else { look::power_color(look.scheme, *power) };
        icon(
            canvas,
            ink.solid(),
            *power,
            ((bar.x - frame.px(11.0)) as f32, middle),
            frame.scale,
            color,
        );
        right = bar.x - frame.px(24.0);
    }
}

/// Draws the card over the field: what dims the field, the card and its
/// words and buttons.
fn paint_card(canvas: &mut Canvas<'_>, ink: &Ink<'_>, frame: &Frame, play: &Play) {
    let Some(card) = play.card() else { return };
    let look = ink.look;
    if !card.buttons.is_empty() {
        canvas.fill(frame.area, look.scrim);
    }
    let places = frame.layout.card(card.shape);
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
        let big_rect = frame.rect(places.big);
        ink.write_in(canvas, big_rect, (34.0, Face::HEAVY, look.text), big);
        if card.badge {
            let width = ink.width(34.0, Face::HEAVY, big);
            let badge = Rect::new(
                big_rect.x + (big_rect.w + width) / 2 + frame.px(10.0),
                big_rect.y + (big_rect.h - frame.px(20.0)) / 2,
                ink.width(12.5, Face::HEAVY, "New best") + frame.px(20.0),
                frame.px(20.0),
            );
            panel(canvas, ink, badge, 10.0, &|_| look.ground, (look.badge, 1));
            ink.write_in(canvas, badge, (12.5, Face::HEAVY, look.badge), "New best");
        }
    }
    for (index, pairs) in card.lines.iter().take(2).enumerate() {
        paint_pairs(canvas, ink, frame.rect(places.lines[index]), pairs);
    }
    if let [first, second] = card.buttons {
        paint_button(canvas, ink, frame, places.primary, first, true);
        paint_button(canvas, ink, frame, places.secondary, second, false);
        let focused = if play.card_focus() == 0 { places.primary } else { places.secondary };
        paint_focus(canvas, ink, frame.rect(focused).grown(frame.px(3.0)));
    }
}

/// Draws the little picture of a dart, a kite, a bolt and the ship.
fn paint_logo(canvas: &mut Canvas<'_>, ink: &Ink<'_>, logo: Area) {
    let scale = ink.scale;
    let at = |x: f32, y: f32| ((logo.x + x) * scale, (logo.y + y) * scale);
    let look = ink.look;
    let mut brush = Brush { canvas: &mut *canvas, look, k: scale, at: at(16.0, 12.0) };
    draw_drone(&mut brush, Kind::Dart, false);
    brush.at = at(48.0, 22.0);
    draw_drone(&mut brush, Kind::Kite, false);
    brush.at = at(30.0, 44.0);
    draw_ship(&mut brush);
    draw_bolt(canvas, ink, (scale, canvas.rect()), at(30.0, 28.0));
}

/// Draws the menu over the whole canvas.
fn paint_menu(canvas: &mut Canvas<'_>, ink: &Ink<'_>, frame: &Frame, play: &Play) {
    let look = ink.look;
    let menu = play.menu();
    let places = frame.layout.menu();
    canvas.fill(Rect::new(0, 0, frame.width, frame.height), look.ground);
    paint_logo(canvas, ink, places.logo);
    ink.write(
        canvas,
        (frame.px(places.title.x), frame.px(places.title.y), frame.px(places.title.h)),
        (28.0, Face::HEAVY, look.text),
        "Zenith Zappers",
    );

    let panel_rect = frame.rect(places.panel);
    let edge = if ink.solid() { 2 } else { 1 };
    panel(canvas, ink, panel_rect, 6.0, &|_| look.pane, (look.border, edge));
    let label_right = frame.px(places.label_right);
    for (area, label) in
        [(places.start_at, "Start at"), (places.speed[0], "Speed"), (places.effects[0], "Effects")]
    {
        let row = frame.rect(area);
        let width = ink.width(13.5, Face::PLAIN, label);
        ink.write(
            canvas,
            (label_right - width, row.y, row.h),
            (13.5, Face::PLAIN, look.muted),
            label,
        );
    }

    let combo = frame.rect(places.start_at);
    panel(canvas, ink, combo, 4.0, &|_| look.ground, (look.control, 1));
    let name = said::stage_label(menu.start_stage);
    ink.write(
        canvas,
        (combo.x + frame.px(10.0), combo.y, combo.h),
        (13.5, Face::PLAIN, look.text),
        &name,
    );
    let chevron = |x: f32, y: f32| {
        (
            (combo.right() - frame.px(18.0)) as f32 + x * ink.scale,
            combo.y as f32 + combo.h as f32 / 2.0 - 3.0 * ink.scale + y * ink.scale,
        )
    };
    for pair in [(1.5, 1.5), (5.0, 5.0), (8.5, 1.5)].windows(2) {
        let (from, to) = (chevron(pair[0].0, pair[0].1), chevron(pair[1].0, pair[1].1));
        line(canvas, ink.solid(), (from, to), 1.6 * ink.scale, look.text, combo);
    }

    for (index, speed) in crate::game::Speed::ALL.into_iter().enumerate() {
        paint_choice(
            canvas,
            ink,
            frame.rect(places.speed[index]),
            speed.name(),
            speed == menu.speed,
        );
    }
    for (index, effects) in crate::records::Effects::ALL.into_iter().enumerate() {
        paint_choice(
            canvas,
            ink,
            frame.rect(places.effects[index]),
            effects.name(),
            effects == menu.effects,
        );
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
        MenuRow::StartAt => paint_focus(canvas, ink, around(places.start_at, places.start_at)),
        MenuRow::Speed => paint_focus(canvas, ink, around(places.speed[0], places.speed[2])),
        MenuRow::Effects => paint_focus(canvas, ink, around(places.effects[0], places.effects[1])),
        MenuRow::Play => paint_focus(canvas, ink, frame.rect(places.play).grown(frame.px(3.0))),
        MenuRow::Quit => paint_focus(canvas, ink, frame.rect(places.quit).grown(frame.px(3.0))),
    }

    let best = play.records().best(menu.speed);
    let line_rect = frame.rect(places.best);
    let half = line_rect.h / 2;
    paint_pairs(
        canvas,
        ink,
        Rect::new(line_rect.x, line_rect.y, line_rect.w, half),
        &[(format!("Best at {}", menu.speed.name()), said::grouped(best.score))],
    );
    paint_pairs(
        canvas,
        ink,
        Rect::new(line_rect.x, line_rect.y + half, line_rect.w, half),
        &[("Furthest stage".to_owned(), best.stage.to_string())],
    );
    paint_button(canvas, ink, frame, places.play, "Play", true);
    paint_button(canvas, ink, frame, places.quit, "Quit", false);
    ink.write_in(
        canvas,
        frame.rect(places.hint),
        (12.5, Face::PLAIN, look.muted),
        "Arrows choose and change, Enter plays",
    );
}

/// The stars: where each lies across and down the field in units, and
/// how bright it is, from 0 to 1. The same every time.
fn stars(count: usize) -> Vec<(f32, f32, f32)> {
    let mut state = 0x02F6_E2B1_u32;
    let mut next = move || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345) & 0x7FFF_FFFF;
        state as f32 / 0x7FFF_FFFF as f32
    };
    (0..count).map(|_| (next() * FIELD_WIDTH, next() * FIELD_HEIGHT, next())).collect()
}

/// Paints the field's ground and its stars, `drift` units down, into
/// `canvas`.
fn paint_sky(canvas: &mut Canvas<'_>, ink: &Ink<'_>, frame: &Frame, drift: f32) {
    let look = ink.look;
    let field = frame.field;
    canvas.fill_rows(field, |y| lerp(look.field_top, look.field_bottom, down(field, y)));
    let solid = ink.solid();
    for (x, y, bright) in stars(if solid { 34 } else { 80 }) {
        let (at_x, at_y) = frame.units(x, (y + drift).rem_euclid(FIELD_HEIGHT));
        if solid {
            let size = ((1.5 * frame.k).round() as i32).max(1);
            canvas.fill(Rect::new(at_x.round() as i32, at_y.round() as i32, size, size), look.star);
            continue;
        }
        let alpha =
            if look.scheme == Scheme::Dark { 0.18 + bright * 0.6 } else { 0.10 + bright * 0.25 };
        let radius = (0.6 + bright * 0.9) * frame.k;
        disc(canvas, false, (at_x, at_y), radius, look.star.covering((alpha * 255.0) as u8));
    }
    if solid {
        outline(canvas, field, 1, look.border);
    }
}

/// What the painter keeps between frames.
#[derive(Debug)]
struct Cache {
    key: Key,
    /// The layer, a canvas's pixels over `Frame::area`.
    layer: Vec<u8>,
}

/// What the layer depends on besides the game's state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    width: i32,
    height: i32,
    scale: u32,
    scheme: Scheme,
    /// How many units the stars have drifted.
    drift: u32,
}

/// Draws the window's content, keeping what lets it draw only what
/// changed.
#[derive(Debug, Default)]
pub struct Painter {
    cache: Option<Cache>,
    sprites: Sprites,
    /// Where moving things were drawn last frame.
    drawn: Vec<Rect>,
    /// The strip as it was drawn last frame, if the last frame was a
    /// stage in play.
    strip: Option<StripState>,
    /// Whether the last frame was a stage in play, which can be drawn
    /// over its last picture.
    ready: bool,
}

impl Painter {
    /// A painter with nothing drawn yet.
    pub fn new() -> Painter {
        Painter::default()
    }

    /// Forgets what was drawn, so that the next frame draws everything.
    /// Call it when the window's buffer was lost or replaced.
    pub fn forget(&mut self) {
        self.cache = None;
        self.ready = false;
        self.strip = None;
        self.drawn.clear();
    }

    /// Draws `play` into `canvas`, the window's content with its top
    /// left corner at the window's, at `scale` pixels to a window unit
    /// in `scheme`, with words from `letters`. Moving things are drawn
    /// `fraction` of the way from where they were before the last step
    /// to where they are. Returns the rectangles that changed since the
    /// last call on the same canvas, which are the whole canvas when
    /// everything was drawn.
    pub fn paint(
        &mut self,
        play: &Play,
        canvas: &mut Canvas<'_>,
        letters: &dyn Letters,
        scheme: Scheme,
        scale: f32,
        fraction: f32,
    ) -> Vec<Rect> {
        let look = look::look(scheme);
        let ink = Ink { look: &look, letters, scale };
        let frame = Frame::new(canvas, scale);
        let whole = Rect::new(0, 0, frame.width, frame.height);
        let Some(game) = play.game().filter(|_| play.screen() != Screen::Menu) else {
            self.forget();
            paint_menu(canvas, &ink, &frame, play);
            return vec![whole];
        };
        let playing = play.screen() == Screen::Playing;
        let fraction = if playing { fraction.clamp(0.0, 1.0) } else { 1.0 };
        let key = Key {
            width: frame.width,
            height: frame.height,
            scale: scale.to_bits(),
            scheme,
            drift: play.sky() / SKY_STEPS_PER_UNIT,
        };
        let strip = StripState::of(&frame, game);
        let fresh = self.cache.as_ref().is_none_or(|cache| cache.key != key);
        if fresh {
            let mut layer = vec![0; Canvas::bytes_of(&frame.area)];
            let mut over = Canvas::over(frame.area, &mut layer);
            over.fill(frame.area, look.ground);
            paint_sky(&mut over, &ink, &frame, key.drift as f32);
            self.cache = Some(Cache { key, layer });
        }
        let Some(cache) = &self.cache else { return vec![whole] };
        if fresh || !playing || !self.ready {
            copy_back(canvas, &cache.layer, &frame, frame.area);
            paint_strip(canvas, &ink, &frame, &strip);
            self.drawn = draw_moving(canvas, &ink, &mut self.sprites, &frame, play, game, fraction);
            if !playing {
                paint_card(canvas, &ink, &frame, play);
            }
            self.strip = Some(strip);
            self.ready = playing;
            return vec![whole];
        }
        let mut changed = Vec::new();
        for rect in std::mem::take(&mut self.drawn) {
            let seen = rect.shared(&frame.area);
            copy_back(canvas, &cache.layer, &frame, seen);
            changed.push(seen);
        }
        if self.strip.as_ref() != Some(&strip) {
            paint_strip(canvas, &ink, &frame, &strip);
            self.strip = Some(strip);
            changed.push(frame.strip);
        }
        self.drawn = draw_moving(canvas, &ink, &mut self.sprites, &frame, play, game, fraction);
        changed.extend(self.drawn.iter().copied());
        changed
    }
}

/// Puts the pixels of the layer in `rect` back on the canvas.
fn copy_back(canvas: &mut Canvas<'_>, layer: &[u8], frame: &Frame, rect: Rect) {
    if rect.is_empty() {
        return;
    }
    let mut picture = Vec::with_capacity(Canvas::bytes_of(&rect));
    for y in rect.y..rect.bottom() {
        let start = (((y - frame.area.y) * frame.area.w + rect.x) as usize) * 4;
        let row = &layer[start..start + rect.w as usize * 4];
        for pixel in row.as_chunks::<4>().0 {
            picture.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    canvas.picture(rect, &picture);
}

#[cfg(test)]
mod tests {
    use game_kit::keys::Key;
    use game_kit::random::Random;
    use window_frame::letters::Fixed;

    use super::*;
    use crate::game::Speed;
    use crate::records::{Effects, Records};
    use crate::world::Mode;

    const SIZE: (i32, i32) = (315, 468);

    fn new_play(records: Records) -> Play {
        Play::new(records, Random::seeded(7), (SIZE.0 as f32, SIZE.1 as f32))
    }

    /// A game started from the menu at stage 1.
    fn play_at_start() -> Play {
        let mut play = new_play(Records::default());
        play.key_down(Key::ENTER);
        play.key_up(Key::ENTER);
        play
    }

    /// A game at `stage` that the menu would not offer, with the card gone.
    fn play_at_stage(stage: u32) -> Play {
        let mut play = new_play(Records::default());
        play.show_for_test(Game::new(Speed::Normal, stage, Random::seeded(7)));
        for _ in 0..=crate::game::CARD_STEPS {
            play.tick();
        }
        assert_eq!(play.screen(), Screen::Playing);
        play
    }

    /// The picture a frame leaves, as the window's buffer holds it.
    struct Window {
        pixels: Vec<u8>,
        painter: Painter,
        letters: Fixed,
    }

    impl Window {
        fn new() -> Window {
            Window {
                pixels: vec![0; (SIZE.0 * SIZE.1) as usize * 4],
                painter: Painter::new(),
                letters: Fixed::new(),
            }
        }

        fn paint(&mut self, play: &Play, scheme: Scheme, fraction: f32) -> Vec<Rect> {
            let rect = Rect::new(0, 0, SIZE.0, SIZE.1);
            let mut canvas = Canvas::over(rect, &mut self.pixels);
            self.painter.paint(play, &mut canvas, &self.letters, scheme, 1.0, fraction)
        }

        fn at(&self, x: i32, y: i32) -> [u8; 3] {
            let start = ((y * SIZE.0 + x) * 4) as usize;
            [self.pixels[start + 2], self.pixels[start + 1], self.pixels[start]]
        }

        fn at_pixel(&self, point: (i32, i32)) -> [u8; 3] {
            self.at(point.0, point.1)
        }

        /// Writes the picture as a PPM file when `ZAPPERS_DUMP` names a
        /// folder, to look at.
        fn dump(&self, name: &str) {
            if let Ok(folder) = std::env::var("ZAPPERS_DUMP") {
                let mut file = format!("P6\n{} {}\n255\n", SIZE.0, SIZE.1).into_bytes();
                for pixel in self.pixels.as_chunks::<4>().0 {
                    file.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
                }
                std::fs::write(format!("{folder}/{name}.ppm"), file).unwrap();
            }
        }
    }

    fn rgb(color: Colour) -> [u8; 3] {
        [color.red, color.green, color.blue]
    }

    fn near(pixel: [u8; 3], expected: [u8; 3], by: i32) -> bool {
        pixel
            .iter()
            .zip(expected)
            .all(|(&one, other)| (i32::from(one) - i32::from(other)).abs() <= by)
    }

    fn field_point(play: &Play, x: f32, y: f32) -> (i32, i32) {
        let layout = Layout::new(play.window().0, play.window().1);
        let field = layout.field();
        (
            (field.x + x * layout.field_scale()).round() as i32,
            (field.y + y * layout.field_scale()).round() as i32,
        )
    }

    fn steer(play: &mut Play) {
        play.steer_for_test();
    }

    #[test]
    fn the_field_keeps_its_shape_and_is_centered_under_the_strip() {
        for (width, height) in [(468.0, 680.0), (900.0, 600.0), (315.0, 468.0), (1920.0, 1080.0)] {
            let layout = Layout::new(width, height);
            let field = layout.field();
            assert!((field.w / field.h - 420.0 / 560.0).abs() < 1e-4);
            assert!((field.x * 2.0 + field.w - width).abs() < 1e-3);
            let below = height - field.y - field.h;
            assert!((field.y - STRIP_HEIGHT - below).abs() < 1e-3);
            assert!(field.y - STRIP_HEIGHT >= FIELD_MARGIN - 1e-3);
            assert!(field.x >= -1e-3);
        }
    }

    #[test]
    fn the_window_opens_with_the_field_a_little_larger_than_its_own_size() {
        let layout = Layout::new(WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32);
        assert!((layout.field_scale() - 468.0 / 420.0).abs() < 1e-4);
    }

    #[test]
    fn at_its_smallest_the_field_is_three_quarters_size() {
        let layout = Layout::new(MIN_WIDTH as f32, MIN_HEIGHT as f32);
        assert!(layout.field_scale() >= 0.75 - 1e-3, "{}", layout.field_scale());
        assert!(layout.field_scale() <= 0.76);
    }

    #[test]
    fn a_window_x_is_found_across_the_field() {
        let layout = Layout::new(468.0, 680.0);
        assert!((layout.field_x(layout.field().x)).abs() < 1e-4);
        assert!((layout.field_x(layout.field().x + layout.field().w) - 420.0).abs() < 1e-3);
    }

    #[test]
    fn the_menu_is_centered_and_its_parts_do_not_overlap_at_any_size() {
        for (width, height) in [(468.0, 680.0), (315.0, 468.0)] {
            let layout = Layout::new(width, height);
            let menu = layout.menu();
            assert!((menu.play.x + menu.play.w + 4.0 - width / 2.0).abs() < 1e-3);
            assert!(menu.play.x + menu.play.w < menu.quit.x);
            assert!(menu.panel.y + menu.panel.h < menu.best.y);
            assert!(menu.best.y + menu.best.h < menu.play.y);
            assert!(menu.play.y + menu.play.h < menu.hint.y);
            assert!(menu.hint.y + menu.hint.h < height);
            assert!(menu.speed[0].x + menu.speed[0].w <= menu.speed[1].x + 1e-3);
            assert!(menu.speed[2].x + menu.speed[2].w <= menu.panel.x + menu.panel.w);
            assert!(menu.start_at.y < menu.speed[0].y && menu.speed[0].y < menu.effects[0].y);
            assert!(menu.panel.x >= 0.0 && menu.panel.x + menu.panel.w <= width);
        }
    }

    #[test]
    fn a_card_sits_in_the_middle_of_the_field_with_its_buttons_inside_it() {
        let layout = Layout::new(468.0, 680.0);
        for shape in [CardShape::Short, CardShape::Tall] {
            let card = layout.card(shape);
            assert!((card.card.middle() - 234.0).abs() < 1e-3);
            for button in [card.primary, card.secondary] {
                assert!(
                    button.x >= card.card.x && button.x + button.w <= card.card.x + card.card.w
                );
                assert!(button.y + button.h <= card.card.y + card.card.h);
            }
            assert!(card.primary.x + card.primary.w < card.secondary.x);
        }
        let tall = layout.card(CardShape::Tall);
        assert!(tall.lines[1].y + tall.lines[1].h <= tall.primary.y);
        assert!(layout.card(CardShape::Tall).card.h > layout.card(CardShape::Short).card.h);
        assert!(layout.card(CardShape::Short).card.h > layout.card(CardShape::Plain).card.h);
    }

    #[test]
    fn the_dark_field_is_a_gradient_with_the_strip_above_it() {
        let play = play_at_stage(1);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Dark, 1.0);
        screen.dump("dark-stage-1");
        let look = look::look(Scheme::Dark);
        assert_eq!(screen.at(3, 3), rgb(look.pane));
        let (_, top) = field_point(&play, 0.0, 0.0);
        let (_, bottom) = field_point(&play, 0.0, 558.0);
        let high = screen.at(2, top + 1);
        let low = screen.at(2, bottom);
        assert!(near(high, rgb(look.field_top), 3), "{high:?}");
        assert!(near(low, rgb(look.field_bottom), 6), "{low:?}");
        assert_eq!(screen.at(3, 39), rgb(look.border), "the strip ends in a line");
    }

    #[test]
    fn the_ship_has_its_own_look_in_each_scheme() {
        let play = play_at_stage(1);
        let (x, y) = field_point(&play, 210.0, 528.0);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::HighContrast, 1.0);
        screen.dump("hc-stage-1");
        assert_eq!(screen.at(x - 8, y + 5), [0xFF, 0xD1, 0x66], "yellow");
        assert_eq!(screen.at(x + 8, y + 5), [0xFF, 0xD1, 0x66]);
        screen.paint(&play, Scheme::Dark, 1.0);
        let dark = screen.at(x - 8, y + 5);
        assert!(dark[2] > dark[0] + 50, "a blue ship: {dark:?}");
        let glow = screen.at(x, y + 14);
        assert_ne!(glow, rgb(look::look(Scheme::Dark).field_bottom), "the engine glows");
        screen.paint(&play, Scheme::Light, 1.0);
        screen.dump("light-stage-1");
        let light = screen.at(x - 8, y + 5);
        assert!(light.iter().all(|&part| part < 0xA0), "a deep blue ship: {light:?}");
    }

    #[test]
    fn each_drone_has_its_color_in_each_scheme() {
        let k = 1.0;
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            let look = look::look(scheme);
            for kind in Kind::ALL {
                let sprite = Sprite::of(&look, Piece::Drone(kind, false), k);
                let base = look::drone_color(scheme, kind);
                // A point inside the body of every drone, left of its middle.
                let (x, y) = (sprite.ox - 5, sprite.oy + 1);
                let at = ((y * sprite.w + x) * 4) as usize;
                let pixel = &sprite.rgba[at..at + 4];
                assert_eq!(pixel[3], 255, "{kind:?} {scheme:?}");
                let limit = if scheme == Scheme::HighContrast { 0 } else { 90 };
                assert!(
                    near([pixel[0], pixel[1], pixel[2]], rgb(base), limit),
                    "{kind:?} {scheme:?}: {pixel:?} against {base:?}"
                );
            }
        }
    }

    #[test]
    fn a_prism_shows_its_frame_and_its_crack() {
        let look = look::look(Scheme::HighContrast);
        let whole = Sprite::of(&look, Piece::Drone(Kind::Prism, false), 2.0);
        let cracked = Sprite::of(&look, Piece::Drone(Kind::Prism, true), 2.0);
        assert_ne!(whole.rgba, cracked.rgba);
        let black = |sprite: &Sprite| {
            sprite.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] == 255 && p[0] == 0).count()
        };
        assert!(black(&cracked) > black(&whole));
        let (x, y) = (whole.ox + 16, whole.oy);
        let frame = &whole.rgba[((y * whole.w + x) * 4) as usize..][..3];
        assert_eq!(frame, [0, 0, 0], "the frame inside the edge is a black line");
    }

    #[test]
    fn the_ships_bolts_and_the_enemys_shots_differ_in_shape() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            let look = look::look(scheme);
            let letters = Fixed::new();
            let ink = Ink { look: &look, letters: &letters, scale: 1.0 };
            let area = Rect::new(0, 0, 40, 40);
            let mut bolt = vec![0; Canvas::bytes_of(&area)];
            let mut shot = vec![0; Canvas::bytes_of(&area)];
            draw_bolt(&mut Canvas::over(area, &mut bolt), &ink, (1.0, area), (20.0, 20.0));
            draw_shot(&mut Canvas::over(area, &mut shot), &ink, 1.0, (20.0, 20.0));
            let covers = |pixels: &[u8], x: i32, y: i32| pixels[((y * 40 + x) * 4 + 3) as usize];
            // The bolt is a thin bar, tall and 3 wide; the diamond is 8
            // wide at its middle and 12 tall.
            assert_eq!(covers(&bolt, 20, 15), 255, "{scheme:?} bar's top");
            assert!(covers(&bolt, 17, 20) == 0 || scheme == Scheme::Dark, "{scheme:?} bar's side");
            if scheme == Scheme::HighContrast {
                assert_eq!(covers(&bolt, 17, 20), 0);
                assert_eq!(covers(&shot, 17, 20), 255, "{scheme:?} diamond's side");
                assert_eq!(covers(&shot, 17, 15), 0, "the diamond narrows to its tip");
            }
            assert!(covers(&shot, 20, 20) > 0);
        }
        assert_ne!(look::look(Scheme::Dark).bolt, look::look(Scheme::Dark).shot);
    }

    #[test]
    fn a_capsule_is_a_pebble_with_its_icon_and_in_high_contrast_black_on_white() {
        let look = look::look(Scheme::HighContrast);
        let sprite = Sprite::of(&look, Piece::Capsule(Power::Twin), 2.0);
        let at = |x: i32, y: i32| &sprite.rgba[((y * sprite.w + x) * 4) as usize..][..4];
        assert_eq!(at(sprite.ox - 22, sprite.oy), [255, 255, 255, 255], "the pebble");
        assert_eq!(at(sprite.ox - 6, sprite.oy), [0, 0, 0, 255], "the icon's bar");
        let dark = look::look(Scheme::Dark);
        let colored = Sprite::of(&dark, Piece::Capsule(Power::Life), 2.0);
        let rim = &colored.rgba[((colored.oy * colored.w + colored.ox - 29) * 4) as usize..][..3];
        assert!(near(
            [rim[0], rim[1], rim[2]],
            rgb(look::power_color(Scheme::Dark, Power::Life)),
            40
        ));
    }

    #[test]
    fn a_boss_stage_shows_the_boss_and_its_strength_in_the_strip() {
        for (stage, name) in
            [(5, "The Lantern"), (10, "The Loom"), (15, "The Orrery"), (20, "The Zenith")]
        {
            let play = play_at_stage(stage);
            assert_eq!(play.game().unwrap().boss().unwrap().kind().name(), name);
            let mut screen = Window::new();
            screen.paint(&play, Scheme::Dark, 1.0);
            screen.dump(&format!("dark-boss-{stage}"));
            let look = look::look(Scheme::Dark);
            // The bar starts under the boss's name and is full.
            let left = (SIZE.0 - 118) / 2;
            assert_eq!(screen.at(left + 5, 30), rgb(look.strength), "{name}");
            assert_eq!(screen.at(left + 112, 30), rgb(look.strength), "{name}");
        }
    }

    #[test]
    fn a_lost_part_shortens_the_bar_and_the_notches_mark_the_parts() {
        let frame = Frame::new(
            &Canvas::over(
                Rect::new(0, 0, SIZE.0, SIZE.1),
                &mut vec![0; (SIZE.0 * SIZE.1) as usize * 4],
            ),
            1.0,
        );
        let mut game = Game::new(Speed::Normal, 15, Random::seeded(1));
        let whole = StripState::of(&frame, &game);
        let (name, filled, notches) = whole.boss.clone().unwrap();
        assert_eq!(name, "The Orrery");
        assert_eq!(filled, 118);
        assert_eq!(notches.len(), 3, "a notch where each of the first three parts ends");
        assert!(notches.windows(2).all(|pair| pair[0] < pair[1]));
        for _ in 0..crate::game::CARD_STEPS {
            game.step(&crate::game::Input::default());
        }
        assert_eq!(StripState::of(&frame, &game), whole);
    }

    #[test]
    fn a_warning_lights_its_part_and_a_ring_marks_it_in_high_contrast() {
        let mut play = play_at_stage(5);
        // Run until a pod's warning starts.
        let mut seen = false;
        for _ in 0..8_000 {
            play.tick();
            let boss = play.game().unwrap().boss().unwrap();
            if boss.parts().iter().any(|part| part.warning > 60) {
                seen = true;
                break;
            }
        }
        assert!(seen, "a part should have warned");
        let boss = play.game().unwrap().boss().unwrap().clone();
        let part = boss.parts().iter().find(|part| part.warning > 60).unwrap();
        let (x, y) = field_point(&play, part.place.x as f32 / 256.0, part.place.y as f32 / 256.0);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::HighContrast, 1.0);
        screen.dump("hc-warning");
        let radius = (part.half.w.max(part.half.h) as f32 / 256.0 * 0.7).clamp(22.0, 60.0) * 0.75;
        let ring = screen.at(x + radius.round() as i32, y);
        assert_eq!(ring, [255, 255, 255], "a white ring round the part about to fire");
        assert!(part.warning <= WARNING_STEPS);
    }

    #[test]
    fn the_menu_has_the_focus_ring_on_the_speed_row_and_a_bright_play_button() {
        let play = new_play(Records::default());
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Dark, 1.0);
        screen.dump("dark-menu");
        let look = look::look(Scheme::Dark);
        let places = Layout::new(SIZE.0 as f32, SIZE.1 as f32).menu();
        let speed = places.speed[0];
        assert_eq!(screen.at((speed.x - 4.0) as i32, (speed.y + 14.0) as i32), rgb(look.focus));
        assert_eq!(screen.at(3, 3), rgb(look.ground));
        let play_button = (places.play.x + 6.0, places.play.y + 4.0);
        let pixel = screen.at(play_button.0 as i32, play_button.1 as i32);
        assert!(near(pixel, rgb(look.primary[0]), 30), "{pixel:?}");
    }

    #[test]
    fn the_menu_names_the_game_and_its_stage_to_start_at() {
        let mut records = Records::default();
        records.note_stage(Speed::Normal, 12);
        let play = new_play(records);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Light, 1.0);
        screen.dump("light-menu");
        let mut other = Window::new();
        let fresh = new_play(Records::default());
        other.paint(&fresh, Scheme::Light, 1.0);
        assert_ne!(screen.pixels, other.pixels, "the best score and the stage differ");
    }

    fn cleared_or_over(mut play: Play) -> Play {
        for _ in 0..400_000 {
            if play.screen() != Screen::Playing && play.screen() != Screen::Card {
                return play;
            }
            steer(&mut play);
            play.tick();
        }
        panic!("the stage never ended");
    }

    #[test]
    fn a_card_dims_the_field_and_has_its_own_ground() {
        let mut play = play_at_stage(1);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Dark, 1.0);
        let (x, y) = field_point(&play, 10.0, 100.0);
        let before = screen.at(x, y);
        play.key_down(Key::P);
        screen.paint(&play, Scheme::Dark, 1.0);
        screen.dump("dark-paused");
        let after = screen.at(x, y);
        assert!(after.iter().zip(before).all(|(&a, b)| a <= b), "{before:?} to {after:?}");
        assert_ne!(after, before);
        let look = look::look(Scheme::Dark);
        let card = Layout::new(SIZE.0 as f32, SIZE.1 as f32).card(CardShape::Short).card;
        assert_eq!(
            screen.at((card.x + 6.0) as i32, (card.y + card.h / 2.0) as i32),
            rgb(look.ground)
        );
    }

    #[test]
    fn the_cards_button_with_the_keyboard_has_the_focus_ring() {
        let mut play = play_at_stage(1);
        play.key_down(Key::P);
        let look = look::look(Scheme::Dark);
        let places = Layout::new(SIZE.0 as f32, SIZE.1 as f32).card(CardShape::Short);
        let ring_left_of =
            |button: Area| ((button.x - 2.5).round() as i32, (button.y + button.h / 2.0) as i32);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Dark, 1.0);
        assert_eq!(screen.at_pixel(ring_left_of(places.primary)), rgb(look.focus));
        assert_ne!(screen.at_pixel(ring_left_of(places.secondary)), rgb(look.focus));
        play.key_down(Key::TAB);
        screen.paint(&play, Scheme::Dark, 1.0);
        assert_ne!(screen.at_pixel(ring_left_of(places.primary)), rgb(look.focus));
        assert_eq!(screen.at_pixel(ring_left_of(places.secondary)), rgb(look.focus));
    }

    /// The colors high contrast may use.
    const WHOLE: [[u8; 3]; 8] = [
        [0, 0, 0],
        [255, 255, 255],
        [0xFF, 0xD1, 0x66],
        [0x6F, 0xE7, 0xFF],
        [0x7C, 0xFF, 0x9B],
        [0xFF, 0x8C, 0x8C],
        [0x1A, 0x14, 0x00],
        [0x00, 0xE5, 0xFF],
    ];

    fn assert_whole(screen: &Window, what: &str) {
        for (index, pixel) in screen.pixels.as_chunks::<4>().0.iter().enumerate() {
            let color = [pixel[2], pixel[1], pixel[0]];
            assert_eq!(pixel[3], 255, "{what}: a pixel that lets the ground through at {index}");
            assert!(
                WHOLE.contains(&color),
                "{what}: {color:?} at {}, {}",
                index as i32 % SIZE.0,
                index as i32 / SIZE.0
            );
        }
    }

    #[test]
    fn high_contrast_uses_whole_colors_only_in_the_menu_in_play_and_on_every_card() {
        let mut screen = Window::new();
        let menu = new_play(Records::default());
        screen.paint(&menu, Scheme::HighContrast, 1.0);
        assert_whole(&screen, "the menu");

        let mut starting = play_at_start();
        screen.paint(&starting, Scheme::HighContrast, 1.0);
        assert_whole(&screen, "the stage's card");
        starting.key_down(Key::P);
        screen.paint(&starting, Scheme::HighContrast, 1.0);
        assert_whole(&screen, "the paused card");

        let mut seen = (false, false, false);
        for stage in [5, 10, 15, 20, 12] {
            let mut play = play_at_stage(stage);
            for step in 0..3_000 {
                steer(&mut play);
                play.tick();
                if step % 150 == 0 {
                    screen.paint(&play, Scheme::HighContrast, 0.5);
                    let game = play.game().unwrap();
                    seen = (
                        seen.0 || !game.world().capsules.is_empty(),
                        seen.1 || !play.shards().is_empty() || !game.world().drones.is_empty(),
                        seen.2 || game.world().ship.is_protected() || game.has_shield(),
                    );
                    assert_whole(&screen, &format!("stage {stage}"));
                }
                if play.screen() != Screen::Playing {
                    break;
                }
            }
        }
        assert!(seen.1, "the runs should have shown drones: {seen:?}");

        let cleared = cleared_or_over(play_at_start());
        screen.paint(&cleared, Scheme::HighContrast, 1.0);
        assert_whole(&screen, "the card that ends a stage");
        let mut over = Play::new(Records::default(), Random::seeded(3), (315.0, 468.0));
        over.show_for_test(Game::new(Speed::Fast, 16, Random::seeded(3)));
        for _ in 0..600_000 {
            if over.screen() == Screen::Over {
                break;
            }
            over.key_down(Key::RIGHT);
            over.tick();
        }
        assert_eq!(over.screen(), Screen::Over, "never beaten without steering");
        screen.paint(&over, Scheme::HighContrast, 1.0);
        screen.dump("hc-over");
        assert_whole(&screen, "the game over card");
    }

    #[test]
    fn the_rectangles_told_cover_every_change_and_the_picture_equals_a_full_draw() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            for stage in [1, 5, 10, 15, 20] {
                let mut play = play_at_stage(stage);
                let mut screen = Window::new();
                screen.paint(&play, scheme, 0.0);
                let mut most = 0;
                for step in 1..2_600 {
                    steer(&mut play);
                    play.tick();
                    if step % 163 != 0 {
                        continue;
                    }
                    let before = screen.pixels.clone();
                    let fraction = (step % 5) as f32 / 5.0;
                    let rects = screen.paint(&play, scheme, fraction);
                    let mut covered = vec![false; (SIZE.0 * SIZE.1) as usize];
                    for rect in &rects {
                        let rect = rect.shared(&Rect::new(0, 0, SIZE.0, SIZE.1));
                        for y in rect.y..rect.bottom() {
                            for x in rect.x..rect.right() {
                                covered[(y * SIZE.0 + x) as usize] = true;
                            }
                        }
                    }
                    for (index, (old, new)) in before
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(screen.pixels.as_chunks::<4>().0.iter())
                        .enumerate()
                    {
                        assert!(
                            old == new || covered[index],
                            "{scheme:?} stage {stage} step {step}: pixel {index} changed outside the rectangles"
                        );
                    }
                    most = most.max(covered.iter().filter(|&&yes| yes).count());
                    let mut fresh = Window::new();
                    fresh.paint(&play, scheme, fraction);
                    assert!(
                        fresh.pixels == screen.pixels,
                        "{scheme:?} stage {stage} step {step}: the frame differs from a full draw"
                    );
                    if play.screen() != Screen::Playing {
                        break;
                    }
                }
                let whole = (SIZE.0 * SIZE.1) as usize;
                assert!(most <= whole, "{scheme:?}");
            }
        }
    }

    #[test]
    fn the_stars_drift_down_with_full_effects_and_stand_still_with_calm() {
        let sky = |effects: Effects| {
            let mut records = Records::default();
            records.last.effects = effects;
            let mut play = new_play(records);
            play.key_down(Key::ENTER);
            for _ in 0..crate::game::CARD_STEPS + 600 {
                play.tick();
            }
            let mut screen = Window::new();
            screen.paint(&play, Scheme::Dark, 1.0);
            (play.sky(), screen)
        };
        let (full, drifted) = sky(Effects::Full);
        let (calm, still) = sky(Effects::Calm);
        assert!(full >= SKY_STEPS_PER_UNIT, "{full}");
        assert_eq!(calm, 0);
        let play = {
            let mut play = new_play(Records::default());
            play.key_down(Key::ENTER);
            play
        };
        let mut start = Window::new();
        start.paint(&play, Scheme::Dark, 1.0);
        assert_ne!(start.pixels, drifted.pixels);
        let mut calm_play = {
            let mut records = Records::default();
            records.last.effects = Effects::Calm;
            let mut play = new_play(records);
            play.key_down(Key::ENTER);
            play
        };
        let mut first = Window::new();
        first.paint(&calm_play, Scheme::Dark, 1.0);
        calm_play.tick();
        let (_, top) = field_point(&calm_play, 0.0, 0.0);
        let mut second = Window::new();
        second.paint(&calm_play, Scheme::Dark, 1.0);
        let row = (top * SIZE.0 * 4) as usize;
        let sky_rows = row..row + 100 * SIZE.0 as usize * 4;
        assert_eq!(first.pixels[sky_rows.clone()], second.pixels[sky_rows], "the stars hold still");
        assert_eq!(still.pixels.len(), drifted.pixels.len());
    }

    #[test]
    fn a_new_scheme_a_new_size_or_forgetting_draws_everything() {
        let play = play_at_stage(1);
        let mut screen = Window::new();
        let whole = vec![Rect::new(0, 0, SIZE.0, SIZE.1)];
        assert_eq!(screen.paint(&play, Scheme::Dark, 1.0), whole);
        assert_ne!(screen.paint(&play, Scheme::Dark, 1.0), whole);
        assert_eq!(screen.paint(&play, Scheme::Light, 1.0), whole);
        screen.painter.forget();
        assert_eq!(screen.paint(&play, Scheme::Light, 1.0), whole);
    }

    #[test]
    fn the_frame_is_the_same_at_any_scale_as_the_layout_says() {
        let play = play_at_stage(1);
        let letters = Fixed::new();
        let (width, height) = (630, 936);
        let mut pixels = vec![0; (width * height * 4) as usize];
        let mut canvas = Canvas::over(Rect::new(0, 0, width, height), &mut pixels);
        let mut painter = Painter::new();
        let rects = painter.paint(&play, &mut canvas, &letters, Scheme::Dark, 2.0, 1.0);
        assert_eq!(rects, [Rect::new(0, 0, width, height)]);
        let start = ((10 * width + 10) * 4) as usize;
        assert_eq!(&pixels[start..start + 3], &[0x38, 0x22, 0x15], "the strip's ground, as bgr");
    }

    #[test]
    fn a_drone_that_goes_down_bursts_into_shards_that_are_drawn_in_the_dark() {
        let mut play = play_at_stage(1);
        let mut screen = Window::new();
        for _ in 0..30_000 {
            steer(&mut play);
            play.tick();
            if let Some(shard) = play.shards().first().copied() {
                screen.paint(&play, Scheme::Dark, 1.0);
                let layout = Layout::new(SIZE.0 as f32, SIZE.1 as f32);
                let (x, y) =
                    field_point(&play, shard.x as f32 / UNIT as f32, shard.y as f32 / UNIT as f32);
                assert!(layout.field().contains(x as f32, y as f32));
                let pixel = screen.at(x, y);
                let brightness: i32 = pixel.iter().map(|&part| i32::from(part)).sum();
                assert!(brightness > 300, "a pale shard at {x}, {y}: {pixel:?}");
                let mut calm = Window::new();
                calm.paint(&play, Scheme::HighContrast, 1.0);
                assert!(
                    calm.at(x, y) == [0, 0, 0] || calm.at(x, y) != pixel,
                    "none in high contrast"
                );
                return;
            }
        }
        panic!("no drone went down");
    }

    #[test]
    fn drones_are_drawn_in_every_mode_they_fly_and_enter_from_above_the_strip() {
        let mut play = play_at_stage(12);
        let mut modes = std::collections::HashSet::new();
        let mut screen = Window::new();
        let mut strip_only = Window::new();
        strip_only.paint(&play, Scheme::Dark, 1.0);
        for step in 0..20_000 {
            steer(&mut play);
            play.tick();
            if step % 250 == 0 {
                for drone in &play.game().unwrap().world().drones {
                    modes.insert(match drone.mode {
                        Mode::Entering(_) => 0,
                        Mode::Formation => 1,
                        Mode::Diving(_) => 2,
                        Mode::Returning(_) => 3,
                    });
                }
                screen.paint(&play, Scheme::Dark, 0.5);
                // The score and the lives change, the stage's name does not.
                for row in 0..38 {
                    let from = ((row * SIZE.0 + 110) * 4) as usize;
                    let to = ((row * SIZE.0 + 205) * 4) as usize;
                    assert_eq!(
                        screen.pixels[from..to],
                        strip_only.pixels[from..to],
                        "step {step} row {row}: nothing is drawn over the strip"
                    );
                }
            }
            if play.screen() != Screen::Playing || modes.len() == 3 && step > 6_000 {
                break;
            }
        }
        assert!(modes.contains(&0) && modes.contains(&1) && modes.contains(&2), "{modes:?}");
    }
}
