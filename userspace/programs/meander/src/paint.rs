// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Draws the whole content of Meander's window into a
//! `window_frame::Canvas`: the menu, the status strip, the board with its
//! snake and berry, and the paused, lost-try, cleared and over cards.
//!
//! Sizes are in window units, which the scale turns into pixels (1.0,
//! 1.25, 2.0). A cell is a whole number of pixels, never under
//! [`LEAST_CELL`], and the board is centered under the strip. [`paint`]
//! says how much to draw again: everything, the snake's cells after a
//! move, or only the head and the tail while the snake glides between two
//! moves, and returns the rectangles it changed so the window can tell
//! the window server of those alone. A region is drawn on a scratch
//! canvas of its own and copied over, so a region holds exactly what a
//! full drawing would put there.
//!
//! High contrast takes whole colors only: its shapes are drawn pixel by
//! pixel without soft edges (`Painter::rounded`, `Painter::ring`). When
//! the window looks wrong, start with [`paint`] and follow it into the
//! part that draws what is wrong.

use game_kit::window::Scheme;
use window_frame::canvas::all_round;
use window_frame::letters::{self, Face, Letters};
use window_frame::{Canvas, Colour, Rect};

use crate::game::{Cell, Direction, Edges, Game};
use crate::look::Look;
use crate::play::{Card, Play, Row, RowSpec, Screen, Stat, Status};

/// The size the window opens at, in window units: a Medium board of
/// 24-unit cells with the strip over it and a margin all round.
pub const INITIAL_SIZE: (i32, i32) = (700, 560);

/// The least size of the window, in window units. A Large board still
/// has cells of 10 units or more in it, and the menu fits.
pub const LEAST_SIZE: (i32, i32) = (480, 440);

/// The smallest a cell gets, in pixels.
pub const LEAST_CELL: i32 = 10;

const STRIP_HEIGHT: i32 = 44;
const BOARD_MARGIN: i32 = 12;
const STRIP_PADDING: i32 = 16;

const MENU_TITLE_HEIGHT: i32 = 44;
const MENU_TITLE_GAP: i32 = 22;
const MENU_PADDING_X: i32 = 26;
const MENU_PADDING_Y: i32 = 20;
const MENU_ROW_HEIGHT: i32 = 26;
const MENU_ROW_GAP: i32 = 13;
const MENU_LABEL_WIDTH: i32 = 70;
const MENU_COLUMN_GAP: i32 = 18;
const MENU_BEST_GAP: i32 = 18;
const MENU_BEST_HEIGHT: i32 = 20;
const MENU_BEST_BELOW: i32 = 16;
const MENU_HINT_GAP: i32 = 16;
const MENU_HINT_HEIGHT: i32 = 16;
const BUTTON_WIDTH: i32 = 104;
const BUTTON_HEIGHT: i32 = 27;
const BUTTON_GAP: i32 = 8;
const RADIO_DIAMETER: i32 = 13;
const RADIO_TEXT_GAP: i32 = 6;
const RADIO_MARGIN: i32 = 16;
/// How wide a letter is taken to be when the width of a choice is
/// reckoned: the same as the console letters, a little more than the
/// desktop's.
const LETTER_WIDTH: i32 = 8;

const CARD_WIDTH: i32 = 352;
const CARD_PADDING_TOP: i32 = 20;
const CARD_PADDING_BOTTOM: i32 = 18;
const CARD_TITLE_HEIGHT: i32 = 28;
const CARD_LINE_HEIGHT: i32 = 18;
const CARD_SCORE_HEIGHT: i32 = 46;
const CARD_BADGE_HEIGHT: i32 = 22;

const TITLE: i32 = 340;
const LARGE_NUMBER: i32 = 190;
const TEXT: i32 = 135;
const SMALL: i32 = 125;

/// The window's content size in pixels and the scale that turns window
/// units into pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// The width in pixels.
    pub width: i32,
    /// The height in pixels.
    pub height: i32,
    /// The pixels in a window unit.
    pub scale: f32,
}

impl Viewport {
    /// `units` window units in pixels.
    fn px(self, units: i32) -> i32 {
        (units as f32 * self.scale).round() as i32
    }

    /// A line `units` wide, at least a pixel.
    fn line(self, units: f32) -> i32 {
        ((units * self.scale).round() as i32).max(1)
    }

    fn strip(self) -> Rect {
        Rect::new(0, 0, self.width, self.px(STRIP_HEIGHT))
    }
}

/// What the window's content shows with and how.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    /// The desktop's scheme.
    pub scheme: Scheme,
    /// The pixels in a window unit, such as 1.0, 1.25 or 2.0.
    pub scale: f32,
    /// What writes the words.
    pub letters: &'a dyn Letters,
}

/// What changed since the last time [`paint`] drew, which says how much it
/// draws again.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Change {
    /// A key, a click, a resize or a score: everything is drawn.
    Everything,
    /// The snake moved and nothing else did: its cells are drawn again.
    Move,
    /// Time passed in a move: only the head and the tail are drawn again.
    Glide,
}

/// The board's place in the window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Field {
    board: Rect,
    cell: i32,
}

impl Field {
    /// The largest whole-pixel cells that fit `cols` by `rows` cells under
    /// the strip, with the board centered.
    fn new(viewport: Viewport, cols: i32, rows: i32) -> Field {
        let strip = viewport.px(STRIP_HEIGHT);
        let margin = viewport.px(BOARD_MARGIN);
        let across = (viewport.width - 2 * margin) / cols;
        let down = (viewport.height - strip - 2 * margin) / rows;
        let cell = across.min(down).max(LEAST_CELL);
        let (width, height) = (cell * cols, cell * rows);
        let x = (viewport.width - width) / 2;
        let y = strip + (viewport.height - strip - height) / 2;
        Field { board: Rect::new(x, y, width, height), cell }
    }

    fn of(viewport: Viewport, game: &Game) -> Field {
        Field::new(viewport, game.board().width(), game.board().height())
    }

    fn cell_rect(self, cell: Cell) -> Rect {
        let size = self.cell;
        Rect::new(self.board.x + cell.x * size, self.board.y + cell.y * size, size, size)
    }
}

/// Where the menu's parts lie, for drawing them and for finding what a
/// click hit. The same layout serves both, so a click lands on what is
/// drawn.
#[derive(Clone, Debug)]
pub struct MenuLayout {
    top: i32,
    box_rect: Rect,
    rows: Vec<RowLayout>,
    best_y: i32,
    play: Rect,
    quit: Rect,
    hint_y: i32,
}

/// Where a row of choices lies.
#[derive(Clone, Debug)]
struct RowLayout {
    row: Row,
    label_right: i32,
    area: Rect,
    choices: Vec<Rect>,
}

/// Whether a row's choices are radio buttons or joined segments.
fn is_segments(row: Row) -> bool {
    matches!(row, Row::Game | Row::Level)
}

/// How wide a choice's slot is, in window units.
fn slot_width(row: Row, name: &str) -> i32 {
    let letters = name.chars().count() as i32 * LETTER_WIDTH;
    if is_segments(row) {
        let padding = if row == Row::Game { 14 } else { 9 };
        2 * padding + letters
    } else {
        RADIO_DIAMETER + RADIO_TEXT_GAP + letters + RADIO_MARGIN
    }
}

impl MenuLayout {
    /// The layout of the menu with `rows` of choices, centered in
    /// `viewport`.
    #[must_use]
    pub fn new(viewport: Viewport, rows: &[RowSpec]) -> MenuLayout {
        let u = |units| viewport.px(units);
        let widths: Vec<Vec<i32>> = rows
            .iter()
            .map(|spec| spec.choices.iter().map(|name| slot_width(spec.row, name)).collect())
            .collect();
        let choices_width = widths.iter().map(|row| row.iter().sum::<i32>()).max().unwrap_or(0);
        let box_width = u(2 * MENU_PADDING_X + MENU_LABEL_WIDTH + MENU_COLUMN_GAP + choices_width);
        let count = rows.len() as i32;
        let box_height = u(2 * MENU_PADDING_Y)
            + count * u(MENU_ROW_HEIGHT)
            + (count - 1).max(0) * u(MENU_ROW_GAP);
        let total = u(MENU_TITLE_HEIGHT + MENU_TITLE_GAP)
            + box_height
            + u(MENU_BEST_GAP + MENU_BEST_HEIGHT + MENU_BEST_BELOW)
            + u(BUTTON_HEIGHT)
            + u(MENU_HINT_GAP + MENU_HINT_HEIGHT);
        let top = ((viewport.height - total) / 2).max(0);
        let box_rect = Rect::new(
            (viewport.width - box_width) / 2,
            top + u(MENU_TITLE_HEIGHT + MENU_TITLE_GAP),
            box_width,
            box_height,
        );
        let choices_x = box_rect.x + u(MENU_PADDING_X + MENU_LABEL_WIDTH + MENU_COLUMN_GAP);
        let row_layouts = rows
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(at, (spec, widths))| {
                let y = box_rect.y
                    + u(MENU_PADDING_Y)
                    + at as i32 * (u(MENU_ROW_HEIGHT) + u(MENU_ROW_GAP));
                let mut x = choices_x;
                let choices: Vec<Rect> = widths
                    .iter()
                    .map(|&width| {
                        let slot = Rect::new(x, y, u(width), u(MENU_ROW_HEIGHT));
                        x += slot.w;
                        slot
                    })
                    .collect();
                let area = Rect::new(choices_x, y, x - choices_x, u(MENU_ROW_HEIGHT));
                RowLayout {
                    row: spec.row,
                    label_right: box_rect.x + u(MENU_PADDING_X + MENU_LABEL_WIDTH),
                    area,
                    choices,
                }
            })
            .collect();
        let best_y = box_rect.bottom() + u(MENU_BEST_GAP);
        let buttons_y = best_y + u(MENU_BEST_HEIGHT + MENU_BEST_BELOW);
        let middle = viewport.width / 2;
        let button = |x| Rect::new(x, buttons_y, u(BUTTON_WIDTH), u(BUTTON_HEIGHT));
        MenuLayout {
            top,
            box_rect,
            rows: row_layouts,
            best_y,
            play: button(middle - u(BUTTON_GAP) / 2 - u(BUTTON_WIDTH)),
            quit: button(middle + u(BUTTON_GAP) / 2),
            hint_y: buttons_y + u(BUTTON_HEIGHT + MENU_HINT_GAP),
        }
    }

    /// The row or button at `at`, and which of the row's choices; 0 for
    /// a button.
    #[must_use]
    pub fn hit(&self, at: (i32, i32)) -> Option<(Row, usize)> {
        let (x, y) = at;
        if self.play.contains(x, y) {
            return Some((Row::Play, 0));
        }
        if self.quit.contains(x, y) {
            return Some((Row::Quit, 0));
        }
        self.rows.iter().find_map(|row| {
            let index = row.choices.iter().position(|slot| slot.contains(x, y))?;
            Some((row.row, index))
        })
    }

    /// The Play button's rectangle.
    #[must_use]
    pub const fn play_button(&self) -> Rect {
        self.play
    }

    /// The Quit button's rectangle.
    #[must_use]
    pub const fn quit_button(&self) -> Rect {
        self.quit
    }

    /// The rectangle of the `index`th choice of `row`.
    #[must_use]
    pub fn choice(&self, row: Row, index: usize) -> Option<Rect> {
        self.rows.iter().find(|layout| layout.row == row)?.choices.get(index).copied()
    }
}

/// Where a card and its parts lie.
#[derive(Clone, Debug)]
struct CardLayout {
    card: Rect,
    title: Rect,
    line: Rect,
    score: Option<Rect>,
    badge: Option<Rect>,
    buttons: Vec<Rect>,
}

/// Lays out `card` centered under the strip. Its parts have fixed
/// heights, so where the buttons are does not depend on the letters.
fn card_layout(viewport: Viewport, card: &Card) -> CardLayout {
    let u = |units| viewport.px(units);
    let mut height = CARD_PADDING_TOP + CARD_TITLE_HEIGHT + 4 + CARD_LINE_HEIGHT + 12;
    if card.score.is_some() {
        height += 2 + CARD_SCORE_HEIGHT + 2;
    }
    if card.new_best {
        height += 2 + CARD_BADGE_HEIGHT + 14;
    } else if card.score.is_some() && !card.buttons.is_empty() {
        height += 14;
    }
    if !card.buttons.is_empty() {
        height += BUTTON_HEIGHT;
    }
    height += CARD_PADDING_BOTTOM;
    let strip = viewport.px(STRIP_HEIGHT);
    let width = u(CARD_WIDTH);
    let area_height = viewport.height - strip;
    let rect = Rect::new(
        (viewport.width - width) / 2,
        strip + (area_height - u(height)) / 2,
        width,
        u(height),
    );
    let at = |offset: i32, units: i32| Rect::new(rect.x, rect.y + u(offset), rect.w, u(units));
    let mut cursor = CARD_PADDING_TOP;
    let title = at(cursor, CARD_TITLE_HEIGHT);
    cursor += CARD_TITLE_HEIGHT + 4;
    let line = at(cursor, CARD_LINE_HEIGHT);
    cursor += CARD_LINE_HEIGHT + 12;
    let score = card.score.map(|_| {
        let score = at(cursor + 2, CARD_SCORE_HEIGHT);
        cursor += 2 + CARD_SCORE_HEIGHT + 2;
        score
    });
    let badge = card.new_best.then(|| {
        let badge = at(cursor + 2, CARD_BADGE_HEIGHT);
        cursor += 2 + CARD_BADGE_HEIGHT + 14;
        badge
    });
    if score.is_some() && badge.is_none() && !card.buttons.is_empty() {
        cursor += 14;
    }
    let row_width = card.buttons.len() as i32 * u(BUTTON_WIDTH)
        + (card.buttons.len() as i32 - 1).max(0) * u(BUTTON_GAP);
    let buttons = (0..card.buttons.len() as i32)
        .map(|at| {
            Rect::new(
                rect.x + (rect.w - row_width) / 2 + at * (u(BUTTON_WIDTH) + u(BUTTON_GAP)),
                rect.y + u(cursor),
                u(BUTTON_WIDTH),
                u(BUTTON_HEIGHT),
            )
        })
        .collect();
    CardLayout { card: rect, title, line, score, badge, buttons }
}

/// The rectangles of `card`'s buttons, left to right, in `viewport`.
#[must_use]
pub fn card_buttons(viewport: Viewport, card: &Card) -> Vec<Rect> {
    card_layout(viewport, card).buttons
}

/// Draws the window's content on `canvas`, which covers the whole content
/// from its top left corner, for what `play` shows now. `glide` is how far
/// through the snake's move the clock is (see `Play::glide`) and `change`
/// says how much to draw again. Returns the rectangles that now differ
/// from before.
pub fn paint(
    canvas: &mut Canvas<'_>,
    view: &View<'_>,
    play: &Play,
    glide: f32,
    change: Change,
) -> Vec<Rect> {
    let whole = canvas.rect();
    let viewport = Viewport { width: whole.w, height: whole.h, scale: view.scale };
    let Some(game) = play.game().filter(|_| play.screen() != Screen::Menu) else {
        let mut painter = Painter::new(canvas, view, viewport);
        painter.menu(play);
        return vec![whole];
    };
    let field = Field::of(viewport, game);
    let regions = match change {
        Change::Move if play.screen() == Screen::Playing => vec![move_region(game, field)],
        Change::Glide if play.screen() == Screen::Playing => glide_regions(game, field),
        _ => {
            let mut painter = Painter::new(canvas, view, viewport);
            painter.game_screen(play, game, field, glide);
            return vec![whole];
        }
    };
    for region in &regions {
        let mut pixels = vec![0; Canvas::bytes_of(region)];
        {
            let mut scratch = Canvas::over(*region, &mut pixels);
            let mut painter = Painter::new(&mut scratch, view, viewport);
            painter.board(game, field, glide, *region);
        }
        canvas.picture(*region, &opaque_rgba(&pixels));
    }
    regions
}

/// The pixels of a scratch canvas as the picture a canvas takes: red,
/// green, blue and cover for each, where the scratch holds blue, green,
/// red and cover.
fn opaque_rgba(pixels: &[u8]) -> Vec<u8> {
    let mut picture = pixels.to_vec();
    for pixel in picture.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    picture
}

/// The smallest rectangle holding both `a` and `b`.
fn joined(a: Rect, b: Rect) -> Rect {
    let (left, top) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(left, top, a.right().max(b.right()) - left, a.bottom().max(b.bottom()) - top)
}

/// The smallest rectangle holding the rectangles of `cells`.
fn cells_box(field: Field, cells: impl IntoIterator<Item = Cell>) -> Rect {
    let mut rects = cells.into_iter().map(|cell| field.cell_rect(cell));
    let first = rects.next().unwrap_or(field.board);
    rects.fold(first, joined)
}

/// Where the snake and the cell its tail left lie.
fn move_region(game: &Game, field: Field) -> Rect {
    cells_box(field, game.snake().chain(game.vacated()))
}

/// Where the head and the tail glide: the cells they move between.
fn glide_regions(game: &Game, field: Field) -> Vec<Rect> {
    let cells: Vec<Cell> = game.snake().collect();
    let head = cells_box(field, cells.iter().take(2).copied());
    let tail = cells_box(field, cells.iter().rev().take(2).copied().chain(game.vacated()));
    if head.shared(&tail).is_empty() {
        return vec![head, tail];
    }
    vec![joined(head, tail)]
}

/// What draws on a canvas, with the scheme's colors and the scale.
struct Painter<'c, 'p> {
    canvas: &'c mut Canvas<'p>,
    look: Look,
    letters: &'c dyn Letters,
    viewport: Viewport,
}

impl<'c, 'p> Painter<'c, 'p> {
    fn new(canvas: &'c mut Canvas<'p>, view: &View<'c>, viewport: Viewport) -> Painter<'c, 'p> {
        Painter { canvas, look: Look::of(view.scheme), letters: view.letters, viewport }
    }

    fn face(&self, size: i32, weight: u16) -> Face {
        Face::of((size as f32 * self.viewport.scale).round() as i32, weight)
    }

    fn fill(&mut self, rect: Rect, color: Colour) {
        self.canvas.fill(rect, color);
    }

    /// A box with round corners. High contrast has no soft edges, so its
    /// corners are cut pixel by pixel.
    fn rounded(&mut self, rect: Rect, radius: i32, color: Colour) {
        if !self.look.whole_colors_only {
            self.canvas.round(rect, all_round(radius), |_| color);
            return;
        }
        for y in rect.y..rect.bottom() {
            if let Some((from, to)) = row_span(rect, radius, y) {
                self.canvas.fill(Rect::new(from, y, to - from, 1), color);
            }
        }
    }

    /// A line `width` wide just inside the edge of a box with round
    /// corners.
    fn ring(&mut self, rect: Rect, radius: i32, width: i32, color: Colour) {
        if !self.look.whole_colors_only {
            self.canvas.ring(rect, radius, width, color);
            return;
        }
        let inner = rect.grown(-width);
        for y in rect.y..rect.bottom() {
            let Some((from, to)) = row_span(rect, radius, y) else { continue };
            match row_span(inner, (radius - width).max(0), y) {
                Some((inside_from, inside_to)) => {
                    self.canvas.fill(Rect::new(from, y, inside_from - from, 1), color);
                    self.canvas.fill(Rect::new(inside_to, y, to - inside_to, 1), color);
                }
                None => self.canvas.fill(Rect::new(from, y, to - from, 1), color),
            }
        }
    }

    /// A disc of radius `radius` pixels round the pixel's corner at
    /// (`x`, `y`).
    fn disc(&mut self, x: i32, y: i32, radius: i32, color: Colour) {
        let radius = radius.max(1);
        self.rounded(Rect::new(x - radius, y - radius, 2 * radius, 2 * radius), radius, color);
    }

    /// Writes `text` centered in `rect`, cut to the width if it is wider.
    fn centered(&mut self, rect: Rect, face: Face, text: &str, color: Colour) {
        let Some(shown) = letters::fitted(self.letters, face, rect.w, text) else { return };
        let x = rect.x + (rect.w - self.letters.width(face, &shown)) / 2;
        let y = letters::middle(self.letters, face, rect.y, rect.h);
        self.letters.write(self.canvas, (x, y), face, &shown, color);
    }

    /// Writes `text` from `x`, vertically centered in the rows from `top`
    /// for `height`, and returns where it ends.
    fn line(
        &mut self,
        x: i32,
        top: i32,
        height: i32,
        face: Face,
        text: &str,
        color: Colour,
    ) -> i32 {
        let y = letters::middle(self.letters, face, top, height);
        self.letters.write(self.canvas, (x, y), face, text, color);
        x + self.letters.width(face, text)
    }

    /// The game's screen: the ground, the strip, the board, a card.
    fn game_screen(&mut self, play: &Play, game: &Game, field: Field, glide: f32) {
        let whole = self.canvas.rect();
        self.fill(whole, self.look.ground);
        if let Some(status) = play.status() {
            self.strip(&status);
        }
        self.edge(game, field);
        self.board(game, field, glide, field.board);
        if let Some(card) = play.card() {
            self.card(&card);
        }
    }

    fn strip(&mut self, status: &Status) {
        let viewport = self.viewport;
        let strip = viewport.strip();
        let look = self.look;
        self.fill(strip, look.pane);
        let line = if look.whole_colors_only { viewport.line(2.0) } else { viewport.line(1.0) };
        self.fill(Rect::new(0, strip.bottom() - line, strip.w, line), look.border);
        let label = self.face(130, Face::PLAIN);
        let number = self.face(LARGE_NUMBER, 600);
        let mut x = viewport.px(STRIP_PADDING);
        for stat in &status.stats {
            match stat {
                Stat::Count { label: name, value } => {
                    x = self.line(x, 0, strip.h, label, name, look.muted);
                    x += viewport.px(6);
                    x = self.line(x, 0, strip.h, number, &grouped(*value), look.text);
                }
                Stat::Tries { left, total } => {
                    x = self.line(x, 0, strip.h, label, "Tries", look.muted);
                    x += viewport.px(8);
                    x = self.tries(x, strip.h, *left, *total);
                }
            }
            x += viewport.px(22);
        }
        let chip = self.face(SMALL, Face::PLAIN);
        let right = strip.w - viewport.px(STRIP_PADDING);
        let room = right - x;
        let Some(shown) = letters::fitted(self.letters, chip, room, &status.chip) else { return };
        let at = right - self.letters.width(chip, &shown);
        self.line(at, 0, strip.h, chip, &shown, look.muted);
    }

    /// The marks for a maze run's tries, filled for each one left, and
    /// where they end.
    fn tries(&mut self, x: i32, height: i32, left: u32, total: u32) -> i32 {
        let diameter = self.viewport.px(14);
        let gap = self.viewport.px(4);
        let width = self.viewport.line(1.5);
        let color = self.look.text;
        let y = (height - diameter) / 2;
        let mut at = x;
        for mark in 0..total {
            let rect = Rect::new(at, y, diameter, diameter);
            if mark < left {
                self.rounded(rect, diameter / 2, color);
            } else {
                self.ring(rect, diameter / 2, width, color);
            }
            at += diameter + gap;
        }
        at - gap
    }

    /// The line round the board: solid where the edge is a wall, dashed
    /// where the snake can cross it.
    fn edge(&mut self, game: &Game, field: Field) {
        let look = self.look;
        let width =
            if look.whole_colors_only { self.viewport.line(2.0) } else { self.viewport.line(1.5) };
        let outer = field.board.grown(width);
        let color = if look.whole_colors_only { look.edge } else { look.edge.covering(230) };
        let sides = [
            Rect::new(outer.x, outer.y, outer.w, width),
            Rect::new(outer.x, field.board.bottom(), outer.w, width),
            Rect::new(outer.x, field.board.y, width, field.board.h),
            Rect::new(field.board.right(), field.board.y, width, field.board.h),
        ];
        if game.board().edges() == Edges::Walls {
            for side in sides {
                self.fill(side, color);
            }
            return;
        }
        let dash = self.viewport.px(6);
        let gap = self.viewport.px(5);
        for side in sides {
            let along_x = side.w > side.h;
            let length = if along_x { side.w } else { side.h };
            let mut start = 0;
            while start < length {
                let part = dash.min(length - start);
                let piece = if along_x {
                    Rect::new(side.x + start, side.y, part, side.h)
                } else {
                    Rect::new(side.x, side.y + start, side.w, part)
                };
                self.fill(piece, color);
                start += dash + gap;
            }
        }
    }

    /// The board's cells that touch `region`, then the snake over them.
    fn board(&mut self, game: &Game, field: Field, glide: f32, region: Rect) {
        let board = game.board();
        let size = field.cell;
        let first = |at: i32, origin: i32| (at - origin).div_euclid(size).max(0);
        let last =
            |at: i32, origin: i32, count: i32| ((at - origin - 1).div_euclid(size) + 1).min(count);
        let columns =
            first(region.x, field.board.x)..last(region.right(), field.board.x, board.width());
        let rows =
            first(region.y, field.board.y)..last(region.bottom(), field.board.y, board.height());
        for y in rows {
            for x in columns.clone() {
                self.cell(game, field, Cell { x, y });
            }
        }
        self.snake(game, field, glide);
    }

    /// One cell without the snake: floor, wall or berry.
    fn cell(&mut self, game: &Game, field: Field, cell: Cell) {
        let look = self.look;
        let rect = field.cell_rect(cell);
        if game.board().is_wall(cell) {
            self.wall(game, rect, cell);
            return;
        }
        self.fill(rect, look.floor);
        if let Some(check) = look.check.filter(|_| (cell.x + cell.y) % 2 == 1) {
            self.fill(rect, check);
        }
        if game.food() == Some(cell) {
            self.berry(rect);
        }
    }

    fn wall(&mut self, game: &Game, rect: Rect, cell: Cell) {
        let look = self.look;
        let [top, foot] = look.wall;
        let rows = (rect.h - 1).max(1);
        self.canvas.fill_rows(rect, |y| {
            let share = ((y - rect.y) * 255 / rows).clamp(0, 255) as u8;
            top.towards(foot, share)
        });
        let above = Cell { x: cell.x, y: cell.y - 1 };
        let below = Cell { x: cell.x, y: cell.y + 1 };
        if let Some(light) = look.wall_light.filter(|_| !game.board().is_wall(above)) {
            self.fill(Rect::new(rect.x, rect.y, rect.w, 1), light);
        }
        if !game.board().is_wall(below) {
            self.fill(Rect::new(rect.x, rect.bottom() - 1, rect.w, 1), look.wall_line);
        }
    }

    /// The berry in the cell `rect`: a round fruit with a leaf, or in high
    /// contrast a green disc with a white ring.
    fn berry(&mut self, rect: Rect) {
        let look = self.look;
        let size = rect.w;
        let radius = (size as f32 * 0.36).round() as i32;
        let (x, y) = (rect.x + size / 2, rect.y + size / 2 + i32::from(size >= 16));
        if let Some(glow) = look.glow {
            let blur = (size / 4).max(2);
            let fruit = Rect::new(x - radius, y - radius, 2 * radius, 2 * radius);
            self.canvas.shadow(fruit, radius, blur, glow, rect);
        }
        self.disc(x, y, radius, look.berry);
        if let Some(shine) = look.berry_shine {
            let shine_radius = (radius as f32 * 0.45).round() as i32;
            let offset = (radius as f32 * 0.35).round() as i32;
            self.disc(x - offset, y - offset, shine_radius, shine.covering(150));
        }
        if let Some(ring) = look.ring {
            let outer = Rect::new(x - radius - 1, y - radius - 1, 2 * radius + 2, 2 * radius + 2);
            self.ring(outer, radius + 1, self.viewport.line(2.0), ring);
        }
        if let Some(leaf) = look.leaf {
            self.leaf(x, y, radius, leaf);
        }
    }

    /// A leaf on the berry's shoulder: a slanted diamond.
    fn leaf(&mut self, x: i32, y: i32, radius: i32, color: Colour) {
        let (long, short) = (radius as f32 * 0.5, radius as f32 * 0.24);
        let center = (x as f32 + radius as f32 * 0.35, y as f32 - radius as f32 * 0.8);
        let (sin, cos) = (-0.6f32).sin_cos();
        let corner = |along: f32, across: f32| {
            (center.0 + along * cos - across * sin, center.1 + along * sin + across * cos)
        };
        let corners =
            [corner(-long, 0.0), corner(0.0, -short), corner(long, 0.0), corner(0.0, short)];
        self.canvas.shape(&corners, color);
    }

    /// The snake as a chain of rounded cells joined into one body, the
    /// head leading and the tail following as they glide.
    fn snake(&mut self, game: &Game, field: Field, glide: f32) {
        let look = self.look;
        let nodes = snake_nodes(game, field, glide);
        let size = field.cell;
        let inset = (size / 10).max(2);
        let body = size - 2 * inset;
        let radius = (size as f32 * 0.32).round() as i32;
        let last = nodes.len() - 1;
        for at in (0..nodes.len()).rev() {
            let (x, y) = nodes[at];
            let color = shade(&look, at, last);
            if let Some(&(ahead_x, ahead_y)) = at.checked_sub(1).map(|ahead| &nodes[ahead]) {
                let near = (ahead_x - x).abs().max((ahead_y - y).abs()) <= size
                    && (ahead_x == x || ahead_y == y);
                if near {
                    let (left, top) = (x.min(ahead_x) + size / 2, y.min(ahead_y) + size / 2);
                    let bridge = if ahead_y == y {
                        Rect::new(left, y + inset, (ahead_x - x).abs(), body)
                    } else {
                        Rect::new(x + inset, top, body, (ahead_y - y).abs())
                    };
                    self.fill(bridge, color);
                }
            }
            let piece = Rect::new(x + inset, y + inset, body, body);
            self.rounded(piece, if at == 0 { radius + 2 } else { radius }, color);
            if let Some(seam) = look.seams.filter(|_| at > 0) {
                self.ring(piece, radius, self.viewport.line(2.0), seam);
            }
        }
        self.eyes(game.heading(), nodes[0], size);
    }

    /// The head's two eyes, facing the way the snake goes.
    fn eyes(&mut self, heading: Direction, head: (i32, i32), size: i32) {
        let look = self.look;
        let (across, down) = heading.delta();
        let middle = (head.0 + size / 2, head.1 + size / 2);
        let forward = (size as f32 * 0.14).round() as i32;
        let aside = (size as f32 * 0.19).round() as i32;
        let radius = ((size as f32 * 0.1).round() as i32).max(2);
        for side in [-1, 1] {
            let x = middle.0 + across * forward + down.abs() * side * aside;
            let y = middle.1 + down * forward + across.abs() * side * aside;
            self.disc(x, y, radius, look.eye);
            if let Some(shine) = look.eye_shine {
                let small = ((radius as f32 * 0.4).round() as i32).max(1);
                self.disc(x + across * radius / 3 - 1, y + down * radius / 3 - 1, small, shine);
            }
        }
    }

    /// A card over the board, with the board dimmed under it where the
    /// scheme dims it.
    fn card(&mut self, card: &Card) {
        let viewport = self.viewport;
        let look = self.look;
        let strip = viewport.px(STRIP_HEIGHT);
        let area = Rect::new(0, strip, viewport.width, viewport.height - strip);
        if let Some(scrim) = look.scrim {
            self.fill(area, scrim);
        }
        let layout = card_layout(viewport, card);
        let radius = viewport.px(6);
        if let Some(shadow) = look.card_shadow {
            self.canvas.shadow(layout.card, radius, viewport.px(14), shadow, area);
        }
        self.rounded(layout.card, radius, look.ground);
        let border = if look.whole_colors_only { viewport.line(2.0) } else { viewport.line(1.0) };
        self.ring(layout.card, radius, border, look.border);
        let heading = self.face(210, 600);
        self.centered(layout.title, heading, &card.title, look.heading);
        let text = self.face(TEXT, Face::PLAIN);
        self.centered(layout.line, text, &card.line, look.muted);
        if let (Some(rect), Some(score)) = (layout.score, card.score) {
            let big = self.face(TITLE, 600);
            self.centered(rect, big, &grouped(score), look.text);
        }
        if let Some(rect) = layout.badge {
            self.badge(rect);
        }
        for (at, (rect, name)) in layout.buttons.iter().zip(&card.buttons).enumerate() {
            self.button(*rect, name, at == 0, false);
        }
    }

    /// The "New best" badge, as wide as its words and centered in `rect`.
    fn badge(&mut self, rect: Rect) {
        let look = self.look;
        let face = self.face(SMALL, 700);
        let width = self.letters.width(face, "New best") + 2 * self.viewport.px(10);
        let badge = Rect::new(rect.x + (rect.w - width) / 2, rect.y, width, rect.h);
        self.rounded(badge, rect.h / 2, look.ok_soft);
        self.ring(badge, rect.h / 2, self.viewport.line(1.0), look.ok);
        self.centered(badge, face, "New best", look.ok);
    }

    /// A button, the default one in the accent gradient, with the keyboard
    /// focus ring if it has it.
    fn button(&mut self, rect: Rect, name: &str, default: bool, focused: bool) {
        let look = self.look;
        let viewport = self.viewport;
        let (stops, outline, words) = if default {
            (look.default_button, look.default_outline, look.default_text)
        } else {
            (look.button, look.button_outline, look.text)
        };
        self.rounded(rect, viewport.px(3), outline);
        let inner = rect.grown(-viewport.line(1.0));
        let radius = (viewport.px(3) - viewport.line(1.0)).max(0);
        if look.whole_colors_only {
            self.rounded(inner, radius, stops[0]);
        } else {
            self.canvas.round(inner, all_round(radius), |y| button_color(&stops, inner, y));
            if let Some(sheen) = look.button_sheen {
                self.ring(inner, radius, viewport.line(1.0), sheen);
            }
        }
        let face = self.face(TEXT, Face::PLAIN);
        self.centered(rect, face, name, words);
        if focused {
            let ring = rect.grown(viewport.px(3));
            self.ring(ring, viewport.px(5), viewport.line(2.0), look.focus);
        }
    }

    /// The menu: the title with its small snake, the options, the best
    /// score for them, the two buttons and a hint.
    fn menu(&mut self, play: &Play) {
        let look = self.look;
        let viewport = self.viewport;
        let layout = MenuLayout::new(viewport, &play.menu_rows());
        let whole = self.canvas.rect();
        self.fill(whole, look.ground);
        self.menu_title(layout.top);
        let radius = viewport.px(6);
        self.rounded(layout.box_rect, radius, look.pane);
        self.ring(layout.box_rect, radius, viewport.line(1.0), look.border);
        let specs = play.menu_rows();
        for (row, spec) in layout.rows.iter().zip(&specs) {
            self.menu_row(row, spec, play.focus() == row.row);
        }
        self.menu_best(&layout, play.best_for_choices());
        self.button(layout.play, "Play", true, play.focus() == Row::Play);
        self.button(layout.quit, "Quit", false, play.focus() == Row::Quit);
        let hint = self.face(SMALL, Face::PLAIN);
        let line = Rect::new(0, layout.hint_y, viewport.width, viewport.px(MENU_HINT_HEIGHT));
        let words = "Up and Down choose a row, Left and Right change it, Enter plays";
        let room = Rect { x: viewport.px(12), w: viewport.width - 2 * viewport.px(12), ..line };
        self.centered(room, hint, words, look.muted);
    }

    fn menu_title(&mut self, top: i32) {
        let viewport = self.viewport;
        let look = self.look;
        let face = self.face(TITLE, 600);
        let words_width = self.letters.width(face, "Meander");
        let logo_width = viewport.px(120);
        let group = logo_width + viewport.px(12) + words_width;
        let x = (viewport.width - group) / 2;
        self.logo(x, top);
        let at = x + logo_width + viewport.px(12);
        self.line(at, top, viewport.px(MENU_TITLE_HEIGHT), face, "Meander", look.text);
    }

    /// The small snake beside the title, on a canvas of 120 by 44 units
    /// whose corner is (`x`, `y`).
    fn logo(&mut self, x: i32, y: i32) {
        let look = self.look;
        let scale = self.viewport.scale;
        let u = |units: f32| (units * scale).round() as i32;
        let points: [(f32, f32); 10] = [
            (4.0, 30.0),
            (20.0, 30.0),
            (20.0, 14.0),
            (40.0, 14.0),
            (40.0, 30.0),
            (60.0, 30.0),
            (60.0, 14.0),
            (80.0, 14.0),
            (80.0, 30.0),
            (100.0, 30.0),
        ];
        for pair in points.windows(2) {
            let ((from_x, from_y), (to_x, to_y)) = (pair[0], pair[1]);
            let left = u(from_x.min(to_x) - 4.5);
            let top = u(from_y.min(to_y) - 4.5);
            let right = u(from_x.max(to_x) + 4.5);
            let bottom = u(from_y.max(to_y) + 4.5);
            let share = ((from_x + to_x) / 2.0 / 120.0 * 255.0) as u8;
            let color = look.tail.towards(look.head, share);
            self.fill(Rect::new(x + left, y + top, right - left, bottom - top), color);
        }
        self.disc(x + u(104.0), y + u(30.0), u(7.0), look.head);
        let eye = u(2.0).max(1);
        self.disc(x + u(107.0), y + u(27.0), eye, look.eye);
        self.disc(x + u(107.0), y + u(33.0), eye, look.eye);
        self.disc(x + u(116.0), y + u(16.0), u(4.5), look.berry);
        if let Some(leaf) = look.leaf {
            self.fill(Rect::new(x + u(117.0), y + u(9.0), u(4.0), u(2.0)), leaf);
        }
    }

    fn menu_row(&mut self, row: &RowLayout, spec: &RowSpec, focused: bool) {
        let look = self.look;
        let viewport = self.viewport;
        let label = self.face(TEXT, Face::PLAIN);
        let name = spec.row.label();
        let at = row.label_right - self.letters.width(label, name);
        self.line(at, row.area.y, row.area.h, label, name, look.muted);
        if is_segments(spec.row) {
            self.segments(row, spec);
        } else {
            self.radios(row, spec);
        }
        if focused {
            let ring = row.area.grown(viewport.px(5));
            self.ring(ring, viewport.px(4), viewport.line(2.0), look.focus);
        }
    }

    /// A row of radio buttons with their names.
    fn radios(&mut self, row: &RowLayout, spec: &RowSpec) {
        let look = self.look;
        let viewport = self.viewport;
        let diameter = viewport.px(RADIO_DIAMETER);
        let face = self.face(TEXT, Face::PLAIN);
        for (at, (slot, name)) in row.choices.iter().zip(&spec.choices).enumerate() {
            let circle = Rect::new(slot.x, slot.y + (slot.h - diameter) / 2, diameter, diameter);
            let well = if look.whole_colors_only {
                look.sunken
            } else {
                look.sunken.towards(look.ground, 128)
            };
            self.rounded(circle, diameter / 2, well);
            self.ring(circle, diameter / 2, viewport.line(1.0), look.control);
            if at == spec.selected {
                let dot = viewport.px(6) / 2;
                self.disc(circle.x + diameter / 2, circle.y + diameter / 2, dot, look.accent);
            }
            let text_x = slot.x + viewport.px(RADIO_DIAMETER + RADIO_TEXT_GAP);
            self.line(text_x, slot.y, slot.h, face, name, look.text);
        }
    }

    /// A row of segments joined into one control, the chosen one filled.
    fn segments(&mut self, row: &RowLayout, spec: &RowSpec) {
        let look = self.look;
        let viewport = self.viewport;
        let radius = viewport.px(4);
        let line = viewport.line(1.0);
        self.rounded(row.area, radius, look.control);
        self.rounded(row.area.grown(-line), (radius - line).max(0), look.ground);
        let last = row.choices.len() - 1;
        for (at, (slot, name)) in row.choices.iter().zip(&spec.choices).enumerate() {
            let chosen = at == spec.selected;
            let inside = Rect::new(slot.x, slot.y + line, slot.w, slot.h - 2 * line);
            if chosen {
                let inset = Rect::new(
                    inside.x + if at == 0 { line } else { 0 },
                    inside.y,
                    inside.w - if at == 0 { line } else { 0 } - if at == last { line } else { 0 },
                    inside.h,
                );
                self.segment_fill(inset, at == 0, at == last, radius - line, look.accent);
            } else if at > 0 && at != spec.selected + 1 {
                self.fill(Rect::new(slot.x, slot.y + line, line, slot.h - 2 * line), look.border);
            }
            let (weight, color) =
                if chosen { (700, look.on_accent) } else { (Face::PLAIN, look.text) };
            let face = self.face(TEXT, weight);
            self.centered(*slot, face, name, color);
        }
    }

    /// Fills a segment, rounding the corners it shares with the control.
    fn segment_fill(&mut self, rect: Rect, first: bool, last: bool, radius: i32, color: Colour) {
        if self.look.whole_colors_only {
            self.fill(rect, color);
            return;
        }
        let corners = [
            if first { radius } else { 0 },
            if last { radius } else { 0 },
            if last { radius } else { 0 },
            if first { radius } else { 0 },
        ];
        self.canvas.round(rect, corners, |_| color);
    }

    /// "Best for these choices" and the score, centered.
    fn menu_best(&mut self, layout: &MenuLayout, best: u32) {
        let look = self.look;
        let viewport = self.viewport;
        let label = self.face(140, Face::PLAIN);
        let number = self.face(170, 600);
        let words = "Best for these choices";
        let score = grouped(best);
        let gap = viewport.px(6);
        let width = self.letters.width(label, words) + gap + self.letters.width(number, &score);
        let x = (viewport.width - width) / 2;
        let height = viewport.px(MENU_BEST_HEIGHT);
        let after = self.line(x, layout.best_y, height, label, words, look.muted);
        self.line(after + gap, layout.best_y, height, number, &score, look.text);
    }
}

/// The columns row `y` of a box with round corners covers, from its
/// first to one past its last, or `None` above and below the box.
fn row_span(rect: Rect, radius: i32, y: i32) -> Option<(i32, i32)> {
    if y < rect.y || y >= rect.bottom() {
        return None;
    }
    let radius = radius.min(rect.w / 2).min(rect.h / 2).max(0);
    let from_edge = (y - rect.y).min(rect.bottom() - 1 - y);
    if from_edge >= radius {
        return Some((rect.x, rect.right()));
    }
    // The row's middle is `down` above the corner circle's middle row.
    let down = radius as f32 - (from_edge as f32 + 0.5);
    let across = ((radius * radius) as f32 - down * down).max(0.0).sqrt();
    let inset = (radius as f32 - across).round() as i32;
    Some((rect.x + inset, rect.right() - inset))
}

/// A button's color on row `y`: the first two stops over the top half,
/// the last two over the bottom half, as the approved controls shade.
fn button_color(stops: &[Colour; 4], rect: Rect, y: i32) -> Colour {
    let rows = (rect.h - 1).max(1);
    let through = ((y - rect.y) * 255 / rows).clamp(0, 255) as u8;
    if through < 128 {
        stops[0].towards(stops[1], through * 2)
    } else {
        stops[2].towards(stops[3], (through - 128) * 2)
    }
}

/// The color of the `at`th of `nodes` from the head, brightest at the head
/// and darker toward the tail.
fn shade(look: &Look, at: usize, last: usize) -> Colour {
    if last == 0 || look.head == look.tail {
        return look.head;
    }
    let through = (at as f32 / last as f32).powf(0.8);
    look.head.towards(look.tail, (through * 255.0).round() as u8)
}

/// The top left corners, in pixels, of the cells the snake's drawing is
/// made of, head first: the head is part of the way in from the cell
/// behind it, and the tail part of the way out of the cell it left, as
/// far as `glide` says. A move across the edge of a wrapping board
/// jumps instead of gliding out of the window's board.
fn snake_nodes(game: &Game, field: Field, glide: f32) -> Vec<(i32, i32)> {
    let cells: Vec<Cell> = game.snake().collect();
    let corner = |cell: Cell| {
        let rect = field.cell_rect(cell);
        (rect.x, rect.y)
    };
    let next_to = |a: Cell, b: Cell| (a.x - b.x).abs() + (a.y - b.y).abs() == 1;
    let behind = 1.0 - glide.clamp(0.0, 1.0);
    let mut nodes: Vec<(i32, i32)> = cells.iter().map(|&cell| corner(cell)).collect();
    if cells.len() > 1 && next_to(cells[0], cells[1]) {
        let (across, down) = (cells[0].x - cells[1].x, cells[0].y - cells[1].y);
        let back = (behind * field.cell as f32).round() as i32;
        nodes[0].0 -= across * back;
        nodes[0].1 -= down * back;
    }
    let tail = cells[cells.len() - 1];
    if let Some(left) = game.vacated().filter(|&left| next_to(left, tail)) {
        let (across, down) = (left.x - tail.x, left.y - tail.y);
        let out = (behind * field.cell as f32).round() as i32;
        let (x, y) = corner(tail);
        nodes.push((x + across * out, y + down * out));
    }
    nodes
}

/// A number with a comma between thousands, as the strip shows it.
fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::Instant;

    use game_kit::keys::Key;
    use game_kit::random::Random;
    use window_frame::letters::Fixed;

    use super::*;
    use crate::game::Direction;
    use crate::records::Records;

    const ALL_SCHEMES: [Scheme; 3] = [Scheme::Dark, Scheme::Light, Scheme::HighContrast];

    fn viewport(width: i32, height: i32) -> Viewport {
        Viewport { width, height, scale: 1.0 }
    }

    fn new_play() -> Play {
        Play::new(Random::seeded(5), Records::default())
    }

    fn press(play: &mut Play, key: Key, now: Instant) {
        play.key(key, now);
    }

    /// A game on the small board with a snake of four and a berry, set
    /// where the pixel tests expect them, and the clock running.
    fn small_game(now: Instant) -> Play {
        let mut play = new_play();
        press(&mut play, Key::UP, now);
        press(&mut play, Key::LEFT, now);
        press(&mut play, Key::ENTER, now);
        press(&mut play, Key::RIGHT, now);
        let game = play.game_mut().unwrap();
        let snake =
            [Cell { x: 6, y: 5 }, Cell { x: 5, y: 5 }, Cell { x: 4, y: 5 }, Cell { x: 3, y: 5 }];
        game.put_snake(&snake, Direction::Right);
        game.put_food(Cell { x: 12, y: 3 });
        play
    }

    /// A game on the Medium board with the clock running.
    fn medium_game(now: Instant) -> Play {
        let mut play = new_play();
        press(&mut play, Key::ENTER, now);
        press(&mut play, Key::RIGHT, now);
        play
    }

    fn maze_game(now: Instant) -> Play {
        let mut records = Records::default();
        records.reach_level(7);
        let mut play = Play::new(Random::seeded(5), records);
        for _ in 0..4 {
            press(&mut play, Key::UP, now);
        }
        press(&mut play, Key::RIGHT, now);
        press(&mut play, Key::DOWN, now);
        press(&mut play, Key::DOWN, now);
        for _ in 0..6 {
            press(&mut play, Key::RIGHT, now);
        }
        press(&mut play, Key::ENTER, now);
        press(&mut play, Key::RIGHT, now);
        play
    }

    fn crashed_game(now: Instant) -> Play {
        let mut play = medium_game(now);
        press(&mut play, Key::UP, now);
        for _ in 0..40 {
            if let Some(due) = play.due() {
                play.advance(due);
            }
        }
        play
    }

    struct Frame {
        width: i32,
        height: i32,
        pixels: Vec<u8>,
    }

    impl Frame {
        fn new(width: i32, height: i32) -> Frame {
            Frame { width, height, pixels: vec![0; (width * height) as usize * 4] }
        }

        /// Draws `play` in `scheme` at `scale`, and returns what changed.
        fn draw(
            &mut self,
            play: &Play,
            scheme: Scheme,
            scale: f32,
            glide: f32,
            change: Change,
        ) -> Vec<Rect> {
            let fixed = Fixed::new();
            let view = View { scheme, scale, letters: &fixed };
            let rect = Rect::new(0, 0, self.width, self.height);
            paint(&mut Canvas::over(rect, &mut self.pixels), &view, play, glide, change)
        }

        fn drawn(play: &Play, scheme: Scheme, size: (i32, i32), glide: f32) -> Frame {
            let mut frame = Frame::new(size.0, size.1);
            frame.draw(play, scheme, 1.0, glide, Change::Everything);
            frame
        }

        fn at(&self, x: i32, y: i32) -> [u8; 4] {
            let at = ((y * self.width + x) * 4) as usize;
            let [blue, green, red, cover] = self.pixels[at..at + 4] else { unreachable!() };
            [red, green, blue, cover]
        }

        fn rgb(&self, x: i32, y: i32) -> [u8; 3] {
            let [red, green, blue, _] = self.at(x, y);
            [red, green, blue]
        }
    }

    fn rgb_of(color: Colour) -> [u8; 3] {
        [color.red, color.green, color.blue]
    }

    fn middle(rect: Rect) -> (i32, i32) {
        (rect.x + rect.w / 2, rect.y + rect.h / 2)
    }

    #[test]
    fn a_small_boards_pixels_are_the_schemes_colors_at_chosen_points() {
        let size = LEAST_SIZE;
        for scheme in ALL_SCHEMES {
            let look = Look::of(scheme);
            let play = small_game(Instant::now());
            let frame = Frame::drawn(&play, scheme, size, 1.0);
            let game = play.game().unwrap();
            let field = Field::of(viewport(size.0, size.1), game);
            let at = |cell: Cell| {
                let rect = field.cell_rect(cell);
                (rect.x + 1, rect.y + 1)
            };
            let (x, y) = at(Cell { x: 0, y: 0 });
            assert_eq!(frame.rgb(x, y), rgb_of(look.floor), "{scheme:?} floor");
            let (x, y) = at(Cell { x: 1, y: 0 });
            assert_eq!(
                frame.rgb(x, y),
                rgb_of(look.check.unwrap_or(look.floor)),
                "{scheme:?} check"
            );
            for (index, cell) in game.snake().enumerate() {
                let (x, y) = middle(field.cell_rect(cell));
                let expected = shade(&look, index, 3);
                assert_eq!(frame.rgb(x, y), rgb_of(expected), "{scheme:?} snake cell {index}");
            }
            let food = field.cell_rect(game.food().unwrap());
            let (x, y) = (food.x + food.w / 2, food.y + food.h / 2 + 1);
            assert_eq!(frame.rgb(x, y), rgb_of(look.berry), "{scheme:?} berry");
            assert_eq!(frame.rgb(2, 2), rgb_of(look.pane), "{scheme:?} strip");
            assert_eq!(frame.rgb(2, size.1 - 3), rgb_of(look.ground), "{scheme:?} ground");
            assert_eq!(frame.at(2, 2)[3], 255);
        }
    }

    #[test]
    fn walls_are_drawn_with_a_light_top_edge_and_the_maze_is_walled_all_round() {
        for scheme in ALL_SCHEMES {
            let look = Look::of(scheme);
            let play = maze_game(Instant::now());
            let size = INITIAL_SIZE;
            let frame = Frame::drawn(&play, scheme, size, 1.0);
            let field = Field::of(viewport(size.0, size.1), play.game().unwrap());
            let corner = field.cell_rect(Cell { x: 0, y: 0 });
            let top_row = frame.rgb(corner.x + 3, corner.y);
            assert_eq!(top_row, rgb_of(look.wall_light.unwrap_or(look.wall[0])), "{scheme:?}");
            let foot = field.cell_rect(Cell { x: 0, y: 19 });
            assert_eq!(
                frame.rgb(foot.x + 3, foot.bottom() - 1),
                rgb_of(look.wall_line),
                "{scheme:?}"
            );
            let inside = field.cell_rect(Cell { x: 1, y: 1 });
            assert_eq!(frame.rgb(inside.x + 1, inside.y + 1), rgb_of(look.floor), "{scheme:?}");
        }
    }

    fn palette(scheme: Scheme) -> HashSet<[u8; 3]> {
        Look::of(scheme).all().into_iter().map(rgb_of).collect()
    }

    #[test]
    fn high_contrast_uses_whole_colors_only_on_every_screen() {
        let now = Instant::now();
        let mut paused = medium_game(now);
        paused.focus_lost();
        let screens = [
            ("menu", new_play()),
            ("classic", small_game(now)),
            ("maze", maze_game(now)),
            ("paused", paused),
            ("over", crashed_game(now)),
        ];
        let allowed = palette(Scheme::HighContrast);
        for (name, play) in &screens {
            for scale in [1.0, 1.25, 2.0] {
                let size = ((700.0 * scale) as i32, (560.0 * scale) as i32);
                let mut frame = Frame::new(size.0, size.1);
                frame.draw(play, Scheme::HighContrast, scale, 0.4, Change::Everything);
                for y in 0..size.1 {
                    for x in 0..size.0 {
                        let [red, green, blue, cover] = frame.at(x, y);
                        assert_eq!(cover, 255, "{name} at {scale}: ({x}, {y}) is not whole");
                        assert!(
                            allowed.contains(&[red, green, blue]),
                            "{name} at {scale}: ({x}, {y}) is {red} {green} {blue}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn high_contrast_regions_hold_whole_colors_too() {
        let now = Instant::now();
        let mut play = medium_game(now);
        let size = INITIAL_SIZE;
        let mut frame = Frame::drawn(&play, Scheme::HighContrast, size, 1.0);
        play.advance(play.due().unwrap());
        frame.draw(&play, Scheme::HighContrast, 1.0, 0.3, Change::Move);
        frame.draw(&play, Scheme::HighContrast, 1.0, 0.7, Change::Glide);
        let allowed = palette(Scheme::HighContrast);
        for y in 0..size.1 {
            for x in 0..size.0 {
                assert!(allowed.contains(&frame.rgb(x, y)) && frame.at(x, y)[3] == 255);
            }
        }
    }

    #[test]
    fn cells_are_whole_pixels_of_ten_or_more_at_every_size_and_scale() {
        let boards = [(20, 14), (28, 20), (40, 28)];
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for width in [480, 600, 700, 900, 1400] {
                for height in [440, 560, 700, 1000] {
                    let view = Viewport {
                        width: (width as f32 * scale) as i32,
                        height: (height as f32 * scale) as i32,
                        scale,
                    };
                    for (cols, rows) in boards {
                        let field = Field::new(view, cols, rows);
                        assert!(field.cell >= LEAST_CELL);
                        assert_eq!(field.board.w, field.cell * cols);
                        assert_eq!(field.board.h, field.cell * rows);
                        let left = field.board.x;
                        let right = view.width - field.board.right();
                        assert!((left - right).abs() <= 1, "centered across at {view:?}");
                        let strip = view.strip().h;
                        assert!(field.board.y >= strip);
                        assert!(field.board.bottom() <= view.height, "{view:?} {cols}x{rows}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_window_opens_with_cells_of_24_units_for_a_medium_board() {
        let field = Field::new(viewport(INITIAL_SIZE.0, INITIAL_SIZE.1), 28, 20);
        assert_eq!(field.cell, 24);
        assert_eq!(field.board, Rect::new(14, 44 + 18, 672, 480));
        let doubled = Viewport { width: 1400, height: 1120, scale: 2.0 };
        assert_eq!(Field::new(doubled, 28, 20).cell, 48);
    }

    #[test]
    fn the_least_size_holds_the_largest_board_and_the_menu() {
        let view = viewport(LEAST_SIZE.0, LEAST_SIZE.1);
        let field = Field::new(view, 40, 28);
        assert!(field.cell >= LEAST_CELL);
        assert!(field.board.right() <= view.width && field.board.bottom() <= view.height);
        let play = new_play();
        let layout = MenuLayout::new(view, &play.menu_rows());
        assert!(layout.box_rect.x >= 0 && layout.box_rect.right() <= view.width);
        assert!(layout.top >= 0);
        assert!(layout.hint_y + 16 <= view.height);
    }

    /// Whether every pixel that differs between `before` and `after` lies
    /// in one of `changed`.
    fn changes_lie_in(before: &Frame, after: &Frame, changed: &[Rect]) -> bool {
        (0..after.height).all(|y| {
            (0..after.width).all(|x| {
                before.at(x, y) == after.at(x, y) || changed.iter().any(|rect| rect.contains(x, y))
            })
        })
    }

    fn assert_same(a: &Frame, b: &Frame, what: &str) {
        for y in 0..a.height {
            for x in 0..a.width {
                assert_eq!(a.at(x, y), b.at(x, y), "{what}: pixel ({x}, {y})");
            }
        }
    }

    /// A move and the glide after it, drawn as regions on top of the frame
    /// before, give the same pixels as a full drawing, and the rectangles
    /// returned hold every pixel that changed.
    fn check_regions(mut play: Play, scheme: Scheme) {
        let size = INITIAL_SIZE;
        let mut frame = Frame::drawn(&play, scheme, size, 1.0);
        let before = Frame::drawn(&play, scheme, size, 1.0);
        let due = play.due().unwrap();
        assert_eq!(play.advance(due), crate::play::Advance::Moved);

        let moved = frame.draw(&play, scheme, 1.0, 0.0, Change::Move);
        assert_same(&frame, &Frame::drawn(&play, scheme, size, 0.0), "after a move");
        assert!(changes_lie_in(&before, &frame, &moved), "a move, {scheme:?}");

        for glide in [0.25, 0.5, 1.0] {
            let earlier = Frame { pixels: frame.pixels.clone(), ..frame };
            let glided = frame.draw(&play, scheme, 1.0, glide, Change::Glide);
            assert_same(&frame, &Frame::drawn(&play, scheme, size, glide), "a glide");
            assert!(changes_lie_in(&earlier, &frame, &glided), "a glide, {scheme:?}");
        }
    }

    #[test]
    fn a_move_and_a_glide_redraw_what_a_full_drawing_would_show() {
        for scheme in ALL_SCHEMES {
            check_regions(medium_game(Instant::now()), scheme);
        }
    }

    #[test]
    fn regions_match_a_full_drawing_in_a_maze_and_on_a_turn() {
        let now = Instant::now();
        for scheme in ALL_SCHEMES {
            check_regions(maze_game(now), scheme);
            let mut turning = medium_game(now);
            let game = turning.game_mut().unwrap();
            let head = game.head();
            let snake = [
                head,
                Cell { x: head.x - 1, ..head },
                Cell { x: head.x - 1, y: head.y + 1 },
                Cell { x: head.x - 2, y: head.y + 1 },
            ];
            game.put_snake(&snake, Direction::Right);
            turning.key(Key::UP, now);
            check_regions(turning, scheme);
        }
    }

    #[test]
    fn a_move_across_a_wrapping_edge_jumps_and_still_matches_a_full_drawing() {
        let now = Instant::now();
        let mut play = new_play();
        // Edges row, then Wrap-around.
        for key in [Key::UP, Key::UP, Key::RIGHT, Key::DOWN, Key::DOWN, Key::ENTER, Key::RIGHT] {
            press(&mut play, key, now);
        }
        let game = play.game_mut().unwrap();
        let snake = [
            Cell { x: 27, y: 10 },
            Cell { x: 26, y: 10 },
            Cell { x: 25, y: 10 },
            Cell { x: 24, y: 10 },
        ];
        game.put_snake(&snake, Direction::Right);
        game.put_food(Cell { x: 3, y: 3 });
        check_regions(play, Scheme::Dark);
    }

    #[test]
    fn the_head_glides_in_over_a_move() {
        let now = Instant::now();
        let mut play = medium_game(now);
        play.advance(play.due().unwrap());
        let size = INITIAL_SIZE;
        let game = play.game().unwrap();
        let field = Field::of(viewport(size.0, size.1), game);
        let head = field.cell_rect(game.head());
        let look = Look::of(Scheme::HighContrast);
        let leading = (head.right() - 5, head.y + head.h / 2);
        let start = Frame::drawn(&play, Scheme::HighContrast, size, 0.0);
        let end = Frame::drawn(&play, Scheme::HighContrast, size, 1.0);
        assert_eq!(start.rgb(leading.0, leading.1), rgb_of(look.floor));
        assert_eq!(end.rgb(leading.0, leading.1), rgb_of(look.head));
    }

    #[test]
    fn the_tail_glides_out_over_a_move() {
        let now = Instant::now();
        let mut play = medium_game(now);
        play.advance(play.due().unwrap());
        let size = INITIAL_SIZE;
        let game = play.game().unwrap();
        let field = Field::of(viewport(size.0, size.1), game);
        let left = field.cell_rect(game.vacated().unwrap());
        let probe = (left.x + 8, left.y + left.h / 2);
        let look = Look::of(Scheme::HighContrast);
        let start = Frame::drawn(&play, Scheme::HighContrast, size, 0.0);
        let end = Frame::drawn(&play, Scheme::HighContrast, size, 1.0);
        assert_eq!(start.rgb(probe.0, probe.1), rgb_of(look.head));
        assert_eq!(end.rgb(probe.0, probe.1), rgb_of(look.floor));
    }

    #[test]
    fn the_edge_is_solid_for_walls_and_dashed_for_wrap_around() {
        let now = Instant::now();
        let size = INITIAL_SIZE;
        let look = Look::of(Scheme::HighContrast);
        let edge_pixels = |play: &Play| {
            let frame = Frame::drawn(play, Scheme::HighContrast, size, 1.0);
            let field = Field::of(viewport(size.0, size.1), play.game().unwrap());
            let y = field.board.y - 1;
            let lit = (field.board.x..field.board.right())
                .filter(|&x| frame.rgb(x, y) == rgb_of(look.edge))
                .count();
            (lit, field.board.w as usize)
        };
        let (lit, all) = edge_pixels(&medium_game(now));
        assert_eq!(lit, all);
        let mut wrapping = new_play();
        for key in [Key::UP, Key::UP, Key::RIGHT, Key::DOWN, Key::DOWN, Key::ENTER, Key::RIGHT] {
            press(&mut wrapping, key, now);
        }
        let (lit, all) = edge_pixels(&wrapping);
        assert!(lit > all / 3 && lit < all * 3 / 4, "{lit} of {all}");
    }

    #[test]
    fn a_pause_dims_the_board_where_the_scheme_dims_it() {
        let now = Instant::now();
        let mut play = medium_game(now);
        let size = INITIAL_SIZE;
        let playing = Frame::drawn(&play, Scheme::Dark, size, 1.0);
        play.focus_lost();
        let paused = Frame::drawn(&play, Scheme::Dark, size, 1.0);
        assert_ne!(playing.rgb(30, 80), paused.rgb(30, 80));
        let hc_playing = Frame::drawn(&medium_game(now), Scheme::HighContrast, size, 1.0);
        let hc_paused = Frame::drawn(&play, Scheme::HighContrast, size, 1.0);
        assert_eq!(hc_playing.rgb(30, 80), hc_paused.rgb(30, 80));
    }

    #[test]
    fn the_menu_hit_test_finds_each_choice_and_button() {
        let view = viewport(INITIAL_SIZE.0, INITIAL_SIZE.1);
        let play = new_play();
        let specs = play.menu_rows();
        let layout = MenuLayout::new(view, &specs);
        for spec in &specs {
            for index in 0..spec.choices.len() {
                let rect = layout.choice(spec.row, index).unwrap();
                assert_eq!(layout.hit(middle(rect)), Some((spec.row, index)));
            }
        }
        assert_eq!(layout.hit(middle(layout.play_button())), Some((Row::Play, 0)));
        assert_eq!(layout.hit(middle(layout.quit_button())), Some((Row::Quit, 0)));
        assert_eq!(layout.hit((0, 0)), None);
        assert_eq!(layout.hit((view.width - 1, view.height - 1)), None);
    }

    #[test]
    fn the_menu_layout_holds_together_at_every_scale() {
        let play = new_play();
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let view = Viewport {
                width: (LEAST_SIZE.0 as f32 * scale) as i32,
                height: (LEAST_SIZE.1 as f32 * scale) as i32,
                scale,
            };
            let layout = MenuLayout::new(view, &play.menu_rows());
            let rows: Vec<&RowLayout> = layout.rows.iter().collect();
            assert!(rows.windows(2).all(|pair| pair[0].area.bottom() < pair[1].area.y));
            assert!(layout.play.right() < layout.quit.x);
            assert!(layout.box_rect.bottom() < layout.play.y);
            for row in rows {
                assert!(row.choices.windows(2).all(|pair| pair[0].right() == pair[1].x));
                assert!(row.area.right() <= layout.box_rect.right());
            }
        }
    }

    #[test]
    fn the_menu_draws_a_focus_ring_on_the_focused_row_only() {
        let now = Instant::now();
        let size = INITIAL_SIZE;
        let look = Look::of(Scheme::HighContrast);
        let mut play = new_play();
        press(&mut play, Key::UP, now);
        press(&mut play, Key::UP, now);
        press(&mut play, Key::UP, now);
        let frame = Frame::drawn(&play, Scheme::HighContrast, size, 1.0);
        let layout = MenuLayout::new(viewport(size.0, size.1), &play.menu_rows());
        let speed = layout.choice(Row::Speed, 0).unwrap();
        let edges = layout.choice(Row::Edges, 0).unwrap();
        let ring_x = speed.x - 4;
        assert_eq!(frame.rgb(ring_x, speed.y + speed.h / 2), rgb_of(look.focus));
        assert_ne!(frame.rgb(edges.x - 4, edges.y + edges.h / 2), rgb_of(look.focus));
    }

    #[test]
    fn the_menu_marks_the_chosen_radio_button_with_a_dot() {
        let size = INITIAL_SIZE;
        let look = Look::of(Scheme::HighContrast);
        let play = new_play();
        let frame = Frame::drawn(&play, Scheme::HighContrast, size, 1.0);
        let layout = MenuLayout::new(viewport(size.0, size.1), &play.menu_rows());
        let dot_at = |index: usize| {
            let slot = layout.choice(Row::Speed, index).unwrap();
            frame.rgb(slot.x + 6, slot.y + slot.h / 2)
        };
        assert_eq!(dot_at(1), rgb_of(look.accent));
        assert_ne!(dot_at(0), rgb_of(look.accent));
        assert_ne!(dot_at(2), rgb_of(look.accent));
    }

    #[test]
    fn card_buttons_lie_inside_the_card_whatever_the_letters() {
        let now = Instant::now();
        let view = viewport(INITIAL_SIZE.0, INITIAL_SIZE.1);
        let play = crashed_game(now);
        let card = play.card().unwrap();
        let layout = card_layout(view, &card);
        assert_eq!(layout.buttons.len(), 2);
        assert_eq!(layout.buttons[0].y, layout.buttons[1].y);
        assert!(layout.buttons[0].right() < layout.buttons[1].x);
        for button in &layout.buttons {
            assert!(layout.card.contains(button.x, button.y));
            assert!(layout.card.contains(button.right() - 1, button.bottom() - 1));
        }
        assert_eq!(layout.badge.is_some(), card.new_best);
        assert!(layout.score.unwrap().bottom() <= layout.buttons[0].y);
        assert_eq!(card_buttons(view, &card), layout.buttons);
    }

    #[test]
    fn the_paused_card_has_no_buttons() {
        let view = viewport(INITIAL_SIZE.0, INITIAL_SIZE.1);
        let mut play = medium_game(Instant::now());
        play.focus_lost();
        assert!(card_buttons(view, &play.card().unwrap()).is_empty());
    }

    #[test]
    fn numbers_have_a_comma_between_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(470), "470");
        assert_eq!(grouped(1000), "1,000");
        assert_eq!(grouped(1460), "1,460");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn berry_and_snake_differ_by_shape_not_only_color() {
        // The berry is round: its corner pixel shows the floor while its
        // middle shows the berry. The snake's cells are squarer.
        let now = Instant::now();
        let play = small_game(now);
        let size = LEAST_SIZE;
        let frame = Frame::drawn(&play, Scheme::HighContrast, size, 1.0);
        let game = play.game().unwrap();
        let field = Field::of(viewport(size.0, size.1), game);
        let food = field.cell_rect(game.food().unwrap());
        let look = Look::of(Scheme::HighContrast);
        assert_eq!(frame.rgb(food.x + 3, food.y + 3), rgb_of(look.floor));
    }
}
