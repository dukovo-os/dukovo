// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a window shows, drawn into its pixels: the row of tabs, a
//! tab's screen with its cursor and selection, and the bar that shows
//! how far back the view is.
//!
//! Places are in window units and are turned into the screen's pixels
//! here ([`Scale`]), so that every edge is on a whole pixel at any
//! scale; text is drawn at the size it has on the screen and is never
//! a scaled picture. Nothing here knows the window server: the window
//! says what shows ([`Tabs`], [`Grid`]) and sends the pixels.
//!
//! The row of tabs lies in the shared title bar's rows, where what is
//! not a tab is left see-through, so that the bar the window server
//! draws under it shows between the tabs (ADRs 0861 and 0862); or, when
//! the window server keeps the bar to itself, in a row of the
//! terminal's own with its own ground.

use std::ops::Range;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::{Cell as Shown, Flags};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::CursorShape;
use window_frame::canvas::{Line as Stroke, Radii, all_round};
use window_frame::{Canvas, Colour, Rect};
use window_protocols::title_bar::Scheme;

use crate::strip::{self, Laid, Part, Span};
use crate::tab::{Heard, Mark};
use crate::text::{Cell, Face, Ink, Letters};
use crate::{boxes, palette};

/// The size of a tab's text, in window units, until its person changes
/// it.
pub const TEXT: f32 = 14.0;

/// The size of a tab's name.
pub const NAME: f32 = 13.0;

/// The ground beside a tab's text, left and right, and above and
/// beneath it.
pub const BESIDE: i32 = 12;
/// See [`BESIDE`].
pub const ABOVE: i32 = 10;

/// How wide the bar that shows how far back the view is is: it lies in
/// the ground right of the text.
pub const SCROLL: i32 = BESIDE;

/// The least a scroll bar's thumb is high.
pub const THUMB_LEAST: i32 = 24;

/// Where a tab's top is in the rows the row of tabs lies in, and how
/// high a tab behind is. The tab in front reaches the rows' end.
pub const TAB_TOP: i32 = 6;
/// See [`TAB_TOP`].
pub const TAB_HIGH: i32 = 28;

/// How high a row of the terminal's own is, its line beneath it
/// included, and how far from the window's left edge its tabs start.
pub const OWN_ROW: i32 = 35;
/// See [`OWN_ROW`].
pub const OWN_LEFT: i32 = 8;

/// How far a tab that is carried is lifted.
pub const LIFT: i32 = 3;

/// A tab's round corners.
const ROUND: i32 = 6;

const CURSOR: Colour = palette::TEXT;
const CURSOR_AWAY: Colour = Colour::rgb(0x8E_9DB0);
const ROW_GROUND: Colour = Colour::rgb(0x10_1B2B);
const ROW_LINE: Colour = Colour::rgb(0x2F_4566);
const EDGE: Colour = Colour::rgb(0xA0_CDFF);
const SIGN: Colour = Colour::rgb(0xD5_E2F2);
const SIGN_AWAY: Colour = Colour::rgb(0x8E_9DB0);
const SIGN_OFF: Colour = Colour::rgb(0x6F_819A);
const NEW_TEXT: Colour = Colour::rgb(0x6C_B2FF);
const BELL: Colour = Colour::rgb(0xFF_D166);
/// The line around a tab in a light title bar, and around the tab in
/// front and the one the pointer is on in a bar of high contrast.
const LIGHT_EDGE: Colour = Colour::rgb(0x27_3A55);
const PLAIN_FRONT: Colour = Colour::rgb(0xFF_D166);
const SCROLL_GROUND: Colour = Colour::rgb(0x0E_1826);
const SCROLL_LINE: Colour = Colour::rgb(0x1B_2A40);
const THUMB: Colour = Colour::rgb(0x4A_6A92);

/// A screen's scale in 120ths, as `wp_fractional_scale_v1` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scale(pub u32);

impl Scale {
    /// A screen whose pixels are window units.
    pub const ONE: Scale = Scale(120);

    /// `units` window units in pixels of the screen, to the nearest,
    /// a half away from nothing, as the protocol rounds a surface's
    /// size.
    pub const fn px(self, units: i32) -> i32 {
        (units * self.0 as i32 + 60).div_euclid(120)
    }

    /// The fewest window units that are `pixels` pixels of the screen
    /// or more.
    pub const fn units(self, pixels: i32) -> i32 {
        let scale = self.0 as i32;
        (pixels * 120 - 60 + scale - 1).div_euclid(scale)
    }

    /// The window units that hold the pixels `rect`, as few as do: the
    /// left and top one, how many across and how many down.
    pub fn around(self, rect: Rect) -> (i32, i32, i32, i32) {
        let scale = self.0 as i32;
        let first = |pixel: i32| (pixel * 120).div_euclid(scale);
        let end = |pixel: i32| (pixel * 120 + scale - 1).div_euclid(scale);
        let (left, top) = (first(rect.x), first(rect.y));
        (left, top, end(rect.x + rect.w) - left, end(rect.y + rect.h) - top)
    }

    /// A length that need not be whole, in pixels of the screen: a
    /// text's size, a stroke's width.
    pub fn of(self, units: f32) -> f32 {
        units * self.0 as f32 / 120.0
    }

    /// The rectangle of window units in pixels: each edge to its own
    /// nearest pixel, so that neighbours share theirs.
    pub const fn rect(self, x: i32, y: i32, w: i32, h: i32) -> Rect {
        let (left, top) = (self.px(x), self.px(y));
        Rect::new(left, top, self.px(x + w) - left, self.px(y + h) - top)
    }
}

/// Where the row of tabs lies in the window, in window units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Where the row's left end is.
    pub x: i32,
    /// How high the rows it lies in are: the shared bar's, or
    /// [`OWN_ROW`].
    pub height: i32,
    /// Whether the row is the terminal's own.
    pub own: bool,
}

/// The row of tabs as it shows.
#[derive(Debug)]
pub struct Tabs<'a> {
    /// The row laid out.
    pub laid: &'a Laid,
    /// Each tab's name, by its place.
    pub names: Vec<&'a str>,
    /// Each tab's mark.
    pub marks: Vec<Mark>,
    /// The tab in front.
    pub front: usize,
    /// What the pointer is on.
    pub on: Option<Part>,
    /// The tab that is carried, and where its left end is in the row.
    pub carried: Option<(usize, i32)>,
    /// Whether the window is the one in front.
    pub active: bool,
    /// The tone of the title bar the tabs lie in, if the window server
    /// said one.
    pub tone: Option<Tone>,
}

/// The tone of a title bar, as the window server says it (ADR 0876):
/// the scheme the desktop shows, the colour in the middle of the bar's
/// rows and the colour of the bar's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tone {
    /// The scheme.
    pub scheme: Scheme,
    /// The bar's ground.
    pub ground: Colour,
    /// The bar's words.
    pub words: Colour,
}

impl Tone {
    /// The tone a `tone` event of `scheme`, `ground` and `words` names,
    /// the two colours as 0xRRGGBB.
    pub const fn of(scheme: Scheme, ground: u32, words: u32) -> Tone {
        Tone { scheme, ground: Colour::rgb(ground), words: Colour::rgb(words) }
    }

    /// The colour of words and signs that lie on the bar itself: the
    /// bar's own, `quieter` of 255 of the way to its ground. In the
    /// scheme of high contrast nothing is quieter.
    fn on_bar(self, quieter: u8) -> Colour {
        match self.scheme {
            Scheme::HighContrast => self.words,
            Scheme::Dark | Scheme::Light => self.words.towards(self.ground, quieter),
        }
    }
}

/// How much quieter than the bar's words a tab's name behind is, in a
/// window in front and in one that is not, and a sign that does
/// nothing now.
const QUIETER: (u8, u8, u8) = (40, 90, 150);

/// The colours of a tab or a button.
#[derive(Clone, Copy)]
struct Look {
    text: Colour,
    ground: Colour,
    edge: Colour,
    /// Whether the line at its edge is twice as thick.
    thick: bool,
}

impl Look {
    const fn new(text: Colour, ground: Colour, edge: Colour) -> Look {
        Look { text, ground, edge, thick: false }
    }
}

/// How a tab stands in the row.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stands {
    Front,
    Behind,
    /// Behind, with the pointer on it.
    Hot,
    Carried,
}

impl Tabs<'_> {
    /// The tone the row is drawn for: the bar's, for tabs that lie in
    /// a title bar. A row of the terminal's own is dark as its page
    /// is, whatever the desktop shows, and so is a row in the bar of a
    /// window server that says no tone.
    fn tone(&self, own: bool) -> Option<Tone> {
        self.tone.filter(|tone| !own && tone.scheme != Scheme::Dark)
    }

    /// The colours of a tab that stands so, as the mocks have them.
    /// The tab in front and one that is carried are a part of the
    /// page, which is dark in every scheme; the others lie on the bar.
    fn look(&self, stands: Stands, own: bool) -> Look {
        let Some(tone) = self.tone(own) else { return self.dark(stands, own) };
        let plain = tone.scheme == Scheme::HighContrast;
        let page = palette::GROUND;
        let front = if self.active { Colour::WHITE } else { Colour::rgb(0xC9_D6E6) };
        let name = tone.on_bar(if self.active { QUIETER.0 } else { QUIETER.1 });
        match (stands, plain) {
            (Stands::Carried, false) => {
                Look::new(Colour::WHITE, Colour::rgb(0x16_263B), LIGHT_EDGE)
            }
            (Stands::Front, false) => {
                Look::new(front, page, LIGHT_EDGE.covering(if self.active { 255 } else { 140 }))
            }
            (Stands::Hot, false) => {
                Look::new(tone.words, Colour::WHITE.covering(166), LIGHT_EDGE.covering(128))
            }
            (Stands::Behind, false) => {
                let (ground, edge) = if self.active { (107, 82) } else { (77, 56) };
                Look::new(name, Colour::WHITE.covering(ground), LIGHT_EDGE.covering(edge))
            }
            // High contrast: black tabs with whole lines, the one in
            // front and the one under the pointer with thick ones.
            (Stands::Front | Stands::Carried, true) => {
                Look { thick: true, ..Look::new(Colour::WHITE, page, PLAIN_FRONT) }
            }
            (Stands::Hot, true) => {
                Look { thick: true, ..Look::new(tone.words, tone.ground, tone.words) }
            }
            (Stands::Behind, true) => Look::new(tone.words, tone.ground, tone.words),
        }
    }

    /// The colours of a tab that stands so in a dark row.
    fn dark(&self, stands: Stands, own: bool) -> Look {
        let ground = palette::GROUND;
        let behind = Colour::rgb(if own { 0x28_3E5C } else { 0x0C_182A });
        match (stands, self.active) {
            (Stands::Carried, _) => Look::new(Colour::WHITE, Colour::rgb(0x16_263B), NEW_TEXT),
            (Stands::Front, true) => Look::new(Colour::WHITE, ground, EDGE.covering(102)),
            (Stands::Front, false) => Look::new(Colour::rgb(0xC9_D6E6), ground, EDGE.covering(56)),
            (Stands::Hot, _) => {
                Look::new(Colour::WHITE, Colour::rgb(0x3A_5C88).covering(153), EDGE.covering(102))
            }
            (Stands::Behind, true) => Look::new(SIGN, behind.covering(115), EDGE.covering(51)),
            (Stands::Behind, false) => {
                Look::new(Colour::rgb(0xA9_B8CB), behind.covering(77), EDGE.covering(31))
            }
        }
    }

    /// The colour of a sign on the page's ground: the cross of the tab
    /// in front, or of one that is carried.
    fn sign(&self) -> Colour {
        if self.active { SIGN } else { SIGN_AWAY }
    }

    /// The colour of a sign that lies on the row itself: a button's,
    /// or the cross of a tab behind. One that does nothing now is
    /// `off`.
    fn sign_on_row(&self, own: bool, off: bool) -> Colour {
        let Some(tone) = self.tone(own) else {
            return if off { SIGN_OFF } else { self.sign() };
        };
        let quieter = match (off, self.active) {
            (true, _) => QUIETER.2,
            (false, true) => 0,
            (false, false) => QUIETER.1,
        };
        tone.on_bar(quieter)
    }
}

/// How much of each pixel of `within` the box `shape` with the corners
/// `radii` covers, row after row.
fn cover(within: Rect, shape: Rect, radii: Radii) -> Vec<u8> {
    let mut pixels = vec![0; Canvas::bytes_of(&within)];
    Canvas::over(within, &mut pixels).round(shape, radii, |_| Colour::WHITE);
    pixels.as_chunks::<4>().0.iter().map(|pixel| pixel[3]).collect()
}

/// Draws a tab's shape in `rect`: round upper corners, its ground, and
/// over that a line `line` pixels thick along its left, upper and right
/// edges. `radius` is the corners'.
fn shape(canvas: &mut Canvas<'_>, rect: Rect, radius: i32, line: i32, look: Look) {
    if rect.is_empty() {
        return;
    }
    let whole = cover(rect, rect, [radius, radius, 0, 0]);
    let inside = Rect::new(rect.x + line, rect.y + line, rect.w - 2 * line, rect.h - line);
    let inner = (radius - line).max(0);
    let within = cover(rect, inside, [inner, inner, 0, 0]);
    let edge: Vec<u8> =
        whole.iter().zip(&within).map(|(all, inner)| all - all.min(inner)).collect();
    canvas.mask(rect, &whole, look.ground);
    canvas.mask(rect, &edge, look.edge);
}

/// Draws the strokes `points` joins, each from one point to the next,
/// `width` wide in `colour`.
fn strokes(canvas: &mut Canvas<'_>, points: &[(f32, f32)], width: f32, colour: Colour) {
    let lines: Vec<Stroke> =
        points.windows(2).map(|ends| Stroke { from: ends[0], to: ends[1] }).collect();
    canvas.stroke(&lines, width, colour);
}

/// The middle of `rect`, in pixels and parts of pixels.
fn middle(rect: Rect) -> (f32, f32) {
    (rect.x as f32 + rect.w as f32 / 2.0, rect.y as f32 + rect.h as f32 / 2.0)
}

/// Draws the row of tabs `tabs` where `row` says, at `scale`.
pub fn tabs(
    canvas: &mut Canvas<'_>,
    letters: &mut dyn Letters,
    scale: Scale,
    row: Row,
    tabs: &Tabs<'_>,
) {
    let width = canvas.rect().w;
    let rows = scale.px(row.height);
    if row.own {
        let line = scale.px(row.height - 1);
        canvas.fill(Rect::new(0, 0, width, line), ROW_GROUND);
        canvas.fill(Rect::new(0, line, width, rows - line), ROW_LINE);
    } else {
        canvas.open(Rect::new(0, 0, width, rows));
    }
    let painter = Painter { scale, row, tabs };
    if let Some([earlier, later]) = tabs.laid.arrows {
        painter.arrow(canvas, earlier.span, earlier.more, Part::Earlier);
        painter.arrow(canvas, later.span, later.more, Part::Later);
    }
    let carried = tabs.carried.map(|(tab, _)| tab);
    // The tabs behind, then the one in front over their edges, then
    // the one that is carried over all.
    for shown in tabs.laid.tabs.iter().filter(|shown| Some(shown.tab) != carried) {
        if shown.tab != tabs.front {
            let hot = matches!(tabs.on, Some(Part::Tab(on) | Part::Close(on)) if on == shown.tab);
            let stands = if hot { Stands::Hot } else { Stands::Behind };
            painter.tab(canvas, letters, shown, shown.span.x, stands);
        }
    }
    let front = tabs.laid.tab(tabs.front).filter(|shown| Some(shown.tab) != carried);
    if let Some(shown) = front {
        painter.tab(canvas, letters, shown, shown.span.x, Stands::Front);
    }
    painter.new_button(canvas);
    if let Some((tab, x)) = tabs.carried
        && let Some(shown) = tabs.laid.tab(tab)
    {
        painter.tab(canvas, letters, shown, x, Stands::Carried);
    }
}

/// What draws the parts of a row of tabs.
struct Painter<'a> {
    scale: Scale,
    row: Row,
    tabs: &'a Tabs<'a>,
}

impl Painter<'_> {
    /// The rectangle of the span `span` of the row, `high` rows from
    /// the tabs' top, moved up by `lift`.
    fn part(&self, span: Span, high: i32, lift: i32) -> Rect {
        self.scale.rect(self.row.x + span.x, TAB_TOP - lift, span.w, high)
    }

    /// The square of a tab's close button, or of the sign of a button,
    /// `side` wide, in the middle of the span `span` and of a tab's
    /// height.
    fn square(&self, span: Span, side: i32, lift: i32) -> Rect {
        let x = self.row.x + span.x + (span.w - side) / 2;
        self.scale.rect(x, TAB_TOP - lift + (TAB_HIGH - side) / 2, side, side)
    }

    /// Draws the tab `shown`, its left end at `x` of the row.
    fn tab(
        &self,
        canvas: &mut Canvas<'_>,
        letters: &mut dyn Letters,
        shown: &strip::Shown,
        x: i32,
        stands: Stands,
    ) {
        let scale = self.scale;
        let look = self.tabs.look(stands, self.row.own);
        let line = scale.px(1).max(1) * if look.thick { 2 } else { 1 };
        let moved = strip::Shown { span: Span { x, w: shown.span.w }, ..*shown };
        let (high, lift) = match stands {
            Stands::Front => (self.row.height - TAB_TOP, 0),
            Stands::Carried => (TAB_HIGH, LIFT),
            Stands::Behind | Stands::Hot => (TAB_HIGH, 0),
        };
        if stands == Stands::Carried {
            // Its shadow lies where the tab was lifted from.
            let none = Colour::BLACK.covering(0);
            let shadow = Look::new(Colour::BLACK, Colour::BLACK.covering(89), none);
            shape(canvas, self.part(moved.span, high, 0), scale.px(ROUND), line, shadow);
        }
        shape(canvas, self.part(moved.span, high, lift), scale.px(ROUND), line, look);

        let name = moved.name();
        let size = scale.of(NAME);
        let cell = letters.cell(size);
        let top = scale.px(TAB_TOP - lift) + (scale.px(TAB_HIGH) - cell.height) / 2;
        let room = scale.px(self.row.x + name.end()) - scale.px(self.row.x + name.x);
        if room > 0 {
            let at = (scale.px(self.row.x + name.x), top + cell.baseline);
            let text = self.tabs.names.get(shown.tab).copied().unwrap_or_default();
            letters.name(canvas, at, room, text, size, look.text);
        }

        let close = self.square(moved.close(), strip::CLOSE, lift);
        let hot = matches!(self.tabs.on, Some(Part::Tab(on) | Part::Close(on)) if on == shown.tab);
        if stands != Stands::Behind || hot {
            let on_page = matches!(stands, Stands::Front | Stands::Carried);
            let sign =
                if on_page { self.tabs.sign() } else { self.tabs.sign_on_row(self.row.own, false) };
            if self.tabs.on == Some(Part::Close(shown.tab)) {
                // A light square on the page and on a dark row, one of
                // the bar's own words' colour on another.
                let toned = !on_page && self.tabs.tone(self.row.own).is_some();
                let under = if toned { sign } else { Colour::WHITE };
                canvas.round(close, all_round(scale.px(3)), |_| under.covering(41));
            }
            let (x, y) = middle(close);
            let half = scale.of(4.0);
            let width = scale.of(1.4);
            strokes(canvas, &[(x - half, y - half), (x + half, y + half)], width, sign);
            strokes(canvas, &[(x + half, y - half), (x - half, y + half)], width, sign);
            return;
        }
        let colour = match self.tabs.marks.get(shown.tab) {
            Some(Mark::NewText) => NEW_TEXT,
            Some(Mark::Bell) => BELL,
            Some(Mark::None) | None => return,
        };
        let dot = self.square(moved.close(), 7, lift);
        canvas.round(dot, all_round((dot.w + 1) / 2), |_| colour);
    }

    /// Draws the button for a new tab: a plus.
    fn new_button(&self, canvas: &mut Canvas<'_>) {
        let span = self.tabs.laid.new;
        if self.tabs.on == Some(Part::New) {
            self.hot(canvas, span);
        }
        let (x, y) = middle(self.square(span, 10, 0));
        let half = self.scale.of(5.0);
        let width = self.scale.of(1.5);
        let sign = self.tabs.sign_on_row(self.row.own, false);
        strokes(canvas, &[(x, y - half), (x, y + half)], width, sign);
        strokes(canvas, &[(x - half, y), (x + half, y)], width, sign);
    }

    /// Draws an arrow of a row that scrolls, towards the first tab or
    /// the last: `part` says which. One with no tabs beyond it is dim.
    fn arrow(&self, canvas: &mut Canvas<'_>, span: Span, more: bool, part: Part) {
        if more && self.tabs.on == Some(part) {
            self.hot(canvas, span);
        }
        let (x, y) = middle(self.square(span, 10, 0));
        let (half, aside) = (self.scale.of(5.0), self.scale.of(2.5));
        let towards = if part == Part::Earlier { -aside } else { aside };
        let colour = self.tabs.sign_on_row(self.row.own, !more);
        let points = [(x - towards, y - half), (x + towards, y), (x - towards, y + half)];
        strokes(canvas, &points, self.scale.of(1.5), colour);
    }

    /// Draws the ground of a button the pointer is on.
    fn hot(&self, canvas: &mut Canvas<'_>, span: Span) {
        let look = self.tabs.look(Stands::Hot, self.row.own);
        let line = self.scale.px(1).max(1) * if look.thick { 2 } else { 1 };
        shape(canvas, self.part(span, TAB_HIGH, 0), self.scale.px(ROUND), line, look);
    }
}

/// Where a tab's screen is in the window's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// The first cell's upper left corner.
    pub at: (i32, i32),
    /// A cell.
    pub cell: Cell,
    /// The text's size in pixels of the screen.
    pub size: f32,
}

impl Grid {
    /// The rectangle of `cells` cells from `column` of row `row`.
    pub fn rect(&self, column: usize, row: usize, cells: usize) -> Rect {
        Rect::new(
            self.at.0 + column as i32 * self.cell.width,
            self.at.1 + row as i32 * self.cell.height,
            cells as i32 * self.cell.width,
            self.cell.height,
        )
    }

    /// How thick a line under text is: a pixel at the size the
    /// terminal starts with.
    fn line(&self) -> i32 {
        ((self.size / TEXT).round() as i32).max(1)
    }
}

/// What a screen is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shows {
    /// Whether its window is the one in front: the cursor is whole.
    pub active: bool,
    /// Whether a cursor that blinks shows now.
    pub lit: bool,
}

/// Draws the lines under and through a cell's text that `flags` asks
/// for, in `colour`.
fn lines(canvas: &mut Canvas<'_>, grid: &Grid, rect: Rect, flags: Flags, colour: Colour) {
    let thick = grid.line();
    let under = (rect.y + grid.cell.baseline + thick).min(rect.bottom() - thick);
    let level = |y: i32, from: i32, to: i32| Rect::new(rect.x + from, y, to - from, thick);
    if flags.contains(Flags::UNDERLINE) {
        canvas.fill(level(under, 0, rect.w), colour);
    } else if flags.contains(Flags::DOUBLE_UNDERLINE) {
        canvas.fill(level(under, 0, rect.w), colour);
        canvas.fill(level((under + 2 * thick).min(rect.bottom() - thick), 0, rect.w), colour);
    } else if flags.contains(Flags::UNDERCURL) {
        // A wave a cell long: up for a quarter, level, down, level.
        let quarter = (grid.cell.width / 4).max(1);
        for (step, from) in (0..rect.w).step_by(quarter as usize).enumerate() {
            let rise = [0, -thick, 0, thick][step % 4];
            canvas.fill(level(under + rise, from, (from + quarter).min(rect.w)), colour);
        }
    } else if flags.contains(Flags::DOTTED_UNDERLINE) {
        for from in (0..rect.w).step_by(2 * thick as usize) {
            canvas.fill(level(under, from, (from + thick).min(rect.w)), colour);
        }
    } else if flags.contains(Flags::DASHED_UNDERLINE) {
        let dash = (grid.cell.width / 2).max(1);
        for from in (0..rect.w).step_by(2 * dash as usize) {
            canvas.fill(level(under, from, (from + dash).min(rect.w)), colour);
        }
    }
    if flags.contains(Flags::STRIKEOUT) {
        let through = rect.y + grid.cell.baseline - (grid.size * 0.3).round() as i32;
        canvas.fill(level(through, 0, rect.w), colour);
    }
}

/// Draws the character of `cell`, which is at `column` of row `row`,
/// in `colour`, and returns the cell's rectangle: two cells for a wide
/// character, and none for the cell a wide character's second half is.
fn letter(
    canvas: &mut Canvas<'_>,
    letters: &mut dyn Letters,
    grid: &Grid,
    (column, row): (usize, usize),
    cell: &Shown,
    colour: Colour,
) -> Option<Rect> {
    let flags = cell.flags;
    if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
        return None;
    }
    let rect = grid.rect(column, row, if flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 });
    if boxes::draws(cell.c) {
        boxes::draw(canvas, rect, cell.c, colour);
    } else if !cell.c.is_whitespace() || cell.zerowidth().is_some() {
        let face =
            Face { bold: flags.contains(Flags::BOLD), italic: flags.contains(Flags::ITALIC) };
        let mut one = [0; 4];
        let joined: String;
        let text = match cell.zerowidth() {
            None => &*cell.c.encode_utf8(&mut one),
            Some(marks) => {
                joined = std::iter::once(cell.c).chain(marks.iter().copied()).collect();
                &joined
            }
        };
        let ink = Ink { face, size: grid.size, colour };
        letters.letter(canvas, (rect.x, rect.y), rect.w, text, ink);
    }
    Some(rect)
}

/// The cell of `screen`'s view the cursor is in, by its column and
/// row, and where `grid` has it in the window's pixels: two cells of
/// a wide character. `None` when the program has the cursor hidden,
/// or the view is scrolled back past it.
fn cursor_cell(screen: &Term<Heard>, grid: &Grid) -> Option<((usize, usize), Rect)> {
    let point = screen.grid().cursor.point;
    let row = usize::try_from(point.line.0 + screen.grid().display_offset() as i32).ok()?;
    if !screen.mode().contains(TermMode::SHOW_CURSOR) || row >= screen.screen_lines() {
        return None;
    }
    let wide = screen.grid()[point.line][point.column].flags.contains(Flags::WIDE_CHAR);
    Some(((point.column.0, row), grid.rect(point.column.0, row, if wide { 2 } else { 1 })))
}

/// Where the text cursor of `screen` is in the window's pixels, if it
/// is anywhere in what `grid` shows of the screen: whether it blinks
/// is not asked.
pub fn cursor(screen: &Term<Heard>, grid: &Grid) -> Option<Rect> {
    cursor_cell(screen, grid).map(|(_, rect)| rect)
}

/// Draws the rows `rows` of `screen`'s view where `grid` says: each
/// cell's ground, its character, and the lines under it; what is
/// selected in the selection's colours; and the cursor, if it is in
/// those rows.
pub fn rows(
    canvas: &mut Canvas<'_>,
    letters: &mut dyn Letters,
    screen: &Term<Heard>,
    grid: &Grid,
    rows: Range<usize>,
    shows: Shows,
) {
    let (columns, count) = (screen.columns(), screen.screen_lines());
    let back = screen.grid().display_offset() as i32;
    let selected = screen.selection.as_ref().and_then(|selection| selection.to_range(screen));
    let colours = screen.colors();
    let rows = rows.start..rows.end.min(count);
    let mut looks = Vec::with_capacity(columns);
    for row in rows.clone() {
        let line = Line(row as i32 - back);
        let cells = &screen.grid()[line];
        looks.clear();
        looks.extend((0..columns).map(|column| {
            let cell = &cells[Column(column)];
            if selected.is_some_and(|range| range.contains(Point::new(line, Column(column)))) {
                (palette::SELECTED_TEXT, palette::SELECTED)
            } else {
                palette::of_cell(cell.fg, cell.bg, cell.flags, colours)
            }
        }));
        // The grounds first, a run of one colour at a time, so that a
        // letter that leans over its cell's edge is not cut by the next
        // cell's ground.
        let mut column = 0;
        while column < columns {
            let ground = looks[column].1;
            let end = (column..columns).find(|at| looks[*at].1 != ground).unwrap_or(columns);
            canvas.fill(grid.rect(column, row, end - column), ground);
            column = end;
        }
        for (column, (text, _)) in looks.iter().enumerate() {
            let cell = &cells[Column(column)];
            if let Some(rect) = letter(canvas, letters, grid, (column, row), cell, *text) {
                let line = cell.underline_color().map_or(*text, |own| palette::of(own, colours));
                lines(canvas, grid, rect, cell.flags, line);
            }
        }
    }

    let style = screen.cursor_style();
    let Some((at, rect)) = cursor_cell(screen, grid) else { return };
    let dark = style.blinking && !shows.lit;
    if dark || !rows.contains(&at.1) {
        return;
    }
    let point = screen.grid().cursor.point;
    let cell = &screen.grid()[point.line][point.column];
    let thick = grid.line();
    match if shows.active { style.shape } else { CursorShape::HollowBlock } {
        CursorShape::Block => {
            canvas.fill(rect, CURSOR);
            letter(canvas, letters, grid, at, cell, palette::GROUND);
        }
        CursorShape::HollowBlock => {
            let colour = if shows.active { CURSOR } else { CURSOR_AWAY };
            canvas.fill(Rect::new(rect.x, rect.y, rect.w, thick), colour);
            canvas.fill(Rect::new(rect.x, rect.bottom() - thick, rect.w, thick), colour);
            canvas.fill(Rect::new(rect.x, rect.y, thick, rect.h), colour);
            canvas.fill(Rect::new(rect.right() - thick, rect.y, thick, rect.h), colour);
        }
        CursorShape::Beam => canvas.fill(Rect::new(rect.x, rect.y, 2 * thick, rect.h), CURSOR),
        CursorShape::Underline => {
            canvas.fill(Rect::new(rect.x, rect.bottom() - 2 * thick, rect.w, 2 * thick), CURSOR);
        }
        CursorShape::Hidden => {}
    }
}

/// Where the thumb of a scroll bar is in a track `track` high: how far
/// down its top is, and how high it is, no less than `least`. `kept` is
/// how many lines are kept above the screen, `back` how many of them
/// the view is back by, and `lines` how many a screen holds. `None`
/// when nothing is kept: there is no bar.
pub fn thumb(track: i32, least: i32, kept: usize, back: usize, lines: usize) -> Option<(i32, i32)> {
    if kept == 0 || track <= 0 {
        return None;
    }
    let all = (kept + lines) as i64;
    let high = ((i64::from(track) * lines as i64 / all) as i32).clamp(least.min(track), track);
    let ahead = (kept - back.min(kept)) as i64;
    let top = (i64::from(track - high) * ahead / kept as i64) as i32;
    Some((top, high))
}

/// How many lines back the view is when the thumb's top is `top` down
/// a track `track` high: what [`thumb`] puts there.
pub fn back_at(track: i32, least: i32, kept: usize, lines: usize, top: i32) -> usize {
    let Some((_, high)) = thumb(track, least, kept, 0, lines) else {
        return 0;
    };
    let free = i64::from(track - high);
    if free <= 0 {
        return 0;
    }
    let top = i64::from(top).clamp(0, free);
    // To the nearest line.
    let ahead = (top * kept as i64 + free / 2) / free;
    kept - (ahead as usize).min(kept)
}

/// Draws the bar that shows how far back the view of `screen` is, in
/// `rect`: its ground, a line at its left, and its thumb. With nothing
/// kept above the screen, the text's own ground.
pub fn scroll_bar(canvas: &mut Canvas<'_>, scale: Scale, rect: Rect, screen: &Term<Heard>) {
    let (kept, back) = (screen.grid().history_size(), screen.grid().display_offset());
    let least = scale.px(THUMB_LEAST);
    let Some((top, high)) = thumb(rect.h, least, kept, back, screen.screen_lines()) else {
        canvas.fill(rect, palette::GROUND);
        return;
    };
    let line = scale.px(1).max(1);
    canvas.fill(rect, SCROLL_GROUND);
    canvas.fill(Rect::new(rect.x, rect.y, line, rect.h), SCROLL_LINE);
    let thumb = Rect::new(rect.x + scale.px(3), rect.y + top, rect.w - 2 * scale.px(3), high);
    canvas.round(thumb, all_round(thumb.w / 2), |_| THUMB);
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    #[test]
    fn units_are_the_fewest_that_hold_the_pixels() {
        for scale in [Scale::ONE, Scale(150), Scale(180), Scale(240), Scale(90)] {
            for pixels in 1..400 {
                let units = scale.units(pixels);
                assert!(scale.px(units) >= pixels, "{scale:?} {pixels}");
                assert!(scale.px(units - 1) < pixels, "{scale:?} {pixels}");
            }
        }
    }

    use alacritty_terminal::grid::Scroll;
    use alacritty_terminal::index::Side;
    use alacritty_terminal::selection::{Selection, SelectionType};

    use super::*;
    use crate::tab::tests::tab;
    use crate::text::testing::Blocks;

    /// A canvas `width` by `height` drawn on by `draw`: its pixels.
    fn drawn(width: i32, height: i32, draw: impl FnOnce(&mut Canvas<'_>)) -> Picture {
        let rect = Rect::new(0, 0, width, height);
        let mut pixels = vec![0; Canvas::bytes_of(&rect)];
        draw(&mut Canvas::over(rect, &mut pixels));
        Picture { width, pixels }
    }

    struct Picture {
        width: i32,
        pixels: Vec<u8>,
    }

    impl Picture {
        /// The pixel at (`x`, `y`): blue, green, red, cover.
        fn at(&self, x: i32, y: i32) -> [u8; 4] {
            let index = ((y * self.width + x) * 4) as usize;
            self.pixels[index..index + 4].try_into().unwrap()
        }

        /// Whether the pixel at (`x`, `y`) is all `colour`.
        fn is(&self, x: i32, y: i32, colour: Colour) -> bool {
            self.at(x, y) == [colour.blue, colour.green, colour.red, 255]
        }
    }

    /// A grid of the test's letters at the size the terminal starts
    /// with, its first cell at (12, 10).
    fn grid() -> Grid {
        Grid { at: (12, 10), cell: Blocks.cell(TEXT), size: TEXT }
    }

    const ACTIVE: Shows = Shows { active: true, lit: true };

    #[test]
    fn window_units_are_whole_pixels_at_every_scale() {
        assert_eq!(Scale::ONE.px(36), 36);
        assert_eq!(Scale(180).px(1), 2);
        assert_eq!(Scale(180).px(3), 5);
        assert_eq!(Scale(150).px(-2), -2);
        // Neighbours share an edge: no gap and no overlap.
        let scale = Scale(150);
        let (first, second) = (scale.rect(0, 0, 3, 3), scale.rect(3, 0, 3, 3));
        assert_eq!(first.right(), second.x);
        assert_eq!(scale.of(14.0), 17.5);
    }

    #[test]
    fn a_cell_has_its_ground_and_its_letter_in_the_cells_colours() {
        let (mut tab, mut program) = tab(10, 3);
        program.write_all(b"a\x1b[41mb\x1b[0m").unwrap();
        tab.take(&mut [0; 256], true);
        let grid = grid();
        let picture = drawn(120, 80, |canvas| {
            rows(canvas, &mut Blocks, tab.screen(), &grid, 0..3, ACTIVE);
        });
        // Blocks fills a cell's middle with the letter's colour.
        let (first, second) = (grid.rect(0, 0, 1), grid.rect(1, 0, 1));
        assert!(picture.is(first.x, first.y, palette::GROUND));
        assert!(picture.is(first.x + 4, first.y + 10, palette::TEXT));
        assert!(picture.is(second.x, second.y, palette::indexed(1)));
        assert!(picture.is(second.x + 4, second.y + 10, palette::TEXT));
        // Outside the rows asked for, and outside the grid, nothing.
        assert_eq!(picture.at(first.x - 1, first.y), [0; 4]);
        assert_eq!(picture.at(first.x, grid.rect(0, 3, 1).y), [0; 4]);
    }

    #[test]
    fn the_cursor_is_a_block_in_front_and_hollow_when_the_window_is_not() {
        let (mut tab, mut program) = tab(10, 3);
        program.write_all(b"ab").unwrap();
        tab.take(&mut [0; 256], true);
        let grid = grid();
        let cursor = grid.rect(2, 0, 1);
        let picture = drawn(120, 80, |canvas| {
            rows(canvas, &mut Blocks, tab.screen(), &grid, 0..3, ACTIVE);
        });
        assert!(picture.is(cursor.x + 4, cursor.y + 10, CURSOR));
        assert!(picture.is(cursor.x, cursor.y, CURSOR));
        let away = Shows { active: false, lit: true };
        let picture = drawn(120, 80, |canvas| {
            rows(canvas, &mut Blocks, tab.screen(), &grid, 0..3, away);
        });
        assert!(picture.is(cursor.x, cursor.y, CURSOR_AWAY));
        assert!(picture.is(cursor.x + 4, cursor.y + 10, palette::GROUND));
        // A program can ask for a bar, and hide the cursor.
        program.write_all(b"\x1b[6 q").unwrap();
        tab.take(&mut [0; 256], true);
        let picture = drawn(120, 80, |canvas| {
            rows(canvas, &mut Blocks, tab.screen(), &grid, 0..3, ACTIVE);
        });
        assert!(picture.is(cursor.x, cursor.y + 10, CURSOR));
        assert!(picture.is(cursor.x + 4, cursor.y + 10, palette::GROUND));
        program.write_all(b"\x1b[?25l").unwrap();
        tab.take(&mut [0; 256], true);
        let picture = drawn(120, 80, |canvas| {
            rows(canvas, &mut Blocks, tab.screen(), &grid, 0..3, ACTIVE);
        });
        assert!(picture.is(cursor.x, cursor.y + 10, palette::GROUND));
    }

    #[test]
    fn the_cursor_s_place_is_its_cell_unless_it_is_hidden_or_scrolled_away() {
        let (mut tab, mut program) = tab(10, 3);
        program.write_all(b"ab").unwrap();
        tab.take(&mut [0; 256], true);
        let grid = grid();
        assert_eq!(cursor(tab.screen(), &grid), Some(grid.rect(2, 0, 1)));
        // A cursor that blinks is where it is while it does not show.
        program.write_all(b"\x1b[1 q\r\nc").unwrap();
        tab.take(&mut [0; 256], true);
        assert_eq!(cursor(tab.screen(), &grid), Some(grid.rect(1, 1, 1)));
        // Scrolled back by a line it is a row lower, and then gone.
        program.write_all(b"\r\nd\r\ne\r\nf").unwrap();
        tab.take(&mut [0; 256], true);
        assert_eq!(cursor(tab.screen(), &grid), Some(grid.rect(1, 2, 1)));
        tab.screen_mut().scroll_display(Scroll::Delta(1));
        assert_eq!(cursor(tab.screen(), &grid), None);
        tab.screen_mut().scroll_display(Scroll::Bottom);
        // Hidden by its program, it is nowhere.
        program.write_all(b"\x1b[?25l").unwrap();
        tab.take(&mut [0; 256], true);
        assert_eq!(cursor(tab.screen(), &grid), None);
        // In window units, the fewest that hold its pixels.
        let cell = Rect::new(13, 31, 9, 20);
        assert_eq!(Scale::ONE.around(cell), (13, 31, 9, 20));
        assert_eq!(Scale(180).around(cell), (8, 20, 7, 14));
        assert_eq!(Scale(240).around(cell), (6, 15, 5, 11));
    }

    #[test]
    fn a_cursor_that_blinks_shows_only_while_it_is_lit() {
        let (mut tab, mut program) = tab(10, 3);
        program.write_all(b"\x1b[1 q").unwrap();
        tab.take(&mut [0; 256], true);
        let grid = grid();
        let cursor = grid.rect(0, 0, 1);
        let dark = Shows { active: true, lit: false };
        let picture = drawn(120, 80, |canvas| {
            rows(canvas, &mut Blocks, tab.screen(), &grid, 0..3, dark);
        });
        assert!(picture.is(cursor.x, cursor.y, palette::GROUND));
        let picture = drawn(120, 80, |canvas| {
            rows(canvas, &mut Blocks, tab.screen(), &grid, 0..3, ACTIVE);
        });
        assert!(picture.is(cursor.x, cursor.y, CURSOR));
    }

    #[test]
    fn what_is_selected_has_the_selections_colours() {
        let (mut tab, mut program) = tab(10, 3);
        program.write_all(b"abcd\r\n").unwrap();
        tab.take(&mut [0; 256], true);
        let from = Point::new(Line(0), Column(1));
        let mut selection = Selection::new(SelectionType::Simple, from, Side::Left);
        selection.update(Point::new(Line(0), Column(2)), Side::Right);
        tab.screen_mut().selection = Some(selection);
        let grid = grid();
        let picture = drawn(120, 80, |canvas| {
            rows(canvas, &mut Blocks, tab.screen(), &grid, 0..3, ACTIVE);
        });
        let cell = |column: usize| grid.rect(column, 0, 1);
        assert!(picture.is(cell(0).x, cell(0).y, palette::GROUND));
        assert!(picture.is(cell(1).x, cell(1).y, palette::SELECTED));
        assert!(picture.is(cell(2).x + 4, cell(2).y + 10, palette::SELECTED_TEXT));
        assert!(picture.is(cell(3).x, cell(3).y, palette::GROUND));
    }

    #[test]
    fn a_wide_character_is_drawn_two_cells_wide_and_a_box_by_the_terminal() {
        let (mut tab, mut program) = tab(10, 3);
        program.write_all("\u{4e2d}\u{2500}".as_bytes()).unwrap();
        tab.take(&mut [0; 256], true);
        let grid = grid();
        let picture = drawn(120, 80, |canvas| {
            rows(
                canvas,
                &mut Blocks,
                tab.screen(),
                &grid,
                0..1,
                Shows { active: true, lit: false },
            );
        });
        // Blocks fills the middle of the span it is given: 16 wide.
        let wide = grid.rect(0, 0, 2);
        assert!(picture.is(wide.x + 11, wide.y + 10, palette::TEXT));
        // The line goes from edge to edge of its cell at the middle row.
        let line = grid.rect(2, 0, 1);
        assert!(picture.is(line.x, line.y + 10, palette::TEXT));
        assert!(picture.is(line.right() - 1, line.y + 10, palette::TEXT));
        assert!(picture.is(line.x, line.y + 9, palette::GROUND));
    }

    #[test]
    fn an_underline_lies_beneath_the_letters_in_its_own_colour() {
        let (mut tab, mut program) = tab(10, 3);
        program.write_all(b"\x1b[4m\x1b[58;2;255;0;0mu\x1b[0m\x1b[9ms").unwrap();
        tab.take(&mut [0; 256], true);
        let grid = grid();
        let picture = drawn(120, 80, |canvas| {
            rows(
                canvas,
                &mut Blocks,
                tab.screen(),
                &grid,
                0..1,
                Shows { active: true, lit: false },
            );
        });
        let under = grid.rect(0, 0, 1);
        let y = under.y + grid.cell.baseline + 1;
        assert!(picture.is(under.x, y, Colour::rgb(0xff_0000)));
        assert!(picture.is(under.x, y + 1, palette::GROUND));
        let struck = grid.rect(1, 0, 1);
        let y = struck.y + grid.cell.baseline - 4;
        assert!(picture.is(struck.x, y, palette::TEXT));
    }

    #[test]
    fn the_thumb_is_at_the_end_until_the_view_goes_back() {
        // Nothing kept: no bar.
        assert_eq!(thumb(400, 24, 0, 0, 24), None);
        // As much kept as shows: the thumb is half the track.
        assert_eq!(thumb(400, 24, 24, 0, 24), Some((200, 200)));
        assert_eq!(thumb(400, 24, 24, 24, 24), Some((0, 200)));
        assert_eq!(thumb(400, 24, 24, 12, 24), Some((100, 200)));
        // Much kept: the thumb is no less than the least.
        assert_eq!(thumb(400, 24, 10_000, 0, 24), Some((376, 24)));
        // And the way back from where the thumb is dragged to.
        assert_eq!(back_at(400, 24, 24, 24, 100), 12);
        assert_eq!(back_at(400, 24, 24, 24, -5), 24);
        assert_eq!(back_at(400, 24, 24, 24, 900), 0);
        assert_eq!(back_at(400, 24, 10_000, 24, 188), 5000);
        assert_eq!(back_at(400, 24, 0, 24, 100), 0);
    }

    /// Three tabs laid into 600, the second in front.
    fn three(laid: &Laid) -> Tabs<'_> {
        Tabs {
            laid,
            names: vec!["one", "two", "three"],
            marks: vec![Mark::NewText, Mark::None, Mark::Bell],
            front: 1,
            on: None,
            carried: None,
            active: true,
            tone: None,
        }
    }

    const SHARED: Row = Row { x: 30, height: 36, own: false };

    #[test]
    fn in_a_shared_bar_only_the_tabs_are_drawn_and_the_front_one_joins_the_text() {
        let laid = strip::lay(&[21, 21, 35], 600, 0);
        let tabs = three(&laid);
        let picture = drawn(700, 36, |canvas| {
            canvas.fill(canvas.rect(), Colour::WHITE);
            super::tabs(canvas, &mut Blocks, Scale::ONE, SHARED, &tabs);
        });
        let (first, front) = (laid.tabs[0].span, laid.tabs[1].span);
        // Above the tabs, between them and after them: see-through.
        assert_eq!(picture.at(30 + first.middle(), 5), [0; 4]);
        assert_eq!(picture.at(30 + first.end() + 1, 20), [0; 4]);
        assert_eq!(picture.at(30 + laid.width + 5, 20), [0; 4]);
        assert_eq!(picture.at(10, 20), [0; 4]);
        // A tab behind ends above the bar's last two rows.
        assert_ne!(picture.at(30 + first.middle(), 33), [0; 4]);
        assert_eq!(picture.at(30 + first.middle(), 34), [0; 4]);
        // The tab in front is the text's ground down to the bar's end.
        assert!(picture.is(30 + front.middle(), 35, palette::GROUND));
        assert!(picture.is(30 + front.middle(), 8, palette::GROUND));
        // Its corner is round.
        assert_eq!(picture.at(30 + front.x, 6), [0; 4]);
    }

    #[test]
    fn a_tab_shows_its_name_its_mark_and_the_front_one_its_close_button() {
        let laid = strip::lay(&[21, 21, 35], 600, 0);
        let tabs = three(&laid);
        let picture = drawn(700, 36, |canvas| {
            super::tabs(canvas, &mut Blocks, Scale::ONE, SHARED, &tabs);
        });
        let (first, front, last) = (laid.tabs[0], laid.tabs[1], laid.tabs[2]);
        // Blocks draws a name as a bar at the letters' line.
        let name = Blocks.cell(NAME);
        let line = TAB_TOP + (TAB_HIGH - name.height) / 2 + name.baseline - 1;
        assert!(picture.is(30 + front.name().x + 1, line, Colour::WHITE));
        // The marks' dots, in the middle of where a close button is.
        let dot = |shown: strip::Shown| 30 + shown.close().middle();
        assert!(picture.is(dot(first), TAB_TOP + TAB_HIGH / 2, NEW_TEXT));
        assert!(picture.is(dot(last), TAB_TOP + TAB_HIGH / 2, BELL));
        // The cross of the front tab's button goes through its middle.
        assert!(!picture.is(dot(front), TAB_TOP + TAB_HIGH / 2, palette::GROUND));
        assert!(picture.is(dot(front) + 6, TAB_TOP + TAB_HIGH / 2, palette::GROUND));
    }

    #[test]
    fn tabs_in_a_bar_are_drawn_for_the_bars_tone_and_the_front_one_stays_the_pages() {
        let laid = strip::lay(&[21, 21, 35], 600, 0);
        let (first, front) = (laid.tabs[0], laid.tabs[1]);
        let name = Blocks.cell(NAME);
        let line = TAB_TOP + (TAB_HIGH - name.height) / 2 + name.baseline - 1;
        let drawn_for = |tone: Option<Tone>, row: Row| {
            let tabs = Tabs { tone, ..three(&laid) };
            drawn(700, 40, |canvas| super::tabs(canvas, &mut Blocks, Scale::ONE, row, &tabs))
        };
        // With no tone said, as under a window server of the first
        // version, and with the dark one, the tabs are the same.
        let dark = Tone::of(Scheme::Dark, 0x2F_4B6F, 0xFF_FFFF);
        let before = drawn_for(None, SHARED);
        assert_eq!(drawn_for(Some(dark), SHARED).pixels, before.pixels);

        // Light: a tab behind is pale and covers in part, with its
        // name in the bar's words, a little quieter. The tab in front
        // is the page's, with white words, in every scheme.
        let light = Tone::of(Scheme::Light, 0xC5_D2E4, 0x14_181D);
        let picture = drawn_for(Some(light), SHARED);
        let behind = (30 + first.span.middle(), TAB_TOP + 3);
        assert_eq!(picture.at(behind.0, behind.1), [107, 107, 107, 107]);
        let quieter = light.words.towards(light.ground, QUIETER.0);
        assert!(picture.is(30 + first.name().x + 1, line, quieter));
        assert!(picture.is(30 + front.name().x + 1, line, Colour::WHITE));
        assert!(picture.is(30 + front.span.middle(), 35, palette::GROUND));
        assert!(picture.is(30 + front.span.middle(), TAB_TOP, LIGHT_EDGE));

        // High contrast: a tab behind is the bar's black with a whole
        // white line; the one in front has a line twice as thick.
        let plain = Tone::of(Scheme::HighContrast, 0x00_0000, 0xFF_FFFF);
        let picture = drawn_for(Some(plain), SHARED);
        assert!(picture.is(behind.0, behind.1, Colour::BLACK));
        assert!(picture.is(behind.0, TAB_TOP, Colour::WHITE));
        assert!(picture.is(30 + first.name().x + 1, line, Colour::WHITE));
        assert!(picture.is(30 + front.span.middle(), TAB_TOP, PLAIN_FRONT));
        assert!(picture.is(30 + front.span.middle(), TAB_TOP + 1, PLAIN_FRONT));
        assert!(picture.is(30 + front.span.middle(), TAB_TOP + 2, palette::GROUND));

        // A row of the terminal's own is dark whatever the bar is.
        let own = Row { x: OWN_LEFT, height: OWN_ROW, own: true };
        assert_eq!(drawn_for(Some(light), own).pixels, drawn_for(None, own).pixels);
    }

    #[test]
    fn a_row_of_the_terminals_own_has_its_ground_and_a_line_beneath() {
        let laid = strip::lay(&[21, 21, 35], 600, 0);
        let tabs = three(&laid);
        let row = Row { x: OWN_LEFT, height: OWN_ROW, own: true };
        let picture = drawn(700, 40, |canvas| {
            super::tabs(canvas, &mut Blocks, Scale::ONE, row, &tabs);
        });
        assert!(picture.is(2, 3, ROW_GROUND));
        assert!(picture.is(2, 34, ROW_LINE));
        assert_eq!(picture.at(2, 35), [0; 4]);
        // The tab in front covers the line.
        let front = laid.tabs[1].span;
        assert!(picture.is(OWN_LEFT + front.middle(), 34, palette::GROUND));
        assert!(picture.is(OWN_LEFT + laid.tabs[0].span.middle(), 34, ROW_LINE));
    }

    #[test]
    fn a_carried_tab_is_lifted_from_where_the_pointer_has_it() {
        let laid = strip::lay(&[21, 21, 35], 600, 0);
        let front = laid.tabs[1].span;
        let tabs = Tabs { carried: Some((1, front.x + 40)), ..three(&laid) };
        let picture = drawn(700, 36, |canvas| {
            super::tabs(canvas, &mut Blocks, Scale::ONE, SHARED, &tabs);
        });
        let carried = Colour::rgb(0x16_263B);
        assert!(picture.is(30 + front.x + 40 + 48, TAB_TOP - LIFT + 5, carried));
        // The line at its edge is the carried tab's own blue.
        assert!(picture.is(30 + front.x + 40 + 48, TAB_TOP - LIFT, NEW_TEXT));
    }

    #[test]
    fn the_scroll_bar_shows_only_with_lines_kept_above() {
        let (mut tab, mut program) = tab(10, 3);
        let rect = Rect::new(100, 0, 12, 60);
        let picture = drawn(112, 60, |canvas| {
            scroll_bar(canvas, Scale::ONE, rect, tab.screen());
        });
        assert!(picture.is(105, 50, palette::GROUND));
        program.write_all(b"1\r\n2\r\n3\r\n4\r\n5\r\n6").unwrap();
        tab.take(&mut [0; 256], true);
        let picture = drawn(112, 60, |canvas| {
            scroll_bar(canvas, Scale::ONE, rect, tab.screen());
        });
        // Three lines kept, three shown: the thumb is the lower half.
        assert!(picture.is(100, 5, SCROLL_LINE));
        assert!(picture.is(105, 5, SCROLL_GROUND));
        assert!(picture.is(105, 45, THUMB));
    }
}
