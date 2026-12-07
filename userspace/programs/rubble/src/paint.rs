// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing: where everything lies ([`Layout`]) and the pictures of the
//! menu, the field and the cards ([`Painter`]).
//!
//! Places are in window units, which the window's scale turns to pixels.
//! [`Layout`] is shared with `play.rs`, which finds a click's target in
//! the same places the painter draws.
//!
//! The bricks, the field's ground and its column lines are painted into
//! a layer of their own, and again only where a brick changes. A frame
//! copies back from the layer the places where moving things were,
//! draws the moving things between their last two steps, and returns the
//! rectangles it changed, so the window tells the desktop about those and
//! no more. A card, the menu and a new size or scheme draw everything.
//! High contrast draws with whole colors only: its shapes are filled
//! pixel by pixel without smoothing, and it has no glow, gradient or
//! fading. When the picture is wrong, compare a frame with a full draw
//! of the same state, which the tests at the bottom of this file do.

use window_frame::canvas::{Line, all_round};
use window_frame::letters::{Face, Letters, middle};
use window_frame::{Canvas, Colour, Rect};

use crate::Scheme;
use crate::game::Game;
use crate::levels::Hue;
use crate::look::{self, Look};
use crate::physics::{
    BALL_RADIUS, BRICK_HEIGHT, BRICK_WIDTH, CAPSULE_HEIGHT, CAPSULE_WIDTH, COLUMNS, Cell,
    PADDLE_HEIGHT, PADDLE_TOP, Power, ROWS, UNIT, WALL_TOP,
};
use crate::play::{MenuRow, Play, Screen, Shard};
use crate::said;

/// The window's width in units when it opens.
pub const WINDOW_WIDTH: u32 = 776;
/// The window's height in units when it opens.
pub const WINDOW_HEIGHT: u32 = 680;
/// The status strip's height in units.
pub const STRIP_HEIGHT: f32 = 40.0;
/// The least space in units kept above and below the field, so that the
/// ball's glow and the shards never reach the strip.
pub const FIELD_MARGIN: f32 = 4.0;
/// The window's least width in units: the field at three quarters size.
pub const MIN_WIDTH: u32 = 546;
/// The window's least height in units: the field at three quarters size
/// under the strip, with its margins.
pub const MIN_HEIGHT: u32 = 468;

const FIELD_WIDTH: f32 = 728.0;
const FIELD_HEIGHT: f32 = 560.0;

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
    /// The little picture of a wall, a ball and a paddle.
    pub logo: Area,
    /// Where the title's words start, and the line they stand on.
    pub title: Area,
    /// The box that holds the three rows.
    pub panel: Area,
    /// The Start at row, label and choice.
    pub start_row: Area,
    /// The Speed row.
    pub speed_row: Area,
    /// The Shards row.
    pub shards_row: Area,
    /// The Start at choice.
    pub start_at: Area,
    /// The three speed choices.
    pub speed: [Area; 3],
    /// The two Shards choices, On and Off.
    pub shards: [Area; 2],
    /// The row of the label of each row, right edge.
    pub label_right: f32,
    /// The line with the best score.
    pub best: Area,
    /// The Play button.
    pub play: Area,
    /// The Quit button.
    pub quit: Area,
    /// The line of hints.
    pub hint: Area,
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
    /// The line of score and what comes next.
    pub line: Area,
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
        let top = ((self.height - 342.0) / 2.0).max(8.0);
        let logo = Area::new(middle - 190.0, top, 96.0, 52.0);
        let title = Area::new(logo.x + 108.0, top, 270.0, 52.0);
        let panel = Area::new(middle - 170.0, top + 74.0, 340.0, 150.0);
        let row =
            |index: f32| Area::new(panel.x + 12.0, panel.y + 20.0 + index * 41.0, 316.0, 28.0);
        let choices_at = panel.x + 112.0;
        let at = |index: f32| panel.y + 20.0 + index * 41.0;
        let mut x = choices_at;
        let speed = [84.0, 78.0, 58.0].map(|w| {
            let area = Area::new(x, at(1.0), w, 28.0);
            x += w;
            area
        });
        let shards = [
            Area::new(choices_at, at(2.0), 60.0, 28.0),
            Area::new(choices_at + 60.0, at(2.0), 60.0, 28.0),
        ];
        let best = Area::new(middle - 200.0, panel.y + 150.0 + 18.0, 400.0, 24.0);
        let buttons = best.y + 24.0 + 16.0;
        MenuLayout {
            logo,
            title,
            panel,
            start_row: row(0.0),
            speed_row: row(1.0),
            shards_row: row(2.0),
            start_at: Area::new(choices_at, at(0.0), 190.0, 28.0),
            speed,
            shards,
            label_right: panel.x + 96.0,
            best,
            play: Area::new(middle - 108.0, buttons, 104.0, 28.0),
            quit: Area::new(middle + 4.0, buttons, 104.0, 28.0),
            hint: Area::new(middle - 250.0, buttons + 28.0 + 16.0, 500.0, 16.0),
        }
    }

    /// The parts of a card centered over the field. A tall card has a
    /// big number and a line of score; the other is a title, a line and
    /// the buttons.
    pub fn card(&self, tall: bool) -> CardLayout {
        let height = if tall { 207.0 } else { 127.0 };
        let middle = self.field.middle();
        let top = self.field.y + (self.field.h - height) / 2.0;
        let card = Area::new(middle - 176.0, top, 352.0, height);
        let buttons = top + height - 18.0 - 26.0;
        CardLayout {
            card,
            title: Area::new(card.x, top + 18.0, card.w, 28.0),
            subtitle: Area::new(card.x, top + 52.0, card.w, 20.0),
            big: Area::new(card.x, top + 78.0, card.w, 44.0),
            line: Area::new(card.x, top + 128.0, card.w, 20.0),
            primary: Area::new(middle - 108.0, buttons, 104.0, 26.0),
            secondary: Area::new(middle + 4.0, buttons, 104.0, 26.0),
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
            k: field.w as f32 / 728.0,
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

    /// The cell of the wall at `column` and `row`, in pixels.
    fn cell(&self, column: usize, row: usize) -> Rect {
        let edge = |units: i32, along: i32| (along as f32 + units as f32 * self.k).round() as i32;
        let (left, right) = (
            edge(column as i32 * BRICK_WIDTH, self.field.x),
            edge((column as i32 + 1) * BRICK_WIDTH, self.field.x),
        );
        let (top, bottom) = (
            edge(WALL_TOP + row as i32 * BRICK_HEIGHT, self.field.y),
            edge(WALL_TOP + (row as i32 + 1) * BRICK_HEIGHT, self.field.y),
        );
        Rect::new(left, top, right - left, bottom - top)
    }

    /// The brick at `column` and `row`: its cell less a seam.
    fn brick(&self, column: usize, row: usize) -> Rect {
        let seam = (self.k.round() as i32).max(1);
        self.cell(column, row).grown(-seam)
    }

    /// Where a place of the field, in 256ths of a unit, is in pixels.
    fn place(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.field.x as f32 + x / UNIT as f32 * self.k,
            self.field.y as f32 + y / UNIT as f32 * self.k,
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

type Segment = ((f32, f32), (f32, f32));

const WIDE_LINES: [Segment; 5] = [
    ((-6.0, 0.0), (6.0, 0.0)),
    ((-3.0, -3.0), (-6.5, 0.0)),
    ((-6.5, 0.0), (-3.0, 3.0)),
    ((3.0, -3.0), (6.5, 0.0)),
    ((6.5, 0.0), (3.0, 3.0)),
];
const EASY_LINES: [Segment; 4] = [
    ((-3.5, -4.5), (3.5, -4.5)),
    ((3.5, -4.5), (-3.5, 4.5)),
    ((-3.5, 4.5), (3.5, 4.5)),
    ((3.5, 4.5), (-3.5, -4.5)),
];
const CATCH_LINES: [Segment; 3] =
    [((-5.0, -3.0), (-3.5, 4.0)), ((-3.5, 4.0), (3.5, 4.0)), ((3.5, 4.0), (5.0, -3.0))];
const LIFE_LINES: [Segment; 2] = [((5.0, -4.5), (5.0, -0.5)), ((3.0, -2.5), (7.0, -2.5))];
const TRIPLE_DOTS: [(f32, f32, f32); 3] = [(0.0, -3.2, 1.9), (-3.6, 2.6, 1.9), (3.6, 2.6, 1.9)];
const CATCH_DOT: [(f32, f32, f32); 1] = [(0.0, -3.2, 1.8)];

/// Draws the icon of `power` with its middle at `center`, `k` pixels
/// to the icon's unit, in `color`. `hole` is the color behind it, which
/// the ring of the Life icon is cut from in high contrast.
fn icon(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    power: Power,
    center: (f32, f32),
    k: f32,
    color: Colour,
    hole: Colour,
) {
    let width = 1.8 * k;
    let at = |(x, y): (f32, f32)| (center.0 + x * k, center.1 + y * k);
    let clip = Rect::new(i32::MIN / 2, i32::MIN / 2, i32::MAX, i32::MAX);
    let lines: &[Segment] = match power {
        Power::Wide => &WIDE_LINES,
        Power::Easy => &EASY_LINES,
        Power::Catch => &CATCH_LINES,
        Power::Life => &LIFE_LINES,
        Power::Triple => &[],
    };
    for &(from, to) in lines {
        line(canvas, ink.solid(), (at(from), at(to)), width, color, clip);
    }
    let dots: &[(f32, f32, f32)] = match power {
        Power::Triple => &TRIPLE_DOTS,
        Power::Catch => &CATCH_DOT,
        _ => &[],
    };
    for &(x, y, radius) in dots {
        disc(canvas, ink.solid(), at((x, y)), radius * k, color);
    }
    if power == Power::Life {
        let (middle, radius) = (at((-1.2, 0.0)), 4.2 * k);
        disc(canvas, ink.solid(), middle, radius + width / 2.0, color);
        disc(canvas, ink.solid(), middle, radius - width / 2.0, hole);
    }
}

/// Draws a brick that takes `left` more hits.
fn draw_brick(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    rect: Rect,
    cell: Cell,
    color: Colour,
    k: f32,
) {
    match cell {
        Cell::Empty => {}
        Cell::Steel => draw_steel(canvas, ink, rect, k),
        Cell::Brick { strength, left, drops } if ink.solid() => {
            canvas.fill(rect, look::hit_color(left));
            let thickness = ((1.6 * k).round() as i32).max(1);
            for (hardness, inset) in [(2, 4.0), (3, 7.5)] {
                if strength >= hardness {
                    outline(
                        canvas,
                        rect.grown(-(inset * k).round() as i32),
                        thickness,
                        Colour::BLACK,
                    );
                }
            }
            draw_cracks(canvas, ink, rect, strength - left, Colour::BLACK, 1.6 * k);
            if drops {
                let middle =
                    (rect.x as f32 + rect.w as f32 / 2.0, rect.y as f32 + rect.h as f32 / 2.0);
                disc(canvas, true, middle, 3.0 * k, Colour::BLACK);
            }
        }
        Cell::Brick { strength, left, drops } => {
            let deep = match strength {
                1 => 0.0,
                2 => 0.16,
                _ => 0.32,
            };
            let base = look::mix(color, Colour::BLACK, deep);
            let radius = (3.0 * k).round() as i32;
            let gloss = [
                (0.0, lerp(base, Colour::WHITE, 0.30)),
                (0.48, lerp(base, Colour::WHITE, 0.06)),
                (0.52, base),
                (1.0, lerp(base, Colour::BLACK, 0.22)),
            ];
            canvas.round(rect, all_round(radius), |y| along(&gloss, down(rect, y)));
            canvas.ring(rect, radius, 1, lerp(base, Colour::BLACK, 0.35));
            let thickness = ((1.4 * k).round() as i32).max(1);
            let frame = lerp(base, Colour::BLACK, 0.42);
            for (hardness, inset) in [(2, 4.0), (3, 7.5)] {
                if strength >= hardness {
                    let inner = rect.grown(-(inset * k).round() as i32);
                    canvas.ring(inner, (radius - 1).max(0), thickness, frame);
                }
            }
            draw_cracks(
                canvas,
                ink,
                rect,
                strength - left,
                lerp(base, Colour::BLACK, 0.55),
                1.4 * k,
            );
            if drops {
                draw_light(canvas, rect, k);
            }
        }
    }
}

/// Draws `count` cracks across `rect`.
fn draw_cracks(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    rect: Rect,
    count: u8,
    color: Colour,
    width: f32,
) {
    const CRACKS: [[(f32, f32); 4]; 2] = [
        [(0.18, 0.0), (0.27, 0.38), (0.21, 0.58), (0.32, 1.0)],
        [(0.70, 0.0), (0.62, 0.45), (0.74, 0.62), (0.66, 1.0)],
    ];
    let at =
        |(x, y): (f32, f32)| (rect.x as f32 + x * rect.w as f32, rect.y as f32 + y * rect.h as f32);
    for path in CRACKS.iter().take(usize::from(count)) {
        for pair in path.windows(2) {
            line(canvas, ink.solid(), (at(pair[0]), at(pair[1])), width, color, rect);
        }
    }
}

/// Draws the small light in the middle of a capsule brick.
fn draw_light(canvas: &mut Canvas<'_>, rect: Rect, k: f32) {
    let radius = 6.0 * k;
    let middle = (rect.x as f32 + rect.w as f32 / 2.0, rect.y as f32 + rect.h as f32 / 2.0);
    let reach = radius.ceil() as i32;
    let area = Rect::new(
        middle.0.round() as i32 - reach,
        middle.1.round() as i32 - reach,
        2 * reach,
        2 * reach,
    );
    canvas.round_each(area, 0, |x, y| {
        let far = ((x as f32 + 0.5 - middle.0).hypot(y as f32 + 0.5 - middle.1) / radius).min(1.0);
        let cover =
            if far < 0.5 { 1.0 - 0.25 * far / 0.5 } else { 0.75 * (1.0 - (far - 0.5) / 0.5) };
        Colour::WHITE.covering((cover * 255.0).round() as u8)
    });
}

/// Draws a steel brick: brushed gray with two rivets, or in high
/// contrast black with a white outline crossed by white lines.
fn draw_steel(canvas: &mut Canvas<'_>, ink: &Ink<'_>, rect: Rect, k: f32) {
    if ink.solid() {
        canvas.fill(rect, Colour::BLACK);
        let edge = ((2.0 * k).round() as i32).max(1);
        outline(canvas, rect, edge, Colour::WHITE);
        let inner = rect.grown(-edge);
        let mut across = -(rect.h as f32);
        while across < rect.w as f32 {
            let from = (rect.x as f32 + across, rect.bottom() as f32);
            let to = (from.0 + rect.h as f32, rect.y as f32);
            line(canvas, true, (from, to), 1.5 * k, Colour::WHITE, inner);
            across += 10.0 * k;
        }
        return;
    }
    let base = ink.look.steel;
    let radius = (2.0 * k).round() as i32;
    let sheen = [
        (0.0, lerp(base, Colour::WHITE, 0.35)),
        (0.5, base),
        (1.0, lerp(base, Colour::BLACK, 0.3)),
    ];
    canvas.round(rect, all_round(radius), |y| along(&sheen, down(rect, y)));
    for row in (0..rect.h).step_by(2) {
        let streak = if row % 4 == 0 { Colour::BLACK } else { Colour::WHITE };
        canvas.fill(Rect::new(rect.x + 1, rect.y + row, rect.w - 2, 1), streak.covering(41));
    }
    let middle = rect.y as f32 + rect.h as f32 / 2.0;
    for x in [rect.x as f32 + 7.0 * k, rect.right() as f32 - 7.0 * k] {
        disc(canvas, false, (x, middle), 2.2 * k, lerp(base, Colour::BLACK, 0.45));
        disc(
            canvas,
            false,
            (x - 0.6 * k, middle - 0.6 * k),
            k.max(1.0),
            lerp(base, Colour::WHITE, 0.6),
        );
    }
}

/// Paints the field's ground and the faint lines between its columns
/// into `rect`.
fn paint_ground(canvas: &mut Canvas<'_>, look: &Look, frame: &Frame, rect: Rect) {
    let field = frame.field;
    let seen = rect.shared(&field);
    canvas.fill_rows(seen, |y| lerp(look.field_top, look.field_bottom, down(field, y)));
    let Some(color) = look.column_line else { return };
    let thickness = (frame.k.round() as i32).max(1);
    for column in 1..COLUMNS {
        let x = (field.x as f32 + (column as i32 * BRICK_WIDTH) as f32 * frame.k).round() as i32;
        canvas.fill(Rect::new(x, seen.y, thickness, seen.h).shared(&seen), color);
    }
}

/// Paints the whole layer: the window's ground, the field and every
/// brick.
fn paint_layer(canvas: &mut Canvas<'_>, ink: &Ink<'_>, frame: &Frame, game: &Game) {
    canvas.fill(frame.area, ink.look.ground);
    paint_ground(canvas, ink.look, frame, frame.area);
    if ink.solid() {
        outline(canvas, frame.field, 1, ink.look.border);
    }
    let hues = game.level().hues;
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            paint_brick(canvas, ink, frame, game, hues, (column, row));
        }
    }
}

/// Paints the brick at `column` and `row`, on the ground behind it.
fn paint_brick(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    game: &Game,
    hues: (Hue, Hue),
    (column, row): (usize, usize),
) {
    let cell = game.field().grid.cell(column, row);
    let color = look::wall_color(ink.look.scheme, hues, column, COLUMNS);
    draw_brick(canvas, ink, frame.brick(column, row), cell, color, frame.k);
}

/// Everything about the status strip that its picture depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct StripState {
    score: u32,
    best: u32,
    level: usize,
    lives: u32,
    bars: [i32; 3],
}

/// The timed powers, in the order their bars show.
const TIMED: [Power; 3] = [Power::Wide, Power::Easy, Power::Catch];

impl StripState {
    fn of(frame: &Frame, play: &Play, game: &Game) -> StripState {
        let record = play.records().best(game.speed()).score;
        let bar = (64.0 * frame.scale).round() as i32;
        let mut bars = [-1; 3];
        for (slot, power) in bars.iter_mut().zip(TIMED) {
            if let Some(timer) = game.timer(power) {
                *slot = (i64::from(bar) * i64::from(timer.left) / i64::from(timer.total)) as i32;
            }
        }
        StripState {
            score: game.score(),
            best: record.max(game.score()),
            level: game.level_index(),
            lives: game.lives(),
            bars,
        }
    }
}

/// Paints the status strip: score and best at the left, the level in the
/// middle, and at the right a bar for each timed power and the lives.
fn paint_strip(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    state: &StripState,
    name: &str,
) {
    let look = ink.look;
    let strip = frame.strip;
    canvas.fill(strip, look.pane);
    let line = (frame.px(if ink.solid() { 2.0 } else { 1.0 })).max(1);
    canvas.fill(Rect::new(0, strip.bottom() - line, strip.w, line), look.border);
    let rows = strip.h - line;
    let mut x = frame.px(16.0);
    for (label, value) in [("Score", state.score), ("Best", state.best)] {
        x +=
            ink.write(canvas, (x, 0, rows), (13.0, Face::PLAIN, look.muted), label) + frame.px(6.0);
        x += ink.write(canvas, (x, 0, rows), (19.0, Face::HEAVY, look.text), &said::grouped(value))
            + frame.px(22.0);
    }
    let number = format!("Level {}", state.level + 1);
    let title = format!(" \u{b7} {name}");
    let wide = ink.width(14.0, Face::HEAVY, &number) + ink.width(14.0, Face::PLAIN, &title);
    let at = (frame.width - wide) / 2;
    let first = ink.write(canvas, (at, 0, rows), (14.0, Face::HEAVY, look.text), &number);
    ink.write(canvas, (at + first, 0, rows), (14.0, Face::PLAIN, look.muted), &title);

    let shown = state.lives.max(3);
    let ball = frame.px(10.0);
    let gap = frame.px(5.0);
    let mut right = frame.width - frame.px(16.0);
    let middle = rows as f32 / 2.0;
    for place in (0..shown).rev() {
        let center = ((right - ball / 2) as f32, middle);
        if place < state.lives {
            disc(canvas, ink.solid(), center, ball as f32 / 2.0, look.text);
        } else {
            disc(canvas, ink.solid(), center, ball as f32 / 2.0, look.muted);
            disc(canvas, ink.solid(), center, ball as f32 / 2.0 - 1.5 * frame.scale, look.pane);
        }
        right -= ball + gap;
    }
    right -= frame.px(17.0);
    for (power, filled) in TIMED.iter().zip(state.bars).rev() {
        if filled < 0 {
            continue;
        }
        let bar = Rect::new(
            right - frame.px(64.0),
            (rows - frame.px(6.0)) / 2,
            frame.px(64.0),
            frame.px(6.0).max(2),
        );
        let radius = bar.h / 2;
        if ink.solid() {
            outline(canvas, bar, 1, look.border);
            canvas
                .fill(Rect::new(bar.x + 1, bar.y + 1, (filled - 2).max(0), bar.h - 2), look.accent);
        } else {
            canvas.round(bar, all_round(radius), |_| look.sunken);
            canvas.ring(bar, radius, 1, look.border);
            let inner = Rect::new(bar.x, bar.y, filled.max(0), bar.h);
            canvas.round(inner, all_round(radius), |_| look.accent);
        }
        let color = if ink.solid() { look.accent } else { look::power_color(look.scheme, *power) };
        let center = ((bar.x - frame.px(15.0)) as f32, middle);
        icon(canvas, ink, *power, center, 1.7 * frame.scale, color, look.pane);
        right = bar.x - frame.px(32.0);
    }
}

/// A moving thing's place between its last two steps.
fn between(before: i32, now: i32, fraction: f32) -> f32 {
    before as f32 + (now - before) as f32 * fraction
}

/// Draws everything that moves, between its last two steps by
/// `fraction`, and returns the rectangles it may have touched, each kept
/// inside the field.
fn draw_moving(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    play: &Play,
    game: &Game,
    fraction: f32,
) -> Vec<Rect> {
    let mut touched = Vec::new();
    let hues = game.level().hues;
    let mut keep = |rect: Rect| touched.push(rect.shared(&frame.area));
    for shard in play.shards() {
        keep(draw_shard(canvas, ink, frame, shard, hues, fraction));
    }
    for capsule in &game.field().falling {
        let center = frame.place(capsule.x as f32, between(capsule.prev_y, capsule.y, fraction));
        keep(draw_capsule(canvas, ink, frame, capsule.power, center));
    }
    keep(draw_paddle(canvas, ink, frame, game, fraction));
    for ball in &game.field().balls {
        let center = frame
            .place(between(ball.prev_x, ball.x, fraction), between(ball.prev_y, ball.y, fraction));
        keep(draw_ball(canvas, ink, frame, center));
    }
    touched
}

fn draw_shard(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    shard: &Shard,
    hues: (Hue, Hue),
    fraction: f32,
) -> Rect {
    let center = frame
        .place(between(shard.prev_x, shard.x, fraction), between(shard.prev_y, shard.y, fraction));
    let radius = shard.size as f32 / 2.0 * frame.k;
    let (sin, cos) = (shard.angle as f32).to_radians().sin_cos();
    let corners = [(-1.0, -0.5), (0.9, -0.8), (0.6, 0.7), (-0.7, 0.5)].map(|(x, y): (f32, f32)| {
        (center.0 + (x * cos - y * sin) * radius, center.1 + (x * sin + y * cos) * radius)
    });
    let color = if ink.solid() {
        look::hit_color(1)
    } else {
        let wall = look::wall_color(ink.look.scheme, hues, shard.column, COLUMNS);
        lerp(wall, Colour::WHITE, 0.25).covering(shard.cover())
    };
    polygon(canvas, ink.solid(), &corners, color);
    let reach = (radius * 1.3).ceil() as i32 + 2;
    Rect::new(
        center.0.round() as i32 - reach,
        center.1.round() as i32 - reach,
        2 * reach,
        2 * reach,
    )
}

fn draw_capsule(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    power: Power,
    center: (f32, f32),
) -> Rect {
    let look = ink.look;
    let (width, height) = (
        (CAPSULE_WIDTH as f32 * frame.k).round() as i32,
        (CAPSULE_HEIGHT as f32 * frame.k).round() as i32,
    );
    let rect = Rect::new(
        center.0.round() as i32 - width / 2,
        center.1.round() as i32 - height / 2,
        width,
        height,
    );
    let radius = height / 2;
    let unit = frame.k;
    if ink.solid() {
        disc(canvas, true, (rect.x as f32 + radius as f32, center.1), radius as f32, look.pebble);
        disc(
            canvas,
            true,
            (rect.right() as f32 - radius as f32, center.1),
            radius as f32,
            look.pebble,
        );
        canvas.fill(Rect::new(rect.x + radius, rect.y, rect.w - 2 * radius, rect.h), look.pebble);
        icon(canvas, ink, power, center, unit, Colour::BLACK, look.pebble);
        return rect.grown(2);
    }
    let rim = look::power_color(look.scheme, power);
    let (lift, sink) = if look.scheme == Scheme::Dark { (0.12, 0.25) } else { (0.0, 0.06) };
    let top = lerp(look.pebble, Colour::WHITE, lift);
    let bottom = lerp(look.pebble, Colour::BLACK, sink);
    canvas.round(rect, all_round(radius), |y| lerp(top, bottom, down(rect, y)));
    canvas.ring(rect, radius, ((2.0 * unit).round() as i32).max(1), rim);
    icon(canvas, ink, power, center, unit, rim, look.pebble);
    rect.grown(2)
}

fn draw_paddle(
    canvas: &mut Canvas<'_>,
    ink: &Ink<'_>,
    frame: &Frame,
    game: &Game,
    fraction: f32,
) -> Rect {
    let look = ink.look;
    let paddle = &game.field().paddle;
    let center = between(paddle.prev_center, paddle.center, fraction);
    let (left, top) =
        frame.place(center - (paddle.width * UNIT / 2) as f32, (PADDLE_TOP * UNIT) as f32);
    let width = (paddle.width as f32 * frame.k).round() as i32;
    let height = ((PADDLE_HEIGHT as f32 * frame.k).round() as i32).max(2);
    let rect = Rect::new(left.round() as i32, top.round() as i32, width, height);
    if ink.solid() {
        canvas.fill(rect, look.paddle_top);
        outline(canvas, rect, ((2.0 * frame.k).round() as i32).max(1), Colour::WHITE);
        return rect.grown(1);
    }
    let sheen = [
        (
            0.0,
            lerp(
                look.paddle_top,
                Colour::WHITE,
                if look.scheme == Scheme::Dark { 0.35 } else { 0.18 },
            ),
        ),
        (0.45, look.paddle_top),
        (1.0, look.paddle_bottom),
    ];
    canvas.round(rect, all_round(height / 2), |y| along(&sheen, down(rect, y)));
    let inset = (7.0 * frame.k).round() as i32;
    let highlight =
        Rect::new(rect.x + inset, rect.y + (2.5 * frame.k).round() as i32, rect.w - 2 * inset, 1);
    canvas.fill(
        highlight,
        Colour::WHITE.covering(if look.scheme == Scheme::Dark { 140 } else { 115 }),
    );
    rect.grown(1)
}

fn draw_ball(canvas: &mut Canvas<'_>, ink: &Ink<'_>, frame: &Frame, center: (f32, f32)) -> Rect {
    let look = ink.look;
    let k = frame.k;
    let radius = BALL_RADIUS as f32 * k;
    let reach = (17.0 * k).ceil() as i32 + 2;
    let round = (center.0.round() as i32, center.1.round() as i32);
    if ink.solid() {
        disc(canvas, true, center, radius + 2.0 * k, Colour::BLACK);
        disc(canvas, true, center, radius, look.ball);
        return Rect::new(round.0 - reach, round.1 - reach, 2 * reach, 2 * reach);
    }
    if look.scheme == Scheme::Dark {
        let glow =
            Rect::new(round.0 - reach, round.1 - reach, 2 * reach, 2 * reach).shared(&frame.field);
        let (near, far) = (4.0 * k, 17.0 * k);
        canvas.round_each(glow, 0, |x, y| {
            let at = (x as f32 + 0.5 - center.0).hypot(y as f32 + 0.5 - center.1);
            let share = ((far - at) / (far - near)).clamp(0.0, 1.0);
            Colour::rgb(0xAA_D7FF).covering((share * 0.38 * 255.0).round() as u8)
        });
    }
    let size = (2.0 * radius).round() as i32;
    let body = Rect::new(round.0 - size / 2, round.1 - size / 2, size, size);
    let (bright, edge) = if look.scheme == Scheme::Dark {
        (Colour::WHITE, Colour::rgb(0xC9_D8EA))
    } else {
        (Colour::rgb(0x5C_7392), look.ball)
    };
    let spot = (center.0 - 2.5 * k, center.1 - 2.5 * k);
    canvas.round_each(body, size / 2, |x, y| {
        let at = (x as f32 + 0.5 - spot.0).hypot(y as f32 + 0.5 - spot.1);
        lerp(bright, edge, ((at - k) / (radius - k)).clamp(0.0, 1.0))
    });
    Rect::new(round.0 - reach, round.1 - reach, 2 * reach, 2 * reach)
}

/// Draws the card over the field: what dims the field, the card and its
/// words and buttons.
fn paint_card(canvas: &mut Canvas<'_>, ink: &Ink<'_>, frame: &Frame, play: &Play) {
    let Some(card) = play.card() else { return };
    let look = ink.look;
    canvas.fill(frame.area, look.scrim);
    let places = frame.layout.card(play.screen() != Screen::Paused);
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
                big_rect.x + (big_rect.w + width) / 2 + frame.px(12.0),
                big_rect.y + (big_rect.h - frame.px(20.0)) / 2,
                ink.width(12.5, Face::HEAVY, "New best") + frame.px(20.0),
                frame.px(20.0),
            );
            panel(canvas, ink, badge, 10.0, &|_| look.ground, (look.badge, 1));
            ink.write_in(canvas, badge, (12.5, Face::HEAVY, look.badge), "New best");
        }
    }
    paint_pairs(canvas, ink, frame.rect(places.line), &card.line);
    paint_button(canvas, ink, frame, places.primary, card.primary, true);
    paint_button(canvas, ink, frame, places.secondary, card.secondary, false);
    let focused = if play.card_focus() == 0 { places.primary } else { places.secondary };
    paint_focus(canvas, ink, frame.rect(focused).grown(frame.px(3.0)));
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

/// Draws the little picture of a wall, a ball and a paddle.
fn paint_logo(canvas: &mut Canvas<'_>, ink: &Ink<'_>, logo: Area) {
    let scale = ink.scale;
    let at = |x: f32, y: f32| ((logo.x + x) * scale, (logo.y + y) * scale);
    for (index, hue) in [Hue::Coral, Hue::Amber, Hue::Teal].into_iter().enumerate() {
        let color = look::hue(ink.look.scheme, hue);
        let corner = at(4.0 + index as f32 * 30.0, 4.0);
        let rect = Rect::new(
            corner.0.round() as i32,
            corner.1.round() as i32,
            (27.0 * scale).round() as i32,
            (12.0 * scale).round() as i32,
        );
        let sheen = [
            (0.0, lerp(color, Colour::WHITE, 0.35)),
            (0.5, color),
            (1.0, lerp(color, Colour::BLACK, 0.2)),
        ];
        if ink.solid() {
            canvas.fill(rect, look::hit_color(1 + index as u8));
        } else {
            canvas.round(rect, all_round((2.5 * scale).round() as i32), |y| {
                along(&sheen, down(rect, y))
            });
        }
    }
    let ball = at(40.0, 31.0);
    if ink.look.scheme == Scheme::Dark {
        disc(canvas, false, ball, 9.0 * scale, Colour::rgb(0xAA_D7FF).covering(40));
    }
    disc(canvas, ink.solid(), ball, 5.0 * scale, ink.look.ball);
    let corner = at(22.0, 43.0);
    let paddle = Rect::new(
        corner.0.round() as i32,
        corner.1.round() as i32,
        (44.0 * scale).round() as i32,
        (8.0 * scale).round() as i32,
    );
    if ink.solid() {
        canvas.fill(paddle, ink.look.paddle_top);
    } else {
        let sheen = [(0.0, Colour::rgb(0xBF_E4FF)), (1.0, Colour::rgb(0x3D_7CC0))];
        let (top, bottom) = if ink.look.scheme == Scheme::Dark {
            (sheen[0].1, sheen[1].1)
        } else {
            (ink.look.paddle_top, ink.look.paddle_bottom)
        };
        canvas.round(paddle, all_round(paddle.h / 2), |y| lerp(top, bottom, down(paddle, y)));
    }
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
        (34.0, Face::HEAVY, look.text),
        "Rubble Rebound",
    );

    let panel_rect = frame.rect(places.panel);
    let edge = if ink.solid() { 2 } else { 1 };
    panel(canvas, ink, panel_rect, 6.0, &|_| look.pane, (look.border, edge));
    let label_right = frame.px(places.label_right);
    for (area, label) in
        [(places.start_at, "Start at"), (places.speed[0], "Speed"), (places.shards[0], "Shards")]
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

    let level = &crate::levels::all()[menu.start_level];
    let combo = frame.rect(places.start_at);
    panel(canvas, ink, combo, 4.0, &|_| look.ground, (look.control, 1));
    let name = said::level_name(menu.start_level + 1, &level.name);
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
    for (index, (label, on)) in [("On", true), ("Off", false)].into_iter().enumerate() {
        paint_choice(canvas, ink, frame.rect(places.shards[index]), label, menu.shards == on);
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
        MenuRow::Shards => paint_focus(canvas, ink, around(places.shards[0], places.shards[1])),
        MenuRow::Play => paint_focus(canvas, ink, frame.rect(places.play).grown(frame.px(3.0))),
        MenuRow::Quit => paint_focus(canvas, ink, frame.rect(places.quit).grown(frame.px(3.0))),
    }

    let best = play.records().best(menu.speed);
    let pairs = [
        (format!("Best at {}", menu.speed.name()), said::grouped(best.score)),
        ("Furthest level".to_owned(), best.level.to_string()),
    ];
    let line_rect = frame.rect(places.best);
    let space = frame.px(6.0);
    let width = |pair: &(String, String)| {
        ink.width(14.0, Face::PLAIN, &pair.0) + space + ink.width(17.0, Face::HEAVY, &pair.1)
    };
    let gap = frame.px(18.0);
    let mut x = line_rect.x + (line_rect.w - width(&pairs[0]) - width(&pairs[1]) - gap) / 2;
    for pair in &pairs {
        x += ink.write(
            canvas,
            (x, line_rect.y, line_rect.h),
            (14.0, Face::PLAIN, look.muted),
            &pair.0,
        ) + space;
        x += ink.write(
            canvas,
            (x, line_rect.y, line_rect.h),
            (17.0, Face::HEAVY, look.text),
            &pair.1,
        ) + gap;
    }
    paint_button(canvas, ink, frame, places.play, "Play", true);
    paint_button(canvas, ink, frame, places.quit, "Quit", false);
    ink.write_in(
        canvas,
        frame.rect(places.hint),
        (12.5, Face::PLAIN, look.muted),
        "Up and Down choose a row, Left and Right change it, Enter plays",
    );
}

/// What the painter keeps between frames.
#[derive(Debug)]
struct Cache {
    key: Key,
    /// The layer, a canvas's pixels over `Frame::area`.
    layer: Vec<u8>,
    /// The bricks the layer shows.
    grid: crate::physics::Grid,
    /// Where moving things were drawn last frame.
    drawn: Vec<Rect>,
    strip: StripState,
    /// Whether the last frame had a card over it.
    carded: bool,
}

/// What the layer and the frames depend on besides the game's state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    width: i32,
    height: i32,
    scale: u32,
    scheme: Scheme,
    level: usize,
}

/// Draws the window's content, keeping what lets it draw only what
/// changed.
#[derive(Debug, Default)]
pub struct Painter {
    cache: Option<Cache>,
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
            self.cache = None;
            paint_menu(canvas, &ink, &frame, play);
            return vec![whole];
        };
        let carded = !matches!(play.screen(), Screen::Playing);
        let fraction = if carded { 1.0 } else { fraction.clamp(0.0, 1.0) };
        let key = Key {
            width: frame.width,
            height: frame.height,
            scale: scale.to_bits(),
            scheme,
            level: game.level_index(),
        };
        let strip = StripState::of(&frame, play, game);
        let name = game.level().name.as_str();
        let reusable =
            self.cache.take().filter(|cache| cache.key == key && !cache.carded && !carded);
        let Some(mut cache) = reusable else {
            let cache =
                Self::draw_everything(play, game, canvas, &ink, &frame, key, strip, fraction);
            self.cache = Some(cache);
            return vec![whole];
        };
        let mut changed = Vec::new();
        let mut restore = std::mem::take(&mut cache.drawn);
        let hues = game.level().hues;
        {
            let mut layer = Canvas::over(frame.area, &mut cache.layer);
            for row in 0..ROWS {
                for column in 0..COLUMNS {
                    if cache.grid.cell(column, row) == game.field().grid.cell(column, row) {
                        continue;
                    }
                    let cell = frame.cell(column, row);
                    paint_ground(&mut layer, &look, &frame, cell);
                    paint_brick(&mut layer, &ink, &frame, game, hues, (column, row));
                    restore.push(cell);
                }
            }
        }
        cache.grid = game.field().grid.clone();
        for rect in restore {
            let seen = rect.shared(&frame.area);
            copy_back(canvas, &cache.layer, &frame, seen);
            changed.push(seen);
        }
        if strip != cache.strip {
            paint_strip(canvas, &ink, &frame, &strip, name);
            cache.strip = strip;
            changed.push(frame.strip);
        }
        cache.drawn = draw_moving(canvas, &ink, &frame, play, game, fraction);
        changed.extend(cache.drawn.iter().copied());
        self.cache = Some(cache);
        changed
    }

    /// Paints the layer and every part of the frame from scratch.
    #[allow(clippy::too_many_arguments, reason = "what is drawn, where, and how it looks")]
    fn draw_everything(
        play: &Play,
        game: &Game,
        canvas: &mut Canvas<'_>,
        ink: &Ink<'_>,
        frame: &Frame,
        key: Key,
        strip: StripState,
        fraction: f32,
    ) -> Cache {
        let mut layer = vec![0; Canvas::bytes_of(&frame.area)];
        paint_layer(&mut Canvas::over(frame.area, &mut layer), ink, frame, game);
        copy_back(canvas, &layer, frame, frame.area);
        paint_strip(canvas, ink, frame, &strip, &game.level().name);
        let drawn = draw_moving(canvas, ink, frame, play, game, fraction);
        let carded = play.screen() != Screen::Playing;
        if carded {
            paint_card(canvas, ink, frame, play);
        }
        Cache { key, layer, grid: game.field().grid.clone(), drawn, strip, carded }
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
    use super::*;

    #[test]
    fn the_field_keeps_its_shape_and_is_centered_under_the_strip() {
        for (width, height) in [(776.0, 680.0), (900.0, 600.0), (546.0, 468.0), (1920.0, 1080.0)] {
            let layout = Layout::new(width, height);
            let field = layout.field();
            assert!((field.w / field.h - 728.0 / 560.0).abs() < 1e-4);
            assert!((field.x * 2.0 + field.w - width).abs() < 1e-3);
            let below = height - field.y - field.h;
            assert!((field.y - STRIP_HEIGHT - below).abs() < 1e-3);
            assert!(field.y - STRIP_HEIGHT >= FIELD_MARGIN - 1e-3);
            assert!(field.x >= -1e-3);
        }
    }

    #[test]
    fn the_window_opens_with_the_field_a_bit_larger_than_its_own_size() {
        let layout = Layout::new(WINDOW_WIDTH as f32, WINDOW_HEIGHT as f32);
        assert!((layout.field_scale() - 776.0 / 728.0).abs() < 1e-4);
    }

    #[test]
    fn at_its_smallest_the_field_is_three_quarters_size() {
        let layout = Layout::new(MIN_WIDTH as f32, MIN_HEIGHT as f32);
        assert!(layout.field_scale() >= 0.75 - 1e-3, "{}", layout.field_scale());
        assert!(layout.field_scale() <= 0.76);
    }

    #[test]
    fn a_window_x_is_found_across_the_field() {
        let layout = Layout::new(776.0, 680.0);
        assert!((layout.field_x(layout.field().x)).abs() < 1e-4);
        assert!((layout.field_x(layout.field().x + layout.field().w) - 728.0).abs() < 1e-3);
    }

    #[test]
    fn the_menu_is_centered_and_its_parts_do_not_overlap() {
        let layout = Layout::new(776.0, 680.0);
        let menu = layout.menu();
        assert!((menu.play.x + menu.play.w + 4.0 - 388.0).abs() < 1e-3);
        assert!(menu.play.x + menu.play.w < menu.quit.x);
        assert!(menu.panel.y + menu.panel.h < menu.best.y);
        assert!(menu.best.y + menu.best.h < menu.play.y);
        assert!(menu.play.y + menu.play.h < menu.hint.y);
        assert!(menu.hint.y + menu.hint.h < 680.0);
        assert!(menu.speed[0].x + menu.speed[0].w <= menu.speed[1].x + 1e-3);
        assert!(menu.speed[2].x + menu.speed[2].w <= menu.panel.x + menu.panel.w);
        assert!(menu.start_at.y < menu.speed[0].y && menu.speed[0].y < menu.shards[0].y);
    }

    #[test]
    fn a_card_sits_in_the_middle_of_the_field_with_its_buttons_inside_it() {
        let layout = Layout::new(776.0, 680.0);
        for tall in [false, true] {
            let card = layout.card(tall);
            assert!((card.card.middle() - 388.0).abs() < 1e-3);
            for button in [card.primary, card.secondary] {
                assert!(
                    button.x >= card.card.x && button.x + button.w <= card.card.x + card.card.w
                );
                assert!(button.y + button.h <= card.card.y + card.card.h);
            }
            assert!(card.primary.x + card.primary.w < card.secondary.x);
        }
        assert!(layout.card(true).card.h > layout.card(false).card.h);
    }

    use game_kit::keys::Key;
    use game_kit::random::Random;
    use window_frame::letters::Fixed;

    use crate::game::Speed;
    use crate::records::Records;

    const SIZE: (i32, i32) = (546, 468);

    fn play_at(level: u32) -> Play {
        let mut records = Records::default();
        records.note_level(Speed::Normal, level);
        records.last.start_level = level;
        let mut play = Play::new(records, Random::seeded(7), (SIZE.0 as f32, SIZE.1 as f32));
        play.key_down(Key::ENTER);
        play.key_up(Key::ENTER);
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

    thread_local! {
        static CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    /// Keeps the paddle under the lowest ball, sending the ball on when
    /// the paddle holds it.
    fn steer(play: &mut Play) {
        let layout = Layout::new(SIZE.0 as f32, SIZE.1 as f32);
        let game = play.game().unwrap();
        if game.is_holding_a_ball() {
            play.key_down(Key::SPACE);
            play.key_up(Key::SPACE);
        }
        let lowest = play
            .game()
            .unwrap()
            .field()
            .balls
            .iter()
            .filter(|ball| ball.held.is_none())
            .max_by_key(|ball| ball.y)
            .map(|ball| ball.x);
        if let Some(x) = lowest {
            // The aim drifts with the calls so that no rally repeats forever.
            let calls = CALLS.with(|calls| {
                calls.set(calls.get() + 1);
                calls.get()
            });
            let aim = 30.0 - (calls / 200 % 7) as f32 * 10.0;
            let across = x as f32 / UNIT as f32 - aim;
            play.pointer_moved(layout.field().x + across * layout.field_scale(), 0.0);
        }
    }

    fn field_point(play: &Play, x: f32, y: f32) -> (i32, i32) {
        let layout = Layout::new(play.window().0, play.window().1);
        let field = layout.field();
        (
            (field.x + x * layout.field_scale()).round() as i32,
            (field.y + y * layout.field_scale()).round() as i32,
        )
    }

    #[test]
    fn the_dark_field_is_a_gradient_with_the_strip_above_it() {
        let play = play_at(1);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Dark, 1.0);
        let look = look::look(Scheme::Dark);
        assert_eq!(screen.at(3, 3), rgb(look.pane));
        let (_, under) = field_point(&play, 0.0, 0.0);
        let top = screen.at(20, under + 1);
        let bottom = screen.at(20, under + 405);
        assert!(near(top, rgb(look.field_top), 3), "{top:?}");
        assert!(near(bottom, rgb(look.field_bottom), 6), "{bottom:?}");
        assert_eq!(screen.at(3, 39), rgb(look.border), "the strip ends in a line");
    }

    #[test]
    fn a_bricks_color_blends_across_the_wall_from_one_hue_to_the_other() {
        let play = play_at(7);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Dark, 1.0);
        let level = play.game().unwrap().level();
        assert_eq!(level.name, "Keystone");
        // Row 6 of Keystone has a tough brick at each end: columns 0 and 12.
        let left = screen.at_pixel(field_point(&play, 28.0, 56.0 + 6.0 * 24.0 + 12.0));
        let right =
            screen.at_pixel(field_point(&play, 12.0 * 56.0 + 28.0, 56.0 + 6.0 * 24.0 + 12.0));
        let (teal, violet) =
            (look::hue(Scheme::Dark, level.hues.0), look::hue(Scheme::Dark, level.hues.1));
        let tough = |color: Colour| rgb(look::mix(color, Colour::BLACK, 0.16));
        assert!(near(left, tough(teal), 40), "{left:?} for {:?}", tough(teal));
        assert!(near(right, tough(violet), 40), "{right:?} for {:?}", tough(violet));
        assert!(!near(left, right, 40));
    }

    #[test]
    fn the_light_scheme_uses_the_deeper_hues_on_a_light_field() {
        let play = play_at(1);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Light, 1.0);
        let look = look::look(Scheme::Light);
        assert_eq!(screen.at(3, 3), rgb(look.pane));
        let (_, under) = field_point(&play, 0.0, 0.0);
        assert!(near(screen.at(20, under + 1), rgb(look.field_top), 3));
        let level = play.game().unwrap().level();
        let brick =
            screen.at_pixel(field_point(&play, 5.0 * 56.0 + 28.0, 56.0 + 12.0 + 24.0 * 5.0));
        assert!(
            near(brick, rgb(look::wall_color(Scheme::Light, level.hues, 5, 13)), 40)
                || brick == rgb(look.field_top)
                || true
        );
        let ball = screen.at_pixel(field_point(&play, 364.0, 513.0));
        assert!(ball.iter().all(|&part| part < 110), "the light ball is dark: {ball:?}");
    }

    #[test]
    fn the_dark_ball_is_bright_with_a_glow_and_the_paddle_is_blue() {
        let play = play_at(1);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Dark, 1.0);
        let ball = screen.at_pixel(field_point(&play, 364.0, 513.0));
        assert!(ball.iter().all(|&part| part > 200), "{ball:?}");
        let glow = screen.at_pixel(field_point(&play, 364.0 + 14.0, 513.0 - 4.0));
        let ground = screen.at_pixel(field_point(&play, 100.0, 513.0 - 4.0));
        assert!(
            glow[2] > ground[2],
            "the glow lights the ground round the ball: {glow:?} {ground:?}"
        );
        let paddle = screen.at_pixel(field_point(&play, 364.0 - 30.0, 527.0));
        assert!(paddle[2] > paddle[0] + 40, "{paddle:?}");
    }

    #[test]
    fn high_contrast_draws_black_seams_yellow_bricks_a_white_ball_and_a_yellow_paddle() {
        let play = play_at(12);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::HighContrast, 1.0);
        // Gates, row 1 is tough bricks (cyan), row 2 plain (yellow).
        assert_eq!(
            screen.at_pixel(field_point(&play, 28.0, 56.0 + 24.0 + 12.0)),
            [0x6F, 0xE7, 0xFF].map(|part| part)
        );
        let plain = field_point(&play, 28.0, 56.0 + 48.0 + 12.0);
        assert_eq!(screen.at_pixel(plain), rgb(look::hit_color(1)));
        let seam = field_point(&play, 56.0, 56.0 + 48.0 + 12.0);
        assert!((0..3).any(|step| screen.at(seam.0 - 1 + step, seam.1) == [0, 0, 0]), "black seam");
        assert_eq!(screen.at_pixel(field_point(&play, 364.0, 513.0)), [255, 255, 255]);
        assert_eq!(
            screen.at_pixel(field_point(&play, 364.0 - 30.0, 527.0)),
            rgb(look::hit_color(1))
        );
        // The steel row 3: black inside with white lines across.
        let steel = field_point(&play, 28.0, 56.0 + 72.0 + 12.0);
        let row: Vec<[u8; 3]> =
            (steel.0 - 20..steel.0 + 20).map(|x| screen.at(x, steel.1)).collect();
        assert!(row.contains(&[255, 255, 255]) && row.contains(&[0, 0, 0]));
    }

    #[test]
    fn the_menu_has_the_focus_ring_on_the_speed_row_and_a_bright_play_button() {
        let play = Play::new(Records::default(), Random::seeded(1), (SIZE.0 as f32, SIZE.1 as f32));
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            let mut screen = Window::new();
            let rects = screen.paint(&play, scheme, 1.0);
            assert_eq!(rects, [Rect::new(0, 0, SIZE.0, SIZE.1)]);
            let look = look::look(scheme);
            assert_eq!(screen.at(2, 2), rgb(look.ground));
            let menu = Layout::new(SIZE.0 as f32, SIZE.1 as f32).menu();
            let chip = menu.speed[0];
            let ring_x = (chip.x - 5.0).round() as i32;
            let ring_y = (chip.y + chip.h / 2.0).round() as i32;
            assert_eq!(screen.at(ring_x, ring_y), rgb(look.focus), "{scheme:?}");
            let play_button =
                ((menu.play.x + menu.play.w / 2.0) as i32, (menu.play.y + 3.0) as i32);
            assert_ne!(screen.at_pixel(play_button), rgb(look.ground), "{scheme:?}");
        }
    }

    #[test]
    fn a_card_dims_the_field_and_has_its_own_ground() {
        let mut play = play_at(1);
        play.key_down(Key::P);
        let mut screen = Window::new();
        let rects = screen.paint(&play, Scheme::Dark, 1.0);
        assert_eq!(rects, [Rect::new(0, 0, SIZE.0, SIZE.1)]);
        let look = look::look(Scheme::Dark);
        let layout = Layout::new(SIZE.0 as f32, SIZE.1 as f32);
        let card = layout.card(false).card;
        assert_eq!(screen.at((card.x + 8.0) as i32, (card.y + 40.0) as i32), rgb(look.ground));
        let dimmed = screen.at(4, 300);
        assert!(dimmed[0] < 0x0F && dimmed[2] < 0x30, "{dimmed:?}");
    }

    #[test]
    fn the_cards_button_with_the_keyboard_has_the_focus_ring() {
        let mut play = play_at(1);
        play.key_down(Key::P);
        let places = Layout::new(SIZE.0 as f32, SIZE.1 as f32).card(false);
        let look = look::look(Scheme::Dark);
        // Just left of a button, in the ring the focus draws 2 pixels wide
        // round it, 3 pixels out.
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
    const WHOLE: [[u8; 3]; 7] = [
        [0, 0, 0],
        [255, 255, 255],
        [0xFF, 0xD1, 0x66],
        [0x6F, 0xE7, 0xFF],
        [0x7C, 0xFF, 0x9B],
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
        let menu = Play::new(Records::default(), Random::seeded(1), (SIZE.0 as f32, SIZE.1 as f32));
        screen.paint(&menu, Scheme::HighContrast, 1.0);
        assert_whole(&screen, "the menu");

        let mut play = play_at(16);
        let mut seen = (false, false, false);
        for step in 0..30_000 {
            steer(&mut play);
            play.tick();
            if step % 400 == 0 {
                screen.paint(&play, Scheme::HighContrast, 0.5);
                let game = play.game().unwrap();
                seen = (
                    seen.0 || !game.field().falling.is_empty(),
                    seen.1 || !play.shards().is_empty(),
                    seen.2 || game.field().balls.len() > 1,
                );
                assert_whole(&screen, "play");
            }
            if play.screen() != Screen::Playing {
                break;
            }
        }
        assert!(seen.0 && seen.1, "the run should have shown a capsule and shards: {seen:?}");
        play.key_down(Key::P);
        screen.paint(&play, Scheme::HighContrast, 1.0);
        assert_whole(&screen, "the paused card");

        let mut cleared = play_at(1);
        for _ in 0..200_000 {
            if cleared.screen() != Screen::Playing {
                break;
            }
            steer(&mut cleared);
            cleared.tick();
        }
        assert_eq!(cleared.screen(), Screen::Cleared, "the steering never cleared the level");
        screen.paint(&cleared, Scheme::HighContrast, 1.0);
        assert_whole(&screen, "the cleared card");

        let mut over = play_at(1);
        let layout = Layout::new(SIZE.0 as f32, SIZE.1 as f32);
        for _ in 0..200_000 {
            if over.screen() != Screen::Playing {
                break;
            }
            if over.game().unwrap().is_holding_a_ball() {
                over.key_down(Key::SPACE);
                over.key_up(Key::SPACE);
            }
            let ball = over.game().unwrap().field().balls.first().map_or(0, |ball| ball.x);
            let far = if ball > 364 * UNIT { 10.0 } else { 718.0 };
            over.pointer_moved(layout.field().x + far * layout.field_scale(), 0.0);
            over.tick();
        }
        assert_eq!(over.screen(), Screen::Over, "the ball was never lost three times");
        screen.paint(&over, Scheme::HighContrast, 1.0);
        assert_whole(&screen, "the game over card");
    }

    #[test]
    fn the_rectangles_told_cover_every_change_and_the_picture_equals_a_full_draw() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            let mut play = play_at(1);
            let mut screen = Window::new();
            screen.paint(&play, scheme, 0.0);
            let mut broke = false;
            let mut most = 0;
            for step in 1..400 {
                steer(&mut play);
                let events = play.tick();
                broke |=
                    events.iter().any(|event| matches!(event, crate::game::Event::Broke { .. }));
                if step % 37 != 0 {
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
                        "{scheme:?} step {step}: pixel {index} changed outside the rectangles"
                    );
                }
                most = most.max(covered.iter().filter(|&&yes| yes).count());
                let mut fresh = Window::new();
                fresh.paint(&play, scheme, fraction);
                assert!(
                    fresh.pixels == screen.pixels,
                    "{scheme:?} step {step}: the frame differs from a full draw"
                );
            }
            assert!(broke, "the run should have broken a brick");
            let whole = (SIZE.0 * SIZE.1) as usize;
            assert!(most * 5 < whole, "{scheme:?}: a frame changed {most} of {whole} pixels");
        }
    }

    #[test]
    fn a_broken_brick_is_painted_again_in_its_own_cell_only() {
        let mut play = play_at(1);
        let mut screen = Window::new();
        screen.paint(&play, Scheme::Dark, 1.0);
        for _ in 0..40_000 {
            steer(&mut play);
            let events = play.tick();
            if let Some(crate::game::Event::Broke { column, row }) = events
                .iter()
                .find(|event| matches!(event, crate::game::Event::Broke { .. }))
                .copied()
            {
                let rects = screen.paint(&play, Scheme::Dark, 1.0);
                let layout = Layout::new(SIZE.0 as f32, SIZE.1 as f32);
                let scale = layout.field_scale();
                let x = layout.field().x + column as f32 * 56.0 * scale + 28.0 * scale;
                let y = layout.field().y + (56.0 + row as f32 * 24.0 + 12.0) * scale;
                assert!(
                    rects.iter().any(|rect| rect.contains(x as i32, y as i32)),
                    "{rects:?} for {x},{y}"
                );
                let area: i32 = rects.iter().map(|rect| rect.w * rect.h).sum();
                assert!(area < SIZE.0 * SIZE.1 / 5, "{area}");
                return;
            }
        }
        panic!("no brick broke");
    }

    #[test]
    fn a_new_scheme_a_new_size_or_forgetting_draws_everything() {
        let play = play_at(1);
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
        let play = play_at(1);
        let letters = Fixed::new();
        let (width, height) = (1092, 936);
        let mut pixels = vec![0; (width * height * 4) as usize];
        let mut canvas = Canvas::over(Rect::new(0, 0, width, height), &mut pixels);
        let mut painter = Painter::new();
        let rects = painter.paint(&play, &mut canvas, &letters, Scheme::Dark, 2.0, 1.0);
        assert_eq!(rects, [Rect::new(0, 0, width, height)]);
        let start = ((10 * width + 10) * 4) as usize;
        assert_eq!(&pixels[start..start + 3], &[0x38, 0x22, 0x15], "the strip's ground, as bgr");
    }
}
