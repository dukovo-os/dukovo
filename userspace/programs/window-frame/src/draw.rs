// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frame's pixels.
//!
//! [`frame`] draws a whole frame on a canvas, which is cut to the
//! canvas's own rectangle: windowd calls it once for each of a
//! layout's strips, and a test on the host for a canvas of the frame's
//! bounds, and both have the same pixels. The place of the window's
//! content is left see-through, and so is the region of a shared title
//! bar that the window's program draws: the frame lies over the
//! window's surface, which shows through those two.
//!
//! What is drawn, from the back: the shadow, the black line outside the
//! box, the box with its inner line and its fill, the ring and the line
//! around the content, the icon, the title, the buttons.
//!
//! An elevated window's frame is the same shapes in the colours that
//! mark it ([`crate::theme::Elevated`]), with a shield in the icon's
//! place and the word that says what it is before the title. That of an
//! app in the making has the wrench there, and a word behind its title
//! that is not cut ([`crate::developed`]).
//!
//! A frame of glass (ADR 0879) is drawn another way, in a theme read
//! for Glass: from the back, its shadow and the light and the lines
//! around its box, a blurred picture of what lies beneath the box
//! ([`Beneath`]), the tint, the line inside the edge, the light inside
//! it, the sheen and the grain, and then the same content ring, icon,
//! title and buttons. What it draws outside its box windowd keeps in
//! pictures of their own ([`halo`]), since they change only with the
//! frame's size.
//!
//! A button's fill under the pointer does not come at once: it fades
//! in, and out again, over [`FADE_NS`]. [`Lit`] is how far each button
//! has come, and windowd steps it with the screen's frames.

use std::borrow::Cow;

use crate::app_icon::AppIcon;
use crate::backdrop::Beneath;
use crate::canvas::{Canvas, Colour, Line, Radii, Rect, all_round};
use crate::developed::{badge, fitted_title};
use crate::layout::{Bar, Button, Layout, Shape};
use crate::letters::{Face, Letters, fitted, middle, words};
use crate::menu::RED;
use crate::pill::{self, Stands::OnBar, Who};
use crate::tabs;
use crate::theme::{Glass, Pane, Theme, Tone};

/// How long a button's fill takes to become the one under the pointer,
/// and to go back, in nanoseconds.
pub const FADE_NS: u64 = 96_000_000;

/// How far each button's fill has come to the one it has under the
/// pointer, of [`Lit::FULL`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lit([u8; Button::ALL.len()]);

impl Lit {
    /// All the way.
    pub const FULL: u8 = u8::MAX;

    /// No button is lit.
    pub const NONE: Lit = Lit([0; Button::ALL.len()]);

    /// The button the pointer is on lit in full, and no other.
    pub const fn on(button: Option<Button>) -> Lit {
        let mut lit = Lit::NONE;
        if let Some(button) = button {
            lit.0[button as usize] = Lit::FULL;
        }
        lit
    }

    /// How far `button` has come.
    pub const fn of(self, button: Button) -> u8 {
        self.0[button as usize]
    }

    /// Where a fade from this to `to` is `passed_ns` after it began:
    /// each button as far towards `to` as the time allows, and `to`
    /// itself once [`FADE_NS`] have passed.
    #[must_use]
    pub fn towards(self, to: Lit, passed_ns: u64) -> Lit {
        let most = passed_ns.min(FADE_NS) * u64::from(Lit::FULL) / FADE_NS;
        let most = most as u8;
        let mut lit = self;
        for (level, to) in lit.0.iter_mut().zip(to.0) {
            *level = if *level < to {
                level.saturating_add(most).min(to)
            } else {
                level.saturating_sub(most).max(to)
            };
        }
        lit
    }
}

/// What a frame shows beside its sizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look<'a> {
    /// The window's title.
    pub title: &'a str,
    /// The AI client that acts in the window ([`crate::pill`]).
    pub acting: Option<Who<'a>>,
    /// Whether the window is the one the person works in.
    pub active: bool,
    /// The icon of the window's app, as large as the theme's icons are, if
    /// it has one: an elevated program's window has a shield in its place.
    pub icon: Option<&'a AppIcon>,
    /// Whether the window is an elevated program's.
    pub elevated: bool,
    /// Whether the window is of an app that runs from its developer's
    /// folder.
    pub developed: bool,
    /// Whether the window has changes not saved: a dot stands before its
    /// title, and its close button has one in the place of its cross until
    /// the pointer is on it.
    pub edited: bool,
    /// Whether the title opens something of the program's: an arrow after
    /// it says so ([`title_at`]).
    pub opens: bool,
    /// Whether the window is kept on top: a pin shows left of its buttons.
    pub kept: bool,
    /// How far each button is lit: the one the pointer is on in full,
    /// once its fade is over.
    pub lit: Lit,
    /// The button that is pressed.
    pub pressed: Option<Button>,
    /// The tabs, of a layout that has some: they are in the place of the
    /// icon and the title.
    pub tabs: Option<tabs::Shown<'a>>,
}

/// How wide the dot of unsaved changes is, as a share of a mark's side
/// in quarters.
const DOT_QUARTERS: i32 = 3;

/// The dot of unsaved changes before a title and the arrow after a title
/// that opens something, in sixteenths of an icon's side: how wide the dot
/// is and the room after it, the room before the arrow, and how wide and
/// high the arrow is.
const BEFORE_TITLE: (i32, i32) = (6, 7);
const AFTER_TITLE: (i32, (i32, i32)) = (6, (6, 4));

/// How much of the title's color the arrow after it has, of 255.
const ARROW_COVER: u8 = 180;

/// The side of the box the buttons' marks are given in.
const MARK_BOX: f32 = 10.0;

/// A stroke of a mark, from one point of the mark's box to another.
pub(crate) type Stroke = ((f32, f32), (f32, f32));

/// Minimize: a line along the bottom.
const MINIMIZE: [Stroke; 1] = [((1.0, 8.0), (9.0, 8.0))];

/// Maximize: a box. The lines across reach half a stroke further, to
/// make the corners whole.
const MAXIMIZE: [Stroke; 4] = [
    ((0.0, 1.0), (10.0, 1.0)),
    ((0.0, 8.0), (10.0, 8.0)),
    ((1.0, 1.0), (1.0, 8.0)),
    ((9.0, 1.0), (9.0, 8.0)),
];

/// Restore: a box, and the top and right of another behind it.
const RESTORE: [Stroke; 6] = [
    ((0.0, 4.0), (7.5, 4.0)),
    ((0.0, 8.5), (7.5, 8.5)),
    ((1.0, 4.0), (1.0, 8.5)),
    ((6.5, 4.0), (6.5, 8.5)),
    ((3.0, 1.0), (10.0, 1.0)),
    ((9.0, 1.0), (9.0, 6.0)),
];

/// A frame of its own: an arrow that leaves a box at its corner.
const OUT: [Stroke; 7] = [
    ((5.0, 2.0), (0.0, 2.0)),
    ((1.0, 2.0), (1.0, 9.0)),
    ((0.0, 9.0), (8.5, 9.0)),
    ((7.5, 9.5), (7.5, 5.0)),
    ((4.0, 6.0), (9.0, 1.0)),
    ((6.0, 1.0), (9.5, 1.0)),
    ((9.0, 0.5), (9.0, 4.0)),
];

/// Close: a cross.
pub(crate) const CLOSE: [Stroke; 2] = [((1.5, 1.5), (8.5, 8.5)), ((8.5, 1.5), (1.5, 8.5))];

/// A tick, in a box of [`MARK_BOX`].
const TICK: [Stroke; 2] = [((1.5, 5.5), (4.0, 8.0)), ((4.0, 8.0), (8.5, 2.5))];

/// The side of the box the shield is given in.
const SHIELD_BOX: f32 = 16.0;

/// The right half of the shield's edge, from the middle of its top
/// round to its tip. The left half is the same, mirrored.
const SHIELD: [(f32, f32); 7] =
    [(8.0, 1.2), (13.6, 3.2), (13.6, 7.5), (13.2, 9.8), (12.0, 11.75), (10.25, 13.3), (8.0, 14.5)];

/// The tick on the shield.
const SHIELD_TICK: [Stroke; 2] = [((5.2, 8.1), (7.2, 10.1)), ((7.2, 10.1), (10.9, 6.1))];

/// The width of the shield's edge and of its tick's strokes, in the
/// shield's box.
const SHIELD_STROKES: (f32, f32) = (1.0, 1.5);

/// The word that marks an elevated window.
pub const ADMINISTRATOR: &str = "Administrator";

/// Draws the strokes `strokes` of a mark in the box `side` wide and
/// high whose top left corner is `at`.
pub(crate) fn mark(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    at: (f32, f32),
    strokes: &[Stroke],
    colour: Colour,
) {
    let scale = theme.mark_side as f32 / MARK_BOX;
    let point = |(x, y): (f32, f32)| (at.0 + x * scale, at.1 + y * scale);
    let lines: Vec<Line> =
        strokes.iter().map(|(from, to)| Line { from: point(*from), to: point(*to) }).collect();
    canvas.stroke(&lines, theme.mark_stroke_tenths as f32 / 10.0, colour);
}

/// Draws a tick in the middle of `room`.
pub(crate) fn tick(canvas: &mut Canvas<'_>, theme: &Theme, room: Rect, colour: Colour) {
    let side = theme.mark_side;
    let at = (room.x + (room.w - side) / 2, room.y + (room.h - side) / 2);
    mark(canvas, theme, (at.0 as f32, at.1 as f32), &TICK, colour);
}

/// Draws the icon of a window that has none of its own, its top left
/// corner at `at`: a small window, its edge a hairline wide and its
/// title bar two.
pub fn icon(canvas: &mut Canvas<'_>, theme: &Theme, at: (i32, i32)) {
    let [fill, edge, bar] = theme.icon;
    let (side, line) = (theme.icon_side, theme.hairline);
    let around = Rect::new(at.0, at.1 + line, side, side - 2 * line);
    canvas.round(around, all_round(3 * line), |_| edge);
    canvas.round(around.grown(-line), all_round(2 * line), |_| fill);
    canvas
        .fill(Rect::new(around.x + 3 * line, around.y + 3 * line, side - 6 * line, 2 * line), bar);
}

/// Draws the shield of an elevated window, in the icon's place, its
/// top left corner at `at`.
pub fn shield(canvas: &mut Canvas<'_>, theme: &Theme, at: (i32, i32), active: bool) {
    let marks = &theme.elevated;
    let scale = theme.icon_side as f32 / SHIELD_BOX;
    let point = |(x, y): (f32, f32)| (at.0 as f32 + x * scale, at.1 as f32 + y * scale);
    let mirrored = SHIELD[1..SHIELD.len() - 1].iter().rev().map(|&(x, y)| (SHIELD_BOX - x, y));
    let around: Vec<(f32, f32)> = SHIELD.iter().copied().chain(mirrored).map(point).collect();
    canvas.shape(&around, marks.shield[usize::from(!active)]);
    let edge: Vec<Line> = around
        .iter()
        .zip(around.iter().cycle().skip(1))
        .map(|(&from, &to)| Line { from, to })
        .collect();
    canvas.stroke(&edge, SHIELD_STROKES.0 * scale, marks.shield_edge);
    let tick = SHIELD_TICK.map(|(from, to)| Line { from: point(from), to: point(to) });
    canvas.stroke(&tick, SHIELD_STROKES.1 * scale, marks.shield_edge);
}

/// The width and height of the box of the word that marks an elevated
/// window.
fn word_size(theme: &Theme, letters: &dyn Letters) -> (i32, i32) {
    let (aside, above) = theme.elevated.word_room;
    let face = theme.text.word_face();
    let line = theme.hairline;
    let width = letters.width(face, ADMINISTRATOR) + 2 * (aside + line);
    (width, letters.rows(face) + 2 * (above + line))
}

/// The room left of `room`, the title's place, after the word that marks an
/// elevated window: all of it where the bar is too narrow for the word.
fn after_word(theme: &Theme, letters: &dyn Letters, room: Rect) -> Rect {
    let (width, _) = word_size(theme, letters);
    if width > room.w {
        return room;
    }
    let taken = width + theme.title_gap;
    Rect { x: room.x + taken, w: (room.w - taken).max(0), ..room }
}

/// Draws the word that marks an elevated window in a box at the left of
/// `room`, the title's place. Returns the room left for the title. A
/// title bar too narrow for the word has none: its colours and its
/// shield mark it.
fn elevated_word(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    letters: &dyn Letters,
    room: Rect,
    active: bool,
) -> Rect {
    let marks = &theme.elevated;
    let (aside, above) = marks.word_room;
    let face = theme.text.word_face();
    let line = theme.hairline;
    let (width, height) = word_size(theme, letters);
    if width > room.w {
        return room;
    }
    let around = Rect::new(room.x, room.y + (room.h - height) / 2, width, height);
    let which = usize::from(!active);
    let radius = marks.word_radius;
    canvas.round(around, all_round(radius), |_| marks.word_line[which]);
    canvas.round(around.grown(-line), all_round((radius - line).max(0)), |_| marks.word_fill);
    let at = (around.x + aside + line, around.y + above + line);
    letters.write(canvas, at, face, ADMINISTRATOR, marks.word_colour[which]);
    after_word(theme, letters, room)
}

/// Draws the button `button` of `layout`.
fn button(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    layout: &Layout,
    look: &Look<'_>,
    button: Button,
) {
    let around = layout.button(button);
    if around.is_empty() {
        return;
    }
    // The dark line is at the row's two ends, between the buttons and
    // below them; the row's outer bottom corners are round.
    let (radius, line) = (theme.button_radius, theme.hairline);
    let (left, radii): (i32, Radii) = match button {
        Button::Minimize => (line, [0, 0, 0, radius]),
        // It is the first of a window that has nothing to minimize it by.
        Button::Maximize if layout.shape == Shape::Pane => (line, [0, 0, 0, radius]),
        Button::Maximize => (0, [0; 4]),
        Button::Close => (0, [0, 0, radius, 0]),
    };
    let inside = Rect::new(around.x + left, around.y, around.w - left - line, around.h - line);
    let within = |radii: Radii| radii.map(|radius| (radius - line).max(0));

    let glass_of = |tone: &Tone| match button {
        Button::Close => tone.close,
        _ => tone.buttons,
    };
    // Under the pointer and pressed, a button of any window is as the
    // active window's, brighter or darker.
    // A theme may give those fills; without them the button's own
    // goes towards white or black.
    let front = theme.tone(true, look.elevated);
    let (hot, pressed) = match button {
        Button::Close => (front.close_hot, front.close_pressed),
        _ => (front.hot, front.pressed),
    };
    let own = theme.tone(look.active, look.elevated);
    let mark_of = |tone: &Tone| match button {
        Button::Close => tone.close_mark,
        _ => tone.mark,
    };
    let touched = front.hot_mark.unwrap_or_else(|| mark_of(front));
    // A press shows at once; the fill under the pointer comes and goes
    // by the share the look gives.
    let (glass, colour): (Glass, Colour) = if look.pressed == Some(button) {
        let dimmed = || glass_of(front).towards(Colour::BLACK, theme.dimmed);
        (pressed.unwrap_or_else(dimmed), touched)
    } else {
        match look.lit.of(button) {
            0 => (glass_of(own), mark_of(own)),
            share => {
                let lit = || glass_of(front).towards(Colour::WHITE, theme.lit);
                let hot = hot.unwrap_or_else(lit);
                (glass_of(own).mixed(&hot, share), mark_of(own).towards(touched, share))
            }
        }
    };

    canvas.round(around, radii, |_| theme.button_line_of(look.elevated));
    canvas.round(inside, within(radii), |_| glass.ring);
    canvas.round(inside.grown(-line), within(within(radii)), |y| glass.at(y - inside.y, inside.h));

    let strokes: &[Stroke] = match (button, layout.shape) {
        (Button::Minimize, _) => &MINIMIZE,
        (Button::Maximize, Shape::Normal | Shape::Attached) => &MAXIMIZE,
        (Button::Maximize, Shape::Maximized | Shape::Full) => &RESTORE,
        (Button::Maximize, Shape::Pane) => &OUT,
        (Button::Close, _) => &CLOSE,
    };
    let side = theme.mark_side as f32;
    let at = (
        inside.x as f32 + (inside.w as f32 - side) / 2.0,
        inside.y as f32 + (inside.h as f32 - side) / 2.0,
    );
    let resting = look.pressed != Some(button) && look.lit.of(button) == 0;
    if button == Button::Close && look.edited && resting {
        let dot = (theme.mark_side * DOT_QUARTERS / 4).max(2);
        let corner = |from: i32, room: i32| from + (room - dot) / 2;
        let around = Rect::new(corner(inside.x, inside.w), corner(inside.y, inside.h), dot, dot);
        canvas.round(around, all_round(dot / 2), |_| colour);
    } else {
        mark(canvas, theme, at, strokes, colour);
    }
}

/// The box of a frame that is not of glass: its shadow, the line
/// outside it, its inner line and its fill.
fn plain_box(canvas: &mut Canvas<'_>, theme: &Theme, layout: &Layout, look: &Look<'_>) {
    let tone = theme.tone(look.active, look.elevated);
    let around = layout.frame;
    if matches!(layout.shape, Shape::Maximized | Shape::Pane) {
        canvas.fill_rows(around, |y| tone.fill.at(y, around.h));
        return;
    }
    let radius = theme.radius;
    let shadow = around.moved(0, tone.shadow_rows);
    canvas.round(shadow, all_round(radius), |_| tone.shadow);
    let edge = tone.edge;
    canvas.round(around.grown(edge), all_round(radius + edge), |_| tone.outline);
    // The line lies `line_inset` inside the box's edge, with
    // the fill between the two, and is `line_width` wide.
    let fill = |y: i32| tone.fill.at(y, around.h);
    let (inset, within) = (tone.line_inset, tone.line_inset + tone.line_width);
    if inset > 0 {
        canvas.round(around, all_round(radius), fill);
    }
    let line = around.grown(-inset);
    canvas.round(line, all_round((radius - inset).max(0)), |_| tone.line);
    canvas.round(around.grown(-within), all_round((radius - within).max(0)), fill);
}

/// What a frame of glass that is not maximized draws around its box:
/// its shadow, and for the window the person works in the warm light,
/// both in the parts `areas` of the canvas alone, and then the warm
/// ring and the line at the box's edge.
fn around_glass(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    pane: &Pane,
    layout: &Layout,
    look: &Look<'_>,
    areas: &[Rect],
) {
    let tone = theme.tone(look.active, look.elevated);
    let (around, radius) = (layout.frame, theme.radius);
    let soft = pane.shadow[usize::from(!look.active)];
    for area in areas {
        canvas.shadow(around.moved(0, soft.down), radius, soft.blur, soft.colour, *area);
        if look.active {
            canvas.shadow(around, radius, pane.warm_halo, pane.warm_halo_colour, *area);
        }
    }
    if look.active {
        let ring = pane.warm_ring;
        canvas.ring(around.grown(ring), radius + ring, ring, pane.warm_ring_colour);
    }
    let edge = tone.edge;
    canvas.ring(around.grown(edge), radius + edge, edge, tone.outline);
}

/// The parts of `all` that are not in `inner`: above it, below it and
/// at its two sides.
fn outside_of(all: Rect, inner: Rect) -> [Rect; 4] {
    let inner = inner.shared(&all);
    if inner.is_empty() {
        return [all, Rect::default(), Rect::default(), Rect::default()];
    }
    [
        Rect::new(all.x, all.y, all.w, inner.y - all.y),
        Rect::new(all.x, inner.bottom(), all.w, all.bottom() - inner.bottom()),
        Rect::new(all.x, inner.y, inner.x - all.x, inner.h),
        Rect::new(inner.right(), inner.y, all.right() - inner.right(), inner.h),
    ]
}

/// The box of a frame of glass: what it draws around the box where
/// the canvas reaches there, the blurred picture `beneath` of what
/// lies under the box, the tint over it, the line inside the edge, the
/// bright line along the top, the light inside the edge of the window
/// the person works in, the sheen and the grain. A tint that covers
/// all, as an elevated window's does, has no picture under it.
fn glass_box(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    pane: &Pane,
    layout: &Layout,
    look: &Look<'_>,
    beneath: Option<&Beneath>,
) {
    let tone = theme.tone(look.active, look.elevated);
    let (around, line) = (layout.frame, theme.hairline);
    let normal = layout.shape == Shape::Normal;
    let radius = if normal { theme.radius } else { 0 };
    if normal {
        // Only at its round corners is anything of the surroundings
        // inside the box's own rectangle.
        let outside = outside_of(canvas.rect(), around.grown(-radius));
        around_glass(canvas, theme, pane, layout, look, &outside);
    }
    let which = usize::from(!look.active);
    let fill = tone.fill;
    let colours = [Some(fill.top), fill.knee.map(|(_, colour)| colour), Some(fill.bottom)];
    if colours.into_iter().flatten().any(|colour| colour.cover < 255) {
        let plain;
        let beneath = match beneath {
            Some(beneath) => beneath,
            None => {
                plain = Beneath::plain(theme.ground, pane.saturate[which], pane.brighten[which]);
                &plain
            }
        };
        canvas.round_each(around, radius, |x, y| beneath.at(x, y));
    }
    canvas.round(around, all_round(radius), |y| fill.at(y, around.h));
    if normal {
        let inset = tone.line_inset;
        canvas.ring(around.grown(-inset), (radius - inset).max(0), tone.line_width, tone.line);
    }
    let top = Rect::new(around.x + radius, around.y, around.w - 2 * radius, line);
    canvas.fill(top, pane.highlight[which]);
    if look.active && normal {
        canvas.lit_within(around, radius, pane.glow, pane.glow_colour);
    }
    let sheen = Rect::new(around.x + line, around.y + line, around.w - 2 * line, pane.sheen_rows);
    let share = if look.active { 100 } else { pane.sheen_others };
    let round = (radius - line).max(0);
    canvas.round(sheen, [round, round, 0, 0], |y| {
        let colour = pane.sheen.at(y - sheen.y, sheen.h);
        colour.covering((i32::from(colour.cover) * share / 100) as u8)
    });
    canvas.grain(around, pane.grain);
}

/// How much each pixel of a shadow that spreads `spread` pixels around
/// letters covers: `covers` is how much the letters cover of each
/// pixel of `size`, a row after another.
fn spread_of(covers: &[u8], size: (usize, usize), spread: i32) -> Vec<u8> {
    let span = (spread.max(1) as usize).div_ceil(2);
    let count = (2 * span + 1) as u32;
    let (mut from, mut to) = (covers.to_vec(), vec![0; covers.len()]);
    for down in [false, true, false, true] {
        let (lines, along) = if down { size } else { (size.1, size.0) };
        for line in 0..lines {
            let at =
                |place: usize| if down { place * size.0 + line } else { line * size.0 + place };
            let held = |place: isize| match usize::try_from(place) {
                Ok(place) if place < along => u32::from(from[at(place)]),
                _ => 0,
            };
            let mut sum: u32 = (-(span as isize)..=span as isize).map(held).sum();
            for place in 0..along {
                to[at(place)] = (sum / count) as u8;
                sum =
                    sum + held((place + span + 1) as isize) - held(place as isize - span as isize);
            }
        }
        std::mem::swap(&mut from, &mut to);
    }
    // Spread that thin the shadow would hardly show: it is three laid
    // over one another.
    from.iter().map(|cover| cover.saturating_mul(3)).collect()
}

/// Draws the shadow that spreads `spread` pixels around a title on a
/// frame of glass, which sets the title off from whatever shows
/// through the frame.
#[allow(clippy::too_many_arguments, reason = "what is written, where, and how its shadow looks")]
fn title_shadow(
    canvas: &mut Canvas<'_>,
    letters: &dyn Letters,
    at: (i32, i32),
    room: i32,
    face: Face,
    title: &str,
    colour: Colour,
    spread: i32,
) {
    let around = Rect::new(at.0, at.1, room, letters.rows(face)).grown(2 * spread);
    let seen = around.shared(&canvas.rect());
    if seen.is_empty() || room <= 0 {
        return;
    }
    let mut pixels = vec![0; Canvas::bytes_of(&around)];
    let mut alone = Canvas::over(around, &mut pixels);
    words(&mut alone, letters, at, room, face, title, Colour::WHITE, None);
    let size = (around.w as usize, around.h as usize);
    canvas.mask(around, &spread_of(&alone.covers(around), size, spread), colour);
}

/// Draws the light around `button` of a frame of glass while it is
/// under the pointer or pressed, as far as it is lit: beside it and
/// below it, on the frame.
fn button_glow(
    canvas: &mut Canvas<'_>,
    pane: &Pane,
    layout: &Layout,
    look: &Look<'_>,
    button: Button,
) {
    let share = if look.pressed == Some(button) { Lit::FULL } else { look.lit.of(button) };
    if share == 0 || pane.button_glow == 0 {
        return;
    }
    let glow = pane.button_glow_colours[usize::from(button == Button::Close)];
    let cover = u32::from(glow.cover) * u32::from(share) / u32::from(Lit::FULL);
    let (around, reach) = (layout.button(button), pane.button_glow);
    let beside = [
        Rect::new(around.x - reach, around.y, reach, around.h),
        Rect::new(around.right(), around.y, reach, around.h),
        Rect::new(around.x - reach, around.bottom(), around.w + 2 * reach, reach),
    ];
    for area in beside {
        let area = area.shared(&layout.frame);
        canvas.shadow(around, 0, reach, glow.covering(cover as u8), area);
    }
}

/// The mark of an AI client at the end of `room`, the free part of a title
/// bar, if a letter of its name fits in half of it.
fn named_mark(theme: &Theme, letters: &dyn Letters, who: Who<'_>, room: Rect) -> Option<Rect> {
    let (width, height) = pill::size(theme, letters, OnBar, who, room.w / 2)?;
    Some(Rect::new(room.right() - width, room.y + (room.h - height) / 2, width, height))
}

/// The sign of an AI client at the end of `bar`, in a bar too narrow for
/// its name: it shows however narrow the bar is.
fn sign_mark(theme: &Theme, letters: &dyn Letters, who: Who<'_>, bar: Rect) -> Rect {
    let (width, height) = pill::sign_size(theme, letters, OnBar, who, bar.w);
    let x = (bar.right() - width).max(0);
    Rect::new(x, bar.y + (bar.h - height) / 2, width, height)
}

/// The title of `look` as it fits in `room` columns.
fn title_in<'a>(
    theme: &Theme,
    letters: &dyn Letters,
    look: &Look<'a>,
    room: i32,
) -> Option<Cow<'a, str>> {
    let fitted = if look.developed { fitted_title } else { fitted };
    fitted(letters, theme.text.title_face(), room, look.title)
}

/// `sixteenths` of the side of an icon of `theme`.
fn of_icon(theme: &Theme, sixteenths: i32) -> i32 {
    theme.icon_side * sixteenths / 16
}

/// What stands in a row on a bar of windowd's own, after the icon.
struct Titled<'a> {
    /// The dot of unsaved changes.
    dot: Option<Rect>,
    /// The title as it shows, if there is room for any of it, and its room.
    title: Option<Cow<'a, str>>,
    room: Rect,
    /// The arrow of a title that opens something.
    arrow: Option<Rect>,
    /// The mark of the AI client that acts in the window.
    mark: Option<Rect>,
}

/// The row of `look` in `room`, which is `layout.title` or what the word of
/// an elevated window leaves of it. The mark of a client follows the title,
/// so that the two are read together.
fn titled<'a>(
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'a>,
    room: Rect,
) -> Titled<'a> {
    let mark = look.acting.map(|who| {
        named_mark(theme, letters, who, room)
            .or_else(|| named_mark(theme, letters, who, layout.title))
            .unwrap_or_else(|| sign_mark(theme, letters, who, layout.title))
    });
    let (dot_side, dot_gap) =
        (of_icon(theme, BEFORE_TITLE.0).max(2), of_icon(theme, BEFORE_TITLE.1));
    let (arrow_gap, arrow_size) = AFTER_TITLE;
    let (arrow_gap, arrow_wide, arrow_high) = (
        of_icon(theme, arrow_gap),
        of_icon(theme, arrow_size.0).max(4),
        of_icon(theme, arrow_size.1).max(2),
    );
    let before = if look.edited { dot_side + dot_gap } else { 0 };
    let after = if look.opens { arrow_gap + arrow_wide } else { 0 };
    let marked = mark.map_or(0, |mark| mark.w + theme.title_gap);

    let in_middle =
        |x: i32, wide: i32, high: i32| Rect::new(x, room.y + (room.h - high) / 2, wide, high);
    let words = Rect { x: room.x + before, w: room.w - before, ..room };
    let title = title_in(theme, letters, look, words.w - after - marked);
    let wide = title.as_ref().map_or(0, |title| letters.width(theme.text.title_face(), title));
    let end = words.x + wide;
    let dot =
        (look.edited && room.w - marked >= dot_side).then(|| in_middle(room.x, dot_side, dot_side));
    let arrow =
        (look.opens && wide > 0).then(|| in_middle(end + arrow_gap, arrow_wide, arrow_high));
    let mark = mark.map(|mark| {
        let from = match (arrow, wide) {
            (Some(arrow), _) => arrow.right() + theme.title_gap,
            (None, 1..) => end + theme.title_gap,
            (None, _) => dot.map_or(room.x, |_| words.x),
        };
        Rect { x: from.min(layout.title.right() - mark.w).max(0), ..mark }
    });
    Titled { dot, title, room: words, arrow, mark }
}

/// The room a title has in `layout`: in an elevated window's the word that
/// marks it comes first.
fn title_room(theme: &Theme, letters: &dyn Letters, layout: &Layout, look: &Look<'_>) -> Rect {
    if look.elevated { after_word(theme, letters, layout.title) } else { layout.title }
}

/// Where the mark goes on a shared bar: at the end of what the program
/// draws of it, or, where that is too narrow for a name, at the end of the
/// whole bar's room.
fn on_shared_bar(theme: &Theme, letters: &dyn Letters, layout: &Layout, who: Who<'_>) -> Rect {
    let region = layout.region.unwrap_or(layout.title);
    named_mark(theme, letters, who, region)
        .or_else(|| named_mark(theme, letters, who, layout.title))
        .unwrap_or_else(|| sign_mark(theme, letters, who, layout.title))
}

/// Where the mark goes on a bar of tabs: at the end of what they leave free.
fn after_tabs(
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    tabs: &tabs::Laid,
    who: Who<'_>,
) -> Rect {
    let from = if tabs.row().mirrored { layout.icon.x } else { tabs.end() + theme.title_gap };
    let room = Rect { x: from, w: (layout.title.right() - from).max(0), ..layout.title };
    match pill::size(theme, letters, OnBar, who, room.w) {
        Some((width, height)) => {
            Rect::new(room.right() - width, room.y + (room.h - height) / 2, width, height)
        }
        None => sign_mark(theme, letters, who, room),
    }
}

/// `layout` with the room that the pin of a window kept on top leaves.
fn pinned(layout: &Layout, look: &Look<'_>) -> Layout {
    if look.kept { layout.pinned() } else { *layout }
}

/// The pin of a window that is kept on top, in a box of [`PIN_BOX`]: its
/// head and its collar, and its needle.
const PIN_BOX: f32 = 16.0;
const PIN: [[(f32, f32); 4]; 3] = [
    [(5.0, 1.5), (11.0, 1.5), (11.0, 3.5), (5.0, 3.5)],
    [(6.0, 3.5), (10.0, 3.5), (10.8, 8.0), (5.2, 8.0)],
    [(3.5, 8.0), (12.5, 8.0), (12.5, 10.0), (3.5, 10.0)],
];
const NEEDLE: Stroke = ((8.0, 10.0), (8.0, 15.0));

/// Draws the pin in the square box `at`, in red with a dark
/// edge that sets it off from any title bar.
fn draw_pin(canvas: &mut Canvas<'_>, at: Rect) {
    let scale = at.w as f32 / PIN_BOX;
    let point = |(x, y): (f32, f32)| (at.x as f32 + x * scale, at.y as f32 + y * scale);
    let red = RED;
    let edge = red.towards(Colour::BLACK, 130);
    let needle = [Line { from: point(NEEDLE.0), to: point(NEEDLE.1) }];
    canvas.stroke(&needle, 1.6 * scale, edge);
    for part in PIN {
        let around = part.map(point);
        let next = around.iter().cycle().skip(1);
        let lines: Vec<Line> =
            around.iter().zip(next).map(|(&from, &to)| Line { from, to }).collect();
        canvas.stroke(&lines, 1.6 * scale, edge);
    }
    for part in PIN {
        canvas.shape(&part.map(point), red);
    }
}

/// Where the frame of `layout` as `look` has it shows the mark of the AI
/// client that acts in the window, drawn with `theme` and `letters`: none
/// if no client does, or for a window with no frame.
pub fn mark_at(
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
) -> Option<Rect> {
    let who = look.acting.filter(|_| layout.shape.framed())?;
    let layout = &pinned(layout, look);
    if let Some(tabs) = &layout.tabs {
        return Some(after_tabs(theme, letters, layout, tabs, who));
    }
    Some(match layout.bar {
        Bar::Shared => on_shared_bar(theme, letters, layout, who),
        Bar::Full => {
            let room = title_room(theme, letters, layout, look);
            titled(theme, letters, layout, look, room).mark?
        }
    })
}

/// Where the frame of `layout` as `look` has it shows a title that opens
/// something, the full height of the bar, from the dot before it to the
/// arrow after it: a press there is the title's. None of a title that
/// opens nothing or has no room, and on a bar the program draws of.
pub fn title_at(
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
) -> Option<Rect> {
    if !look.opens || !layout.shape.framed() || layout.bar == Bar::Shared {
        return None;
    }
    let layout = &pinned(layout, look);
    let room = title_room(theme, letters, layout, look);
    let arrow = titled(theme, letters, layout, look, room).arrow?;
    Some(Rect { w: arrow.right() - room.x, ..room })
}

/// Writes `title` in `room`, a part of the title bar of a window that looks
/// as `look` says.
fn write_title(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    letters: &dyn Letters,
    room: Rect,
    title: &str,
    look: &Look<'_>,
) {
    let tone = theme.tone(look.active, look.elevated);
    let face = theme.text.title_face();
    let at = (room.x, middle(letters, face, room.y, room.h));
    let shadow = tone.title_shadow;
    // On glass the title's shadow is all around its letters; on
    // any other frame it is the title again, a line lower.
    let spread = theme.pane.map_or(0, |pane| pane.title_halo);
    let under = (shadow.cover > 0 && spread == 0).then_some((theme.hairline, shadow));
    if shadow.cover > 0 && spread > 0 {
        title_shadow(canvas, letters, at, room.w, face, title, shadow, spread);
    }
    words(canvas, letters, at, room.w, face, title, tone.title, under);
}

/// Draws the dot before the title of `row` and the arrow after it, each
/// over a copy of itself as the title is.
fn beside_title(canvas: &mut Canvas<'_>, theme: &Theme, row: &Titled<'_>, look: &Look<'_>) {
    let tone = theme.tone(look.active, look.elevated);
    let twice = [(theme.hairline, tone.title_shadow), (0, tone.unsaved.unwrap_or(tone.title))];
    if let Some(dot) = row.dot {
        for (down, colour) in twice {
            canvas.round(dot.moved(0, down), all_round(dot.w / 2), |_| colour);
        }
    }
    if let Some(arrow) = row.arrow {
        let (left, right) = (arrow.x as f32, arrow.right() as f32);
        let (top, tip) = (arrow.y as f32, arrow.bottom() as f32);
        let colour = Colour { cover: ARROW_COVER, ..tone.title };
        canvas.shape(&[(left, top), (right, top), ((left + right) / 2.0, tip)], colour);
    }
}

/// Draws the line and the ring around the content of `layout`, below what
/// the frame goes on under.
fn around_content(canvas: &mut Canvas<'_>, theme: &Theme, layout: &Layout, look: &Look<'_>) {
    let line = theme.hairline;
    canvas.fill(layout.page().grown(2 * line), theme.content_ring_of(look.elevated));
    canvas.fill(layout.page().grown(line), theme.content_line);
}

/// Draws the frame of `layout` for a box of windowd's own that looks as a
/// window does: with a picture that `sign` draws where a window's icon is,
/// and a close button and no other. Nothing shows through it. What the
/// canvas held is gone, and the content is the caller's to draw.
pub(crate) fn own_frame(
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
    sign: impl FnOnce(&mut Canvas<'_>, Rect),
    canvas: &mut Canvas<'_>,
) {
    canvas.clear();
    match &theme.pane {
        Some(pane) => glass_box(canvas, theme, pane, layout, look, None),
        None => plain_box(canvas, theme, layout, look),
    }
    around_content(canvas, theme, layout, look);
    sign(canvas, layout.icon);
    write_title(canvas, theme, letters, title_before_close(theme, layout), look.title, look);
    button(canvas, theme, layout, look, Button::Close);
    if let Some(pane) = &theme.pane {
        button_glow(canvas, pane, layout, look, Button::Close);
    }
}

/// The room of the title of a frame whose one button is the close button.
pub(crate) fn title_before_close(theme: &Theme, layout: &Layout) -> Rect {
    let to = layout.button(Button::Close).x - theme.title_gap;
    Rect { w: (to - layout.title.x).max(0), ..layout.title }
}

/// The part of the frame of `layout` that another title changes, where no
/// AI client is named beside it: the title's room, and around it as far
/// as a letter reaches past its own column and its shadow past the letter.
/// None on a shared bar, whose title the program shows, nor on one of tabs.
pub fn title_part(theme: &Theme, layout: &Layout) -> Option<Rect> {
    let shadow = theme.pane.map_or(0, |pane| 2 * pane.title_halo);
    (layout.shape.framed() && layout.bar == Bar::Full && layout.tabs.is_none())
        .then(|| layout.title.grown(shadow.max(theme.title_gap)))
}

/// What every frame has over its box: the ring and the line around
/// the content, the icon or the shield, the title, and the buttons.
fn furnish(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
) {
    let layout = &pinned(layout, look);
    if let Some(pin) = layout.pin().filter(|_| look.kept) {
        draw_pin(canvas, pin);
    }
    if let (Some(laid), Some(shown)) = (&layout.tabs, &look.tabs) {
        tab_bar(canvas, theme, letters, layout, look, (laid, shown));
    }
    around_content(canvas, theme, layout, look);
    if layout.tabs.is_none() {
        title_bar(canvas, theme, letters, layout, look);
    }
    for each in Button::ALL {
        button(canvas, theme, layout, look, each);
    }
    if let Some(pane) = &theme.pane {
        for each in Button::ALL {
            button_glow(canvas, pane, layout, look, each);
        }
    }
}

/// Draws the tabs of a frame, and the mark of an AI client after them. The
/// lines around the content are drawn over their feet.
fn tab_bar(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
    (laid, shown): (&tabs::Laid, &tabs::Shown<'_>),
) {
    let picture = match look.icon {
        _ if look.developed => tabs::Sign::Wrench,
        Some(own) => tabs::Sign::Icon(own),
        None => tabs::Sign::Plain,
    };
    let ink = theme.tone(look.active, look.elevated).title;
    tabs::draw(canvas, theme, letters, laid, shown, picture, ink);
    if let Some(who) = look.acting {
        let at = after_tabs(theme, letters, layout, laid, who);
        pill::draw(theme, letters, OnBar, who, at, canvas);
    }
}

/// Draws the icon or the shield, and the title with what stands beside it.
fn title_bar(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
) {
    let icon_at = (layout.icon.x, layout.icon.y);
    match look.icon {
        _ if look.elevated => shield(canvas, theme, icon_at, look.active),
        // Nothing the app has stands in the place of the wrench.
        _ if look.developed => badge(canvas, layout.icon),
        Some(own) => own.draw(canvas, icon_at),
        None => icon(canvas, theme, icon_at),
    }
    if layout.bar == Bar::Full {
        let room = if look.elevated {
            elevated_word(canvas, theme, letters, layout.title, look.active)
        } else {
            layout.title
        };
        let row = titled(theme, letters, layout, look, room);
        if let Some((who, mark)) = look.acting.zip(row.mark) {
            pill::draw(theme, letters, OnBar, who, mark, canvas);
        }
        let title = row.title.as_deref().unwrap_or_default();
        write_title(canvas, theme, letters, row.room, title, look);
        beside_title(canvas, theme, &row, look);
    }
}

/// Draws the frame of `layout` as `look` has it, where it lies in
/// `canvas`. What the canvas held is gone. A full-screen window has no
/// frame: nothing is drawn. The title and the word that marks an
/// elevated window are written in `letters`. A frame of glass is drawn
/// as over the desktop where no window is ([`frame_over`]).
pub fn frame(
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
    canvas: &mut Canvas<'_>,
) {
    whole(theme, letters, layout, look, None, canvas);
}

/// As [`frame`], for a frame of glass that lies over `beneath`, the
/// blurred picture of what is under its box (ADR 0879). Another frame
/// is drawn as it always is.
pub fn frame_over(
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
    beneath: &Beneath,
    canvas: &mut Canvas<'_>,
) {
    whole(theme, letters, layout, look, Some(beneath), canvas);
}

fn whole(
    theme: &Theme,
    letters: &dyn Letters,
    layout: &Layout,
    look: &Look<'_>,
    beneath: Option<&Beneath>,
    canvas: &mut Canvas<'_>,
) {
    canvas.clear();
    if !layout.shape.framed() {
        return;
    }
    match &theme.pane {
        Some(pane) => glass_box(canvas, theme, pane, layout, look, beneath),
        None => plain_box(canvas, theme, layout, look),
    }
    furnish(canvas, theme, letters, layout, look);
    canvas.open(layout.content);
    if let Some(region) = layout.region {
        canvas.open(region);
    }
    let layout = &pinned(layout, look);
    if layout.bar == Bar::Shared {
        // Over what the program draws of the bar, which cannot hide it.
        if let Some(who) = look.acting {
            let at = on_shared_bar(theme, letters, layout, who);
            pill::draw(theme, letters, OnBar, who, at, canvas);
        }
    }
}

/// Draws what a frame of glass has around its box, where it lies in
/// `canvas`: its shadow, and around the window the person works in the
/// warm light, and the lines at the box's edge. They change with the
/// frame's size and with whether its window is the one the person
/// works in, and with nothing else. What the canvas held is gone, and
/// stays gone for any other frame.
pub fn halo(theme: &Theme, layout: &Layout, look: &Look<'_>, canvas: &mut Canvas<'_>) {
    canvas.clear();
    if let (Some(pane), Shape::Normal) = (&theme.pane, layout.shape) {
        around_glass(canvas, theme, pane, layout, look, &[canvas.rect()]);
    }
}

/// Draws the frame that lies under the window's own surface, where it
/// lies in `canvas`: under the region of a shared title bar, and under
/// the rows below the bar that the frame goes on under
/// ([`Layout::extended`]). It is the frame as it is beside them, which is
/// its fill and, in the rows next to the window's page, the ring and the
/// line around that. A program's pixels lie over it, so what a program
/// leaves see-through between its tabs shows the bar, in the window's
/// colour, and never what is behind the window (ADRs 0862 and 1238).
/// What the canvas held is gone, and a layout with neither leaves it
/// empty. A frame of glass is drawn as over the desktop where no window
/// is ([`under_region_over`]).
pub fn under_region(theme: &Theme, layout: &Layout, look: &Look<'_>, canvas: &mut Canvas<'_>) {
    under(theme, layout, look, None, canvas);
}

/// As [`under_region`], for a frame of glass that lies over `beneath`:
/// the bar there is the glass, with what lies beneath it blurred.
pub fn under_region_over(
    theme: &Theme,
    layout: &Layout,
    look: &Look<'_>,
    beneath: &Beneath,
    canvas: &mut Canvas<'_>,
) {
    under(theme, layout, look, Some(beneath), canvas);
}

fn under(
    theme: &Theme,
    layout: &Layout,
    look: &Look<'_>,
    beneath: Option<&Beneath>,
    canvas: &mut Canvas<'_>,
) {
    canvas.clear();
    if layout.over_frame().next().is_none() {
        return;
    }
    let tone = theme.tone(look.active, look.elevated);
    if let Some(pane) = &theme.pane {
        glass_box(canvas, theme, pane, layout, look, beneath);
    }
    let (line, page) = (theme.hairline, layout.page());
    for part in layout.over_frame() {
        if theme.pane.is_none() {
            let height = layout.frame.h;
            canvas.fill_rows(part, |y| tone.fill.at(y, height));
        }
        canvas.fill(page.grown(2 * line).shared(&part), theme.content_ring_of(look.elevated));
        canvas.fill(page.grown(line).shared(&part), theme.content_line);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Zoom;
    use crate::canvas::PIXEL;
    use crate::layout::Part;
    use crate::letters::Fixed;

    /// What a frame of `layout` and `look` is on a canvas of `rect`.
    pub(crate) fn drawn(layout: &Layout, look: &Look<'_>, rect: Rect) -> Vec<u8> {
        let mut pixels = vec![0xaa; Canvas::bytes_of(&rect)];
        let letters = &Fixed::new();
        frame(&Theme::basic(), letters, layout, look, &mut Canvas::over(rect, &mut pixels));
        pixels
    }

    /// The pixel at (`x`, `y`) of the pixels of `rect`, as red, green,
    /// blue and cover.
    pub(crate) fn at(pixels: &[u8], rect: Rect, x: i32, y: i32) -> [u8; 4] {
        let index = ((y - rect.y) * rect.w + (x - rect.x)) as usize * PIXEL;
        let [blue, green, red, cover] = pixels[index..index + PIXEL].try_into().unwrap();
        [red, green, blue, cover]
    }

    #[test]
    fn another_title_changes_nothing_outside_its_part() {
        let source = crate::theme::Source::built_in();
        let chosen = source.chosen(crate::theme::Scheme::Dark, None, None);
        let glass = source.theme(crate::theme::Chosen { glass: true, ..chosen });
        for (theme, zoom) in
            [(Theme::basic(), 1.0), (Theme::basic(), 1.5), (glass, 1.0), (glass, 2.0)]
        {
            let theme = theme.zoomed(Zoom::of(zoom).unwrap());
            let layout = Layout::of(&theme, (900, 90), Shape::Normal, Bar::Full, None);
            let (bounds, part) = (layout.bounds(), title_part(&theme, &layout).unwrap());
            for (active, elevated) in [(true, false), (false, false), (true, true)] {
                let of = |title: &str| {
                    let look = Look { title, active, elevated, ..PLAIN };
                    let mut pixels = vec![0; Canvas::bytes_of(&bounds)];
                    let canvas = &mut Canvas::over(bounds, &mut pixels);
                    frame(&theme, &Fixed::new(), &layout, &look, canvas);
                    pixels
                };
                let (none, long) = (of(""), of(&"Wide title j".repeat(9)));
                let changed = none.as_chunks::<PIXEL>().0.iter().zip(long.as_chunks::<PIXEL>().0);
                let places =
                    changed.enumerate().filter(|(_, (old, new))| old != new).map(|(at, _)| {
                        (bounds.x + at as i32 % bounds.w, bounds.y + at as i32 / bounds.w)
                    });
                let places: Vec<_> = places.collect();
                assert!(places.len() > 100, "the title shows");
                let outside = places.iter().find(|(x, y)| !part.contains(*x, *y));
                assert_eq!(outside, None, "{part:?} of {:?}", layout.title);
            }
        }
        let shared = Layout::of(&Theme::basic(), (400, 90), Shape::Normal, Bar::Shared, None);
        assert_eq!(title_part(&Theme::basic(), &shared), None);
    }

    #[test]
    fn an_app_s_icon_is_drawn_whole_in_its_place_at_every_scale_and_changes_nothing_else() {
        for (zoom, shape) in [(1.0, Shape::Normal), (1.5, Shape::Maximized), (2.0, Shape::Normal)] {
            let theme = Theme::basic().zoomed(Zoom::of(zoom).unwrap());
            let layout = Layout::of(&theme, (320, 90), shape, Bar::Full, None);
            let bounds = layout.bounds();
            let side = theme.icon_side;
            // No two pixels beside each other are alike.
            let pixel = |at: i32| [(at % 251) as u8, (at % 241) as u8, (at / side) as u8, 255];
            let own = AppIcon::new(side, (0..side * side).flat_map(pixel).collect()).unwrap();
            let of = |icon, elevated| {
                let mut pixels = vec![0; Canvas::bytes_of(&bounds)];
                let look = Look { icon, elevated, ..PLAIN };
                let canvas = &mut Canvas::over(bounds, &mut pixels);
                frame(&theme, &Fixed::new(), &layout, &look, canvas);
                pixels
            };
            let (general, shown) = (of(None, false), of(Some(&own), false));
            for y in bounds.y..bounds.bottom() {
                for x in bounds.x..bounds.right() {
                    let own = layout.icon.contains(x, y).then(|| {
                        let [blue, green, red, cover] =
                            pixel((y - layout.icon.y) * side + x - layout.icon.x);
                        [red, green, blue, cover]
                    });
                    let wanted = own.unwrap_or_else(|| at(&general, bounds, x, y));
                    assert_eq!(at(&shown, bounds, x, y), wanted, "{x} {y} at {zoom}");
                }
            }
            assert!(of(Some(&own), true) == of(None, true), "an administrator's has the shield");
        }
    }

    fn rgb(value: u32) -> [u8; 4] {
        [(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]
    }

    const PLAIN: Look<'static> = Look {
        title: "Terminal",
        acting: None,
        active: true,
        icon: None,
        elevated: false,
        developed: false,
        edited: false,
        opens: false,
        lit: Lit::NONE,
        kept: false,
        pressed: None,
        tabs: None,
    };

    const ELEVATED: Look<'static> = Look { elevated: true, ..PLAIN };

    fn normal() -> Layout {
        Layout::of(&Theme::basic(), (320, 240), Shape::Normal, Bar::Full, None)
    }

    /// How many pixels in a row are of one colour, from the outside
    /// of a frame's left edge to its content half way down, in a frame
    /// drawn for a screen at `scale`.
    fn lines_at(scale: f64) -> Vec<i32> {
        let zoom = Zoom::of(scale).unwrap();
        let theme = Theme::basic().zoomed(zoom);
        let layout = Layout::of(&theme, zoom.size((320, 240)), Shape::Normal, Bar::Full, None);
        let bounds = layout.bounds();
        let mut pixels = vec![0xaa; Canvas::bytes_of(&bounds)];
        let canvas = &mut Canvas::over(bounds, &mut pixels);
        frame(&theme, &Fixed::new(), &layout, &PLAIN, canvas);
        let row: Vec<[u8; 4]> = (bounds.x..layout.content.x)
            .map(|x| at(&pixels, bounds, x, layout.frame.h / 2))
            .collect();
        row.chunk_by(|one, next| one == next).map(|run| run.len() as i32).collect()
    }

    const ASSISTANT: Who<'static> = Who { name: "Assistant", more: 0 };

    /// The columns of the bar of `layout` in which it looks another way
    /// with the mark of the client called Assistant.
    fn marked(layout: &Layout, look: Look<'_>) -> Option<(i32, i32)> {
        let rect = layout.frame;
        let without = drawn(layout, &look, rect);
        let with = drawn(layout, &Look { acting: Some(ASSISTANT), ..look }, rect);
        let differs = |x: &i32| {
            (0..layout.title.h).any(|y| at(&without, rect, *x, y) != at(&with, rect, *x, y))
        };
        let mut columns = (0..rect.w).filter(differs);
        let first = columns.next()?;
        Some((first, columns.next_back().unwrap_or(first)))
    }

    #[test]
    fn a_window_kept_on_top_has_a_red_pin_left_of_its_buttons_and_its_title_ends_before_it() {
        let theme = Theme::basic();
        let layout = Layout::of(&theme, (400, 100), Shape::Normal, Bar::Full, None);
        let pin = layout.pin().unwrap();
        assert!(pin.right() < layout.buttons[0].x && pin.bottom() < layout.bar_rows());
        let bounds = layout.bounds();
        let draw = |look: &Look<'_>| {
            let mut pixels = vec![0; Canvas::bytes_of(&bounds)];
            let canvas = &mut Canvas::over(bounds, &mut pixels);
            frame(&theme, &crate::letters::Fixed::new(), &layout, look, canvas);
            pixels
        };
        let long = "A title that is longer than the title bar of its window has room for";
        let bare = Look { title: "", ..PLAIN };
        let (without, with) = (draw(&bare), draw(&Look { kept: true, ..bare }));
        let titled = draw(&Look { kept: true, title: long, ..PLAIN });
        let red = RED;
        let middle = at(&with, bounds, pin.x + pin.w / 2, pin.y + pin.h / 3);
        assert_eq!(middle, [red.red, red.green, red.blue, 255]);
        for y in bounds.y..bounds.bottom() {
            for x in bounds.x..bounds.right() {
                let beside = !pin.contains(x, y);
                assert!(!beside || at(&with, bounds, x, y) == at(&without, bounds, x, y));
                // The title reaches no pixel of the pin, nor any past it.
                let past = x >= pin.x;
                assert!(!past || at(&titled, bounds, x, y) == at(&with, bounds, x, y));
            }
        }
    }

    #[test]
    fn the_pin_is_a_part_of_its_own_while_the_window_is_kept_on_top() {
        let theme = Theme::basic();
        for bar in [Bar::Full, Bar::Shared] {
            let layout = Layout::of(&theme, (640, 200), Shape::Normal, bar, None);
            let pin = layout.pin().unwrap();
            let (x, y) = (pin.x + pin.w / 2, pin.y + pin.h / 2);
            assert_eq!(layout.part_at_pinned(x, y, None, true), Part::Pin);
            assert_eq!(layout.part_at_pinned(x, y, None, false), Part::Title);
            assert_eq!(layout.part_at_pinned(x, y, Some(pin), true), Part::Mark);
            assert_eq!(layout.part_at_pinned(pin.x - 2, y, None, true), Part::Title);
        }
        let full = Layout::of(&theme, (640, 200), Shape::Full, Bar::Full, None);
        assert_eq!(full.pin(), None);
        // A bar with no room between the icon and the buttons has no pin.
        let least = Layout::least(&theme, Bar::Full);
        assert_eq!(Layout::of(&theme, least, Shape::Normal, Bar::Full, None).pin(), None);
    }

    #[test]
    fn the_mark_of_a_client_follows_the_title_and_takes_half_the_bar_at_the_most() {
        let theme = Theme::basic();
        let letters = Fixed::new();
        let layout = normal();
        let (from, to) = marked(&layout, PLAIN).unwrap();
        let title = letters.width(theme.text.title_face(), PLAIN.title);
        assert_eq!(from, layout.title.x + title + theme.title_gap);
        assert!(to < layout.title.right(), "{to} of {:?}", layout.title);
        // A long title is cut before it, and with none it is first.
        let long = Look { title: &"A long title ".repeat(9), ..PLAIN };
        let (_, to) = marked(&layout, long).unwrap();
        assert!(to < layout.title.right());
        assert_eq!(marked(&layout, Look { title: "", ..PLAIN }).unwrap().0, layout.title.x);
    }

    #[test]
    fn a_bar_too_narrow_for_a_name_shows_the_sign() {
        let theme = Theme::basic();
        for width in [60, 120, 170] {
            let narrow = Layout::of(&theme, (width, 100), Shape::Normal, Bar::Full, None);
            let (from, to) = marked(&narrow, PLAIN).unwrap();
            assert!(from >= 0 && to < narrow.frame.w, "{width}: {from} to {to}");
        }
    }

    #[test]
    fn a_region_too_narrow_for_a_name_leaves_the_mark_the_whole_bar() {
        let region = Some(Rect::new(40, 4, 60, 28));
        let layout = Layout::of(&Theme::basic(), (420, 240), Shape::Normal, Bar::Shared, region);
        let look = Look { acting: Some(ASSISTANT), ..PLAIN };
        let letters = Fixed::new();
        let mark = mark_at(&Theme::basic(), &letters, &layout, &look).unwrap();
        assert_eq!(mark.right(), layout.title.right());
        assert!(mark.w > layout.region.unwrap().w);
        let (from, to) = marked(&layout, PLAIN).unwrap();
        assert!(from >= mark.x && to < mark.right());
    }

    #[test]
    fn a_place_of_the_mark_is_the_mark_s_and_not_the_program_s_under_it() {
        let region = Some(Rect::new(0, 0, 4000, 4000));
        let look = Look { acting: Some(ASSISTANT), ..PLAIN };
        for bar in [Bar::Full, Bar::Shared] {
            let layout = Layout::of(&Theme::basic(), (420, 240), Shape::Normal, bar, region);
            let mark = mark_at(&Theme::basic(), &Fixed::new(), &layout, &look).unwrap();
            let (x, y) = (mark.x + mark.w / 2, mark.y + mark.h / 2);
            assert_eq!(layout.part_at_marked(x, y, Some(mark)), Part::Mark, "{bar:?}");
            assert_ne!(layout.part_at_marked(x, y, None), Part::Mark);
        }
        let full = Layout::of(&Theme::basic(), (420, 240), Shape::Full, Bar::Full, None);
        assert_eq!(mark_at(&Theme::basic(), &Fixed::new(), &full, &look), None);
    }

    #[test]
    fn the_mark_of_a_client_covers_the_end_of_what_a_program_draws_of_the_bar() {
        let region = Some(Rect::new(0, 0, 4000, 4000));
        let layout = Layout::of(&Theme::basic(), (420, 240), Shape::Normal, Bar::Shared, region);
        let region = layout.region.unwrap();
        let (from, to) = marked(&layout, PLAIN).unwrap();
        assert_eq!(to, region.right() - 1);
        assert!(from >= region.x + region.w / 2);
        let pixels = drawn(&layout, &Look { acting: Some(ASSISTANT), ..PLAIN }, layout.frame);
        let middle = at(&pixels, layout.frame, (from + to) / 2, region.y + region.h / 2);
        assert_eq!(middle[3], 255);
    }

    #[test]
    fn a_frame_for_a_larger_screen_has_whole_lines_as_many_pixels_wide() {
        // The line outside, the inner line, the fill, the ring and the
        // line at the content: as the theme has them where a point is
        // a pixel.
        assert_eq!(lines_at(1.0), [1, 1, 2, 1, 1]);
        // At twice the size each is twice as wide, and never between
        // two widths.
        assert_eq!(lines_at(2.0), [2, 2, 4, 2, 2]);
        // A quarter more leaves a line of one a pixel wide, and the
        // edge takes the pixel: no line is smeared over two.
        assert_eq!(lines_at(1.25), [1, 1, 3, 1, 1]);
        assert_eq!(lines_at(1.5), [2, 2, 2, 2, 2]);
        assert_eq!(lines_at(4.0), [4, 4, 8, 4, 4]);
    }

    #[test]
    fn a_larger_theme_has_every_length_and_text_a_third_or_two_thirds_larger() {
        use crate::theme::Size;
        let basic = Theme::basic();
        assert_eq!(basic.sized(Size::Normal), basic);
        let (larger, largest) = (basic.sized(Size::Larger), basic.sized(Size::Largest));
        // A bar of 36, 48 or 60 points, and a title of 15, 20 or 25.
        assert_eq!((basic.bar, larger.bar, largest.bar), (36, 48, 60));
        assert_eq!((basic.text.title, larger.text.title, largest.text.title), (150, 200, 250));
        assert_eq!((larger.text.menu, largest.text.menu), (187, 233));
        // Each to the nearest point, and a line never to none.
        assert_eq!((basic.border, larger.border, largest.border), (5, 7, 8));
        assert_eq!((larger.hairline, largest.hairline), (1, 2));
        assert_eq!(largest.panel.row, (basic.panel.row * 5 + 1) / 3);
        assert_eq!(largest.banner.width, (basic.banner.width * 5 + 1) / 3);
        assert_eq!(larger.button_widths, basic.button_widths.map(|width| (width * 4 + 1) / 3));
        // The colours are the theme's own.
        assert_eq!(
            (largest.active.fill.top, largest.ground),
            (basic.active.fill.top, basic.ground)
        );
        // A frame is laid out and drawn from it as from any theme, in
        // whole points, and on a screen that zooms in whole pixels.
        for theme in [larger, largest, largest.zoomed(Zoom::of(1.5).unwrap())] {
            let layout = Layout::of(&theme, (320, 240), Shape::Normal, Bar::Full, None);
            assert_eq!(layout.bar_rows(), theme.bar);
            assert_eq!(layout.buttons[0].h, theme.button_height);
            let bounds = layout.bounds();
            let mut pixels = vec![0xaa; Canvas::bytes_of(&bounds)];
            frame(&theme, &Fixed::new(), &layout, &PLAIN, &mut Canvas::over(bounds, &mut pixels));
            // The middle of the bar's last row is the bar's.
            let in_bar = at(&pixels, bounds, layout.frame.w / 2, layout.content.y - theme.border);
            assert_ne!(in_bar, [0xaa; 4]);
        }
        assert_eq!(largest.zoomed(Zoom::of(1.5).unwrap()).bar, 90);
    }

    #[test]
    fn a_frame_for_a_larger_screen_is_laid_out_in_that_screen_s_pixels() {
        let basic = Theme::basic();
        assert_eq!(basic.zoomed(Zoom::ONE), basic);
        let (zoom, half_more) = (Zoom::of(2.0).unwrap(), Zoom::of(1.5).unwrap());
        let twice = basic.zoomed(zoom);
        assert_eq!((twice.bar, twice.border, twice.radius), (2 * basic.bar, 10, 2 * basic.radius));
        assert_eq!((twice.hairline, basic.hairline, basic.zoomed(half_more).hairline), (2, 1, 2));
        assert_eq!(twice.text.title, 2 * basic.text.title);
        assert_eq!(twice.button_widths, basic.button_widths.map(|width| 2 * width));
        assert_eq!(twice.panel.row, 2 * basic.panel.row);
        assert_eq!(twice.banner.width, 2 * basic.banner.width);
        assert_eq!(twice.tip.below, 2 * basic.tip.below);
        // The colours are the theme's own.
        assert_eq!((twice.active.fill.top, twice.ground), (basic.active.fill.top, basic.ground));
        // Every part of the layout is where the theme's own has it,
        // twice as far out and twice as large.
        let one = normal();
        let two = Layout::of(&twice, (640, 480), Shape::Normal, Bar::Full, None);
        assert_eq!(two.frame, zoom.rect(one.frame));
        assert_eq!(two.content, zoom.rect(one.content));
        assert_eq!(two.buttons, one.buttons.map(|button| zoom.rect(button)));
        assert_eq!(
            two.strips(),
            one.strips().into_iter().map(|strip| zoom.rect(strip)).collect::<Vec<_>>()
        );
        assert_eq!(two.bar_rows(), 2 * one.bar_rows());
        // A region a program asked for is kept clear of the line at
        // the bar's top, which is two pixels there.
        let asked = Some(Rect::new(80, 0, 400, twice.bar));
        let shared = Layout::of(&twice, (640, 552), Shape::Normal, Bar::Shared, asked);
        assert_eq!(shared.region.unwrap().y, 2);
    }

    #[test]
    fn the_frame_is_the_approved_lines_from_the_outside_in() {
        let layout = normal();
        let bounds = layout.bounds();
        let pixels = drawn(&layout, &PLAIN, bounds);
        let at = |x, y| at(&pixels, bounds, x, y);
        // At the left, half way down: black, the inner line, two of
        // fill, the ring, black, the content's place.
        assert_eq!(at(-1, 150), rgb(0));
        assert_eq!(at(0, 150), rgb(0x5f_86b3));
        assert_eq!(at(1, 150), at(2, 150));
        assert_eq!(at(3, 150), rgb(0x2f_4566));
        assert_eq!(at(4, 150), rgb(0));
        assert_eq!(at(5, 150), [0; 4]);
        assert_eq!(at(324, 150), [0; 4]);
        assert_eq!(at(325, 150), rgb(0));
        assert_eq!(at(326, 150), rgb(0x2f_4566));
        assert_eq!(at(329, 150), rgb(0x5f_86b3));
        assert_eq!(at(330, 150), rgb(0));
        // Above the content: the ring, black, the content.
        assert_eq!(at(100, 34), rgb(0x2f_4566));
        assert_eq!(at(100, 35), rgb(0));
        assert_eq!(at(100, 36), [0; 4]);
        // Below it: black, the ring, two of fill, the inner line,
        // black, then the shadow for five rows.
        assert_eq!(at(100, 275), [0; 4]);
        assert_eq!(at(100, 276), rgb(0));
        assert_eq!(at(100, 277), rgb(0x2f_4566));
        assert_eq!(at(100, 278), at(100, 279));
        assert_eq!(at(100, 280), rgb(0x5f_86b3));
        assert_eq!(at(100, 281), rgb(0));
        for row in 282..287 {
            assert_eq!(at(100, row), [0, 0, 0, 89], "row {row}");
        }
        // The top: black, the inner line, the fill's first colours.
        assert_eq!(at(100, -1), rgb(0));
        assert_eq!(at(100, 0), rgb(0x5f_86b3));
        let fill = Theme::basic().active.fill;
        let colour = fill.at(1, 281);
        assert_eq!(at(100, 1), [colour.red, colour.green, colour.blue, 255]);
        // The tips of the corners are open.
        assert_eq!(at(-1, -1), [0; 4]);
        assert_eq!(at(330, -1), [0; 4]);
    }

    #[test]
    fn an_inactive_frame_is_paler_with_a_lower_shadow() {
        let layout = normal();
        let bounds = layout.bounds();
        let pixels = drawn(&layout, &Look { active: false, ..PLAIN }, bounds);
        let at = |x, y| at(&pixels, bounds, x, y);
        assert_eq!(at(0, 150), rgb(0x3f_5b7d));
        assert_eq!(at(100, 284), [0, 0, 0, 77]);
        assert_eq!(at(100, 285), [0; 4]);
        // The title is the paler colour somewhere in its rows.
        let pale = rgb(0xc9_d6e6);
        assert!((35..99).any(|x| (9..25).any(|y| at(x, y) == pale)));
    }

    #[test]
    fn the_strips_together_are_the_frame_drawn_whole() {
        let layout = normal();
        let bounds = layout.bounds();
        let whole = drawn(&layout, &PLAIN, bounds);
        let mut seen = 0;
        for strip in layout.strips() {
            let pixels = drawn(&layout, &PLAIN, strip);
            for y in strip.y..strip.bottom() {
                for x in strip.x..strip.right() {
                    assert_eq!(at(&pixels, strip, x, y), at(&whole, bounds, x, y), "({x}, {y})");
                    seen += 1;
                }
            }
        }
        // And nothing of the frame is outside them.
        let lit = whole.as_chunks::<PIXEL>().0.iter().filter(|pixel| pixel[3] != 0).count();
        assert!(seen >= lit);
        for y in bounds.y..bounds.bottom() {
            for x in bounds.x..bounds.right() {
                let held = layout.strips().iter().any(|strip| strip.contains(x, y));
                assert!(held || at(&whole, bounds, x, y) == [0; 4], "({x}, {y})");
            }
        }
    }

    #[test]
    fn the_title_is_white_over_a_black_copy_and_ends_before_the_buttons() {
        let layout = normal();
        let bounds = layout.bounds();
        let long = "A title that is far too long for a window as narrow as this one is";
        let pixels = drawn(&layout, &Look { title: long, ..PLAIN }, bounds);
        let at = |x, y| at(&pixels, bounds, x, y);
        let white = rgb(0xff_ffff);
        let columns: Vec<i32> =
            (0..330).filter(|x| (0..36).any(|y| at(*x, y) == white && *x < 200)).collect();
        assert!(*columns.first().unwrap() >= layout.title.x);
        assert!(*columns.last().unwrap() < layout.title.right());
        // Under a white pixel whose lower neighbour is not white, black.
        let (x, y) = (layout.title.x..layout.title.right())
            .flat_map(|x| (9..26).map(move |y| (x, y)))
            .find(|(x, y)| at(*x, *y) == white && at(*x, y + 1) != white)
            .unwrap();
        assert_eq!(at(x, y + 1), rgb(0));
        // With no room for more than the dots, nothing is written.
        let narrow = Layout::of(&Theme::basic(), (160, 100), Shape::Normal, Bar::Full, None);
        assert!(narrow.title.w < 32);
        let bounds = narrow.bounds();
        let pixels = drawn(&narrow, &Look { title: long, ..PLAIN }, bounds);
        let before_the_buttons = narrow.icon.right()..narrow.button(Button::Minimize).x;
        let mut title_bar = before_the_buttons.flat_map(|x| (0..36).map(move |y| (x, y)));
        assert!(title_bar.all(|(x, y)| super::tests::at(&pixels, bounds, x, y) != white));
    }

    #[test]
    fn the_buttons_are_glass_with_their_marks() {
        let layout = normal();
        let bounds = layout.bounds();
        let pixels = drawn(&layout, &PLAIN, bounds);
        let at = |x, y| at(&pixels, bounds, x, y);
        let (minimize, maximize, close) = (
            layout.button(Button::Minimize),
            layout.button(Button::Maximize),
            layout.button(Button::Close),
        );
        // The dark line at the row's ends, between two buttons and
        // below; the light ring inside it.
        let line = rgb(0x06_101f);
        assert_eq!(at(minimize.x, 10), line);
        assert_eq!(at(minimize.right() - 1, 10), line);
        assert_eq!(at(maximize.right() - 1, 10), line);
        assert_eq!(at(close.right() - 1, 10), line);
        assert_eq!(at(maximize.x + 5, 21), line);
        assert_eq!(at(minimize.x + 1, 10), rgb(0xc3_d3e6));
        assert_eq!(at(maximize.x, 10), rgb(0xc3_d3e6));
        assert_eq!(at(maximize.x + 5, 0), rgb(0xc3_d3e6));
        assert_eq!(at(maximize.x + 5, 20), rgb(0xc3_d3e6));
        assert_eq!(at(close.x + 5, 20), rgb(0xff_d2c3));
        // Close is red and the others blue, lighter above than below.
        let (red, blue) = (at(close.x + 5, 4), at(maximize.x + 3, 4));
        assert!(red[0] > red[2] && blue[2] > blue[0]);
        assert!(at(maximize.x + 3, 4)[0] > at(maximize.x + 3, 14)[0]);
        // The marks are white: minimize's line low, close's cross in
        // the middle.
        let white = rgb(0xff_ffff);
        assert_eq!(at(minimize.x + 16, 14), white);
        assert_eq!(at(close.x + 27, 10), white);
        assert_ne!(at(minimize.x + 16, 6), white);
        // The row's outer bottom corners are round: their tips show
        // the frame's fill.
        assert_ne!(at(minimize.x, 21), line);
        assert_ne!(at(close.right() - 1, 21), line);
        assert_eq!(at(minimize.x + 6, 21), line);
    }

    #[test]
    fn an_edited_window_has_a_dot_on_its_close_button_until_the_pointer_is_on_it() {
        let layout = normal();
        let bounds = layout.bounds();
        let close = layout.button(Button::Close);
        let theme = Theme::basic();
        let middle =
            (close.x + (close.w - theme.hairline) / 2, (close.y + close.h - theme.hairline) / 2);
        let plain = drawn(&layout, &PLAIN, bounds);
        let edited = drawn(&layout, &Look { edited: true, ..PLAIN }, bounds);
        let mark = theme.tone(true, false).close_mark;
        let dot = [mark.red, mark.green, mark.blue, 255];
        // The dot fills the middle and what is beside it, where the
        // cross's two strokes leave the fill.
        for (x, y) in [middle, (middle.0, middle.1 - 2), (middle.0 + 2, middle.1)] {
            assert_eq!(at(&edited, bounds, x, y), dot, "{x} {y}");
        }
        assert_ne!(at(&plain, bounds, middle.0, middle.1 - 3), dot);
        // Under the pointer it is the cross again.
        let lit = Lit::on(Some(Button::Close));
        let hot = drawn(&layout, &Look { lit, ..PLAIN }, close);
        let edited = drawn(&layout, &Look { edited: true, lit, ..PLAIN }, close);
        assert_eq!(edited, hot);
    }

    /// Where the frame of `layout` and `look` has a title that opens
    /// something.
    fn opens_at(layout: &Layout, look: Look<'_>) -> Option<Rect> {
        title_at(&Theme::basic(), &Fixed::new(), layout, &Look { opens: true, ..look })
    }

    #[test]
    fn a_dot_stands_before_the_title_of_an_edited_window() {
        let (layout, theme) = (normal(), Theme::basic());
        let edited = Look { title: "Lake trip.md", edited: true, ..PLAIN };
        let title = layout.title;
        let row = titled(&theme, &Fixed::new(), &layout, &edited, title);
        let dot = row.dot.unwrap();
        assert!(dot.x == title.x && dot.right() < row.room.x, "{dot:?}");
        let pixels = drawn(&layout, &edited, title);
        let amber = theme.tone(true, false).unsaved.unwrap();
        assert_eq!(
            at(&pixels, title, dot.x + dot.w / 2, dot.y + dot.h / 2),
            [amber.red, amber.green, amber.blue, 255]
        );
        // The title is what it is without the dot, further along.
        let bare = drawn(&layout, &Look { edited: false, ..edited }, title);
        for (x, y) in (0..60).flat_map(|x| (title.y..title.bottom()).map(move |y| (x, y))) {
            let without = at(&bare, title, title.x + x, y);
            assert_eq!(at(&pixels, title, row.room.x + x, y), without, "{x} {y}");
        }
        // An elevated frame is amber, and its dot is as its title.
        assert_eq!(theme.tone(true, true).unsaved, None);
    }

    #[test]
    fn an_arrow_follows_a_title_that_opens_something_and_a_press_is_told_from_dot_to_arrow() {
        let layout = normal();
        let title = layout.title;
        let look = Look { title: "Lake trip.md", ..PLAIN };
        assert_eq!(title_at(&Theme::basic(), &Fixed::new(), &layout, &look), None);
        let wide = Fixed::new().width(Theme::basic().text.title_face(), look.title);
        let place = opens_at(&layout, look).unwrap();
        assert_eq!((place.x, place.y, place.h), (title.x, title.y, title.h));
        assert!((8..20).contains(&(place.w - wide)), "{place:?}");
        let edited = opens_at(&layout, Look { edited: true, ..look }).unwrap();
        assert_eq!(edited.x, title.x);
        assert!((8..20).contains(&(edited.w - place.w)), "{edited:?}");
        // The arrow is in the title's color, thinner.
        let arrow = drawn(&layout, &Look { opens: true, ..look }, place);
        let [red, .., cover] = at(&arrow, place, place.right() - 3, place.y + place.h / 2 - 1);
        assert!(red > 150 && cover == 255, "{red}");
        // A long title leaves it its room, and so does the mark of a client.
        let long = Look { title: &"A long title ".repeat(9), ..PLAIN };
        assert!(opens_at(&layout, long).unwrap().right() <= title.right());
        let marked = Look { acting: Some(ASSISTANT), opens: true, ..long };
        let mark = mark_at(&Theme::basic(), &Fixed::new(), &layout, &marked).unwrap();
        assert!(opens_at(&layout, marked).unwrap().right() < mark.x);
        // Where the program draws of the bar, the title is its own.
        let region = Some(Rect::new(40, 4, 60, 28));
        let shared = Layout::of(&Theme::basic(), (420, 240), Shape::Normal, Bar::Shared, region);
        assert_eq!(opens_at(&shared, look), None);
    }

    #[test]
    fn a_button_under_the_pointer_is_brighter_and_a_pressed_one_darker() {
        let layout = normal();
        let bounds = layout.bounds();
        let plain = drawn(&layout, &PLAIN, bounds);
        let on = Lit::on(Some(Button::Maximize));
        let hot = drawn(&layout, &Look { lit: on, ..PLAIN }, bounds);
        let pressed = Look { lit: on, pressed: Some(Button::Maximize), ..PLAIN };
        let pressed = drawn(&layout, &pressed, bounds);
        let maximize = layout.button(Button::Maximize);
        let probe = (maximize.x + 3, 4);
        let red = |pixels: &[u8]| at(pixels, bounds, probe.0, probe.1)[0];
        assert!(red(&hot) > red(&plain));
        assert!(red(&pressed) < red(&plain));
        // The others stay as they were.
        let close = layout.button(Button::Close);
        assert_eq!(at(&hot, bounds, close.x + 5, 4), at(&plain, bounds, close.x + 5, 4));
        // An inactive window's close is grey, and red under the
        // pointer.
        let inactive = Look { active: false, ..PLAIN };
        let grey = at(&drawn(&layout, &inactive, bounds), bounds, close.x + 5, 4);
        assert!(grey[2] > grey[0]);
        let hot = Look { lit: Lit::on(Some(Button::Close)), ..inactive };
        let red = at(&drawn(&layout, &hot, bounds), bounds, close.x + 5, 4);
        assert!(red[0] > red[2]);
    }

    #[test]
    fn a_fill_under_the_pointer_fades_in_and_out_over_ninety_six_milliseconds() {
        let (none, close) = (Lit::NONE, Lit::on(Some(Button::Close)));
        assert_eq!(none.towards(close, 0), none);
        assert_eq!(none.towards(close, FADE_NS / 2).of(Button::Close), 127);
        assert_eq!(none.towards(close, FADE_NS), close);
        assert_eq!(none.towards(close, u64::MAX), close);
        // One button goes out as another comes in.
        let maximize = Lit::on(Some(Button::Maximize));
        let between = close.towards(maximize, FADE_NS / 4);
        assert_eq!((between.of(Button::Close), between.of(Button::Maximize)), (192, 63));
        assert_eq!(between.of(Button::Minimize), 0);
        // A fade that turns round goes on from where it is.
        assert_eq!(between.towards(close, FADE_NS / 4), close);

        // Half way, a button is between its own fill and the lit one;
        // at the end it is the lit one, to the byte.
        let layout = normal();
        let bounds = layout.bounds();
        let button = layout.button(Button::Maximize);
        let red = |lit: Lit| {
            let pixels = drawn(&layout, &Look { lit, ..PLAIN }, bounds);
            at(&pixels, bounds, button.x + 3, 4)[0]
        };
        let half = none.towards(maximize, FADE_NS / 2);
        assert!(red(none) < red(half) && red(half) < red(maximize));
    }

    #[test]
    fn a_pane_s_frame_is_square_with_lines_all_round_and_a_mark_of_its_own() {
        let theme = Theme::basic();
        let layout = Layout::of(&theme, (436, 222), Shape::Pane, Bar::Full, None);
        let bounds = layout.bounds();
        let pixels = drawn(&layout, &PLAIN, bounds);
        let at = |x, y| at(&pixels, bounds, x, y);
        // No pixel of what it lies over shows at an edge or a corner.
        let (right, bottom) = (bounds.right() - 1, bounds.bottom() - 1);
        for (x, y) in (0..=right).flat_map(|x| [(x, 0), (x, bottom)]) {
            assert_eq!(at(x, y)[3], 255, "({x}, {y})");
        }
        for (x, y) in (0..=bottom).flat_map(|y| [(0, y), (1, y), (right - 1, y), (right, y)]) {
            assert_eq!(at(x, y)[3], 255, "({x}, {y})");
        }
        assert_eq!(at(2, 36), [0; 4]);
        // Its first button has none of the marks of a window's own frame.
        let mark = |shape: Shape| {
            let layout = Layout::of(&theme, (436, 222), shape, Bar::Full, None);
            let bounds = layout.bounds();
            let pixels = drawn(&layout, &PLAIN, bounds);
            let button = layout.button(Button::Maximize);
            let side = theme.mark_side;
            let corner = (button.x + (button.w - side) / 2, button.y + (button.h - side) / 2);
            let places = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
            let marks = places.map(|(x, y)| {
                // How light it is over the button, whose shade goes by the shape.
                super::tests::at(&pixels, bounds, corner.0 + x, corner.1 + y)[0] > 128
            });
            marks.collect::<Vec<_>>()
        };
        assert!(mark(Shape::Pane).contains(&true));
        assert_ne!(mark(Shape::Pane), mark(Shape::Maximized));
        assert_ne!(mark(Shape::Pane), mark(Shape::Normal));
    }

    #[test]
    fn a_maximized_frame_is_a_square_bar_with_the_restore_mark() {
        let theme = Theme::basic();
        let layout = Layout::of(&theme, (800, 564), Shape::Maximized, Bar::Full, None);
        let bounds = layout.bounds();
        let pixels = drawn(&layout, &PLAIN, bounds);
        let at = |x, y| at(&pixels, bounds, x, y);
        // No line and no round corner: the fill from the first pixel.
        let fill = theme.active.fill.at(0, 600);
        assert_eq!(at(0, 0), [fill.red, fill.green, fill.blue, 255]);
        assert_eq!(at(799, 0), at(0, 0));
        assert_eq!(at(400, 34), rgb(0x2f_4566));
        assert_eq!(at(400, 35), rgb(0));
        assert_eq!(at(400, 36), [0; 4]);
        assert_eq!(at(0, 599), [0; 4]);
        // The mark differs from maximize's.
        let normal = Layout::of(&theme, (790, 559), Shape::Normal, Bar::Full, None);
        let other = drawn(&normal, &PLAIN, normal.bounds());
        let (here, there) = (layout.button(Button::Maximize), normal.button(Button::Maximize));
        let differs = (0..here.w).any(|across| {
            (0..here.h).any(|down| {
                at(here.x + across, down)
                    != super::tests::at(&other, normal.bounds(), there.x + across, down)
            })
        });
        assert!(differs);
    }

    #[test]
    fn a_shared_bar_has_no_title_and_is_open_where_the_program_draws() {
        let theme = Theme::basic();
        let region = Some(Rect::new(40, 4, 200, 28));
        let layout = Layout::of(&theme, (320, 276), Shape::Normal, Bar::Shared, region);
        let bounds = layout.bounds();
        let pixels = drawn(&layout, &PLAIN, bounds);
        let full = drawn(&normal(), &Look { title: "", ..PLAIN }, bounds);
        // The same frame as a full bar's with no title, but for the
        // region, which is open.
        assert_eq!(layout.frame, normal().frame);
        let region = layout.region.unwrap();
        for y in bounds.y..bounds.bottom() {
            for x in bounds.x..bounds.right() {
                let here = at(&pixels, bounds, x, y);
                if region.contains(x, y) {
                    assert_eq!(here, [0; 4], "({x}, {y})");
                } else {
                    assert_eq!(here, at(&full, bounds, x, y), "({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn under_a_shared_bars_region_lies_the_bar_as_it_is_beside_it() {
        let theme = Theme::basic();
        // A region within the bar's fill, and one down to the bar's
        // last row, where the ring and the line around the content are.
        let regions = [Rect::new(40, 4, 200, 28), Rect::new(40, 0, 200, theme.bar)];
        let looks = [true, false].map(|active| Look { title: "", active, ..PLAIN });
        for (shape, asked) in [Shape::Normal, Shape::Maximized]
            .into_iter()
            .flat_map(|shape| regions.map(|asked| (shape, Some(asked))))
        {
            // An elevated program's bar is never shared.
            for look in looks {
                let layout = Layout::of(&theme, (320, 276), shape, Bar::Shared, asked);
                // The same frame around a surface the bar's rows lower.
                let whole = Layout::of(&theme, (320, 240), shape, Bar::Full, None);
                assert_eq!(layout.frame, whole.frame);
                let bounds = layout.bounds();
                let mut under = vec![0xaa; Canvas::bytes_of(&bounds)];
                under_region(&theme, &layout, &look, &mut Canvas::over(bounds, &mut under));
                // A bar that is windowd's whole, with no title, is
                // what a shared one is beside its region.
                let full = drawn(&whole, &look, bounds);
                let region = layout.region.unwrap();
                for y in bounds.y..bounds.bottom() {
                    for x in bounds.x..bounds.right() {
                        let here = at(&under, bounds, x, y);
                        if region.contains(x, y) {
                            assert_eq!(here, at(&full, bounds, x, y), "({x}, {y}) of {shape:?}");
                        } else {
                            assert_eq!(here, [0; 4], "({x}, {y}) of {shape:?}");
                        }
                    }
                }
                // With no region there is nothing under it.
                let mut none = vec![0xaa; Canvas::bytes_of(&bounds)];
                under_region(&theme, &whole, &look, &mut Canvas::over(bounds, &mut none));
                assert!(none.iter().all(|byte| *byte == 0));
            }
        }
    }

    #[test]
    fn the_frame_under_a_header_is_one_piece_with_the_bar_and_the_sides() {
        let theme = Theme::basic();
        let region = Some(Rect::new(40, 0, 200, theme.bar));
        for shape in [Shape::Normal, Shape::Maximized] {
            let layout = Layout::of(&theme, (320, 276), shape, Bar::Shared, region).extended(34);
            let bounds = layout.bounds();
            let mut under = vec![0xaa; Canvas::bytes_of(&bounds)];
            under_region(&theme, &layout, &PLAIN, &mut Canvas::over(bounds, &mut under));
            let frame = drawn(&layout, &PLAIN, bounds);
            let (glass, page) = (layout.glass.unwrap(), layout.page());
            let fill = theme.tone(true, false).fill;
            for y in bounds.y..bounds.bottom() {
                for x in bounds.x..bounds.right() {
                    let here = at(&under, bounds, x, y);
                    if !layout.over_frame().any(|part| part.contains(x, y)) {
                        assert_eq!(here, [0; 4], "({x}, {y}) of {shape:?}");
                    } else if y < page.y - 2 {
                        // The bar's fill goes on: no line is between.
                        let colour = fill.at(y, layout.frame.h);
                        let there = [colour.red, colour.green, colour.blue, colour.cover];
                        assert_eq!(here, there, "({x}, {y}) of {shape:?}");
                    }
                }
            }
            // The line around the page is above it, on the header's last
            // rows, and goes on down its sides in the frame.
            let line = theme.content_line;
            let line = [line.red, line.green, line.blue, line.cover];
            assert_eq!(at(&under, bounds, glass.x + 9, page.y - 1), line);
            if shape == Shape::Normal {
                assert_eq!(at(&frame, bounds, page.x - 1, page.y), line);
                assert_ne!(at(&frame, bounds, page.x - 1, glass.y), line);
            }
        }
    }

    #[test]
    fn an_elevated_frame_is_amber_on_every_side_in_front_or_not() {
        let layout = normal();
        let bounds = layout.bounds();
        for (look, line) in [(ELEVATED, 0xd9_a441), (Look { active: false, ..ELEVATED }, 0x8f_7234)]
        {
            let pixels = drawn(&layout, &look, bounds);
            let at = |x, y| at(&pixels, bounds, x, y);
            // The same lines as any frame's, from the outside in, in
            // its own colours: at the left, the right, the top and
            // the bottom.
            assert_eq!(at(-1, 150), rgb(0));
            assert_eq!(at(0, 150), rgb(line));
            assert_eq!(at(3, 150), rgb(0x6b_4e1b));
            assert_eq!(at(4, 150), rgb(0));
            assert_eq!(at(5, 150), [0; 4]);
            assert_eq!(at(326, 150), rgb(0x6b_4e1b));
            assert_eq!(at(329, 150), rgb(line));
            assert_eq!(at(100, 0), rgb(line));
            assert_eq!(at(100, 34), rgb(0x6b_4e1b));
            assert_eq!(at(100, 277), rgb(0x6b_4e1b));
            assert_eq!(at(100, 280), rgb(line));
            // Nothing of it is a blue: every pixel of the frame that
            // covers all is at least as red as it is blue, but for the
            // white and black of its words and marks.
            for y in 0..layout.frame.h {
                for x in 0..layout.frame.w {
                    let [red, _, blue, cover] = at(x, y);
                    assert!(cover < 255 || red >= blue, "({x}, {y})");
                }
            }
            // The buttons' line is the dark amber.
            let minimize = layout.button(Button::Minimize);
            assert_eq!(at(minimize.x, 10), rgb(0x1a_1003));
        }
        // Close stays red in front, and is red under the pointer behind.
        let close = layout.button(Button::Close);
        let front = drawn(&layout, &ELEVATED, bounds);
        assert_eq!(at(&front, bounds, close.x + 5, 20), rgb(0xff_d2c3));
        let behind = Look { active: false, lit: Lit::on(Some(Button::Close)), ..ELEVATED };
        let [red, _, blue, _] = at(&drawn(&layout, &behind, bounds), bounds, close.x + 5, 4);
        assert!(red > blue + 60);
    }

    #[test]
    fn an_elevated_frame_has_its_shield_and_its_word_before_the_title() {
        let theme = Theme::basic();
        let layout = Layout::of(&theme, (480, 240), Shape::Normal, Bar::Full, None);
        let bounds = layout.bounds();
        let pixels = drawn(&layout, &ELEVATED, bounds);
        let at = |x, y| at(&pixels, bounds, x, y);
        // The shield: its fill in the middle of the icon's place above
        // the tick, its dark edge at the top of its round, and its
        // corners open to the frame.
        let icon = layout.icon;
        let middle = icon.x + icon.w / 2;
        assert_eq!(at(middle, icon.y + 4), rgb(0xf2_cb78));
        let dark = |[red, green, blue, _]: [u8; 4]| red < 0x60 && green < 0x50 && blue < 0x30;
        assert!(dark(at(middle, icon.y + 1)));
        assert!((icon.y + 8..icon.y + 13).any(|y| dark(at(middle, y))));
        let fill = theme.elevated.active.fill.at(icon.y + icon.h - 1, layout.frame.h);
        assert_eq!(at(icon.x, icon.y + icon.h - 1), [fill.red, fill.green, fill.blue, 255]);
        // The word in its box: the box's line, its dark fill, and the
        // letters in their pale amber, on the title's rows.
        let width = 13 * 8 + 16;
        let around = Rect::new(layout.title.x, (layout.title.h - 22) / 2, width, 22);
        assert_eq!(at(around.x + 10, around.y), rgb(0xd9_a441));
        assert_eq!(at(around.x, around.y + 10), rgb(0xd9_a441));
        assert_eq!(at(around.x + 1, around.y + 10), rgb(0x2a_1c06));
        assert_eq!(at(around.right() - 1, around.y + 10), rgb(0xd9_a441));
        let lettered = |from: i32, to: i32, colour: u32| {
            (from..to).filter(|x| (9..25).any(|y| at(*x, y) == rgb(colour))).collect::<Vec<i32>>()
        };
        let word = lettered(around.x, around.right(), 0xff_e2a6);
        assert!(*word.first().unwrap() >= around.x + 8);
        assert!(*word.last().unwrap() < around.right() - 8);
        // The title follows the box, in white as any title.
        let title = lettered(0, layout.button(Button::Minimize).x, 0xff_ffff);
        assert_eq!(*title.first().unwrap() / 8 * 8, (around.right() + theme.title_gap) / 8 * 8);
        assert!(*title.last().unwrap() < layout.title.right());
        // Behind another window, the same in its quieter colours.
        let behind = drawn(&layout, &Look { active: false, ..ELEVATED }, bounds);
        assert_eq!(super::tests::at(&behind, bounds, middle, icon.y + 4), rgb(0xb8_944e));
        assert_eq!(super::tests::at(&behind, bounds, around.x + 10, around.y), rgb(0x8f_7234));
        // A frame that is not elevated has neither.
        let plain = drawn(&layout, &PLAIN, bounds);
        assert_ne!(super::tests::at(&plain, bounds, middle, icon.y + 4), rgb(0xf2_cb78));
        assert_ne!(super::tests::at(&plain, bounds, around.x + 10, around.y), rgb(0xd9_a441));
    }

    #[test]
    fn a_title_bar_too_narrow_for_the_word_keeps_its_colours_and_its_shield() {
        let theme = Theme::basic();
        let narrow = Layout::of(&theme, (230, 100), Shape::Normal, Bar::Full, None);
        assert!(narrow.title.w < 13 * 8 + 16 && narrow.title.w > 40);
        let bounds = narrow.bounds();
        let pixels = drawn(&narrow, &Look { title: "Disks", ..ELEVATED }, bounds);
        let at = |x, y| at(&pixels, bounds, x, y);
        assert_eq!(at(0, 60), rgb(0xd9_a441));
        assert_eq!(at(narrow.icon.x + narrow.icon.w / 2, narrow.icon.y + 4), rgb(0xf2_cb78));
        // No box, and the title in its whole place.
        let title = narrow.title;
        let box_colours = [rgb(0x2a_1c06), rgb(0xff_e2a6)];
        let in_title = (title.x..title.right()).flat_map(|x| (0..36).map(move |y| (x, y)));
        assert!(in_title.clone().all(|(x, y)| !box_colours.contains(&at(x, y))));
        let white = rgb(0xff_ffff);
        let first = in_title.clone().find(|&(x, y)| at(x, y) == white).unwrap();
        assert!(first.0 < title.x + 8);
    }
    /// The built-in theme for frames of glass, dark.
    fn glass() -> Theme {
        let source = crate::theme::Source::built_in();
        source.theme(crate::theme::Chosen { glass: true, ..source.first() })
    }

    fn of_glass(shape: Shape) -> Layout {
        Layout::of(&glass(), (320, 240), shape, Bar::Full, None)
    }

    /// What a frame of glass of `layout` and `look` is over `beneath`
    /// on a canvas of `rect`.
    fn glazed(layout: &Layout, look: &Look<'_>, beneath: &Beneath, rect: Rect) -> Vec<u8> {
        let mut pixels = vec![0xaa; Canvas::bytes_of(&rect)];
        let canvas = &mut Canvas::over(rect, &mut pixels);
        frame_over(&glass(), &Fixed::new(), layout, look, beneath, canvas);
        pixels
    }

    #[test]
    fn a_frame_of_glass_shows_what_lies_beneath_it_through_its_tint() {
        let layout = of_glass(Shape::Normal);
        let bounds = layout.bounds();
        let (dark, bright) = (
            Beneath::plain(Colour::rgb(0x10_1010), 100, 100),
            Beneath::plain(Colour::rgb(0xf0_e0d0), 100, 100),
        );
        let over_dark = glazed(&layout, &PLAIN, &dark, bounds);
        let over_bright = glazed(&layout, &PLAIN, &bright, bounds);
        // In the border, half way down: every pixel covers all, and is
        // brighter over the bright than over the dark, and is neither
        // of them.
        let (x, y) = (3, layout.frame.h / 2);
        let (low, high) = (at(&over_dark, bounds, x, y), at(&over_bright, bounds, x, y));
        assert_eq!((low[3], high[3]), (255, 255));
        assert!(high[0] > low[0] + 60 && high[1] > low[1] + 60, "{low:?} {high:?}");
        assert!(high[0] < 0xf0 && low[2] > 0x10, "{low:?} {high:?}");
        // The content is open, as in any frame.
        let inside = (layout.content.x + 5, layout.content.y + 5);
        assert_eq!(at(&over_bright, bounds, inside.0, inside.1), [0; 4]);
        // A frame drawn with nothing known of what is beneath is over
        // the desktop's own colour.
        let mut pixels = vec![0xaa; Canvas::bytes_of(&bounds)];
        frame(&glass(), &Fixed::new(), &layout, &PLAIN, &mut Canvas::over(bounds, &mut pixels));
        let pane = glass().pane.unwrap();
        let ground = Beneath::plain(glass().ground, pane.saturate[0], pane.brighten[0]);
        assert_eq!(pixels, glazed(&layout, &PLAIN, &ground, bounds));
    }

    #[test]
    fn the_shadow_of_a_frame_of_glass_fades_out_around_it() {
        let layout = of_glass(Shape::Normal);
        let bounds = layout.bounds();
        let beneath = Beneath::plain(Colour::rgb(0x20_3040), 100, 100);
        let pixels = glazed(&layout, &Look { active: false, ..PLAIN }, &beneath, bounds);
        // Below the box, in the middle: black, less and less of it, to
        // nothing at the last row.
        let x = layout.frame.w / 2;
        let below: Vec<[u8; 4]> =
            (layout.frame.h + 1..bounds.bottom()).map(|y| at(&pixels, bounds, x, y)).collect();
        assert!(below[0][3] > 60, "{:?}", below[0]);
        assert!(below.is_sorted_by(|one, next| one[3] >= next[3]), "{below:?}");
        assert_eq!(below.last().unwrap()[3], 0);
        assert!(below.iter().all(|pixel| pixel[..3] == [0; 3]));
        // It lies lower than the box: there is more of it below than
        // above.
        let above = at(&pixels, bounds, x, -3);
        assert!(above[3] < at(&pixels, bounds, x, layout.frame.h + 2)[3]);
        // The window the person works in has a warm light around it.
        let active = glazed(&layout, &PLAIN, &beneath, bounds);
        let [red, _, blue, cover] = at(&active, bounds, x, -3);
        assert!(cover > 0 && red > blue, "{:?}", at(&active, bounds, x, -3));
    }

    #[test]
    fn the_strips_and_the_halo_of_a_frame_of_glass_are_the_frame_drawn_whole() {
        let theme = glass();
        let beneath = Beneath::plain(Colour::rgb(0x40_6080), 100, 100);
        for look in [PLAIN, Look { active: false, ..PLAIN }] {
            let layout = of_glass(Shape::Normal);
            let bounds = layout.bounds();
            let whole = glazed(&layout, &look, &beneath, bounds);
            // The strips are the box and nothing around it.
            for strip in layout.strips() {
                assert_eq!(strip.shared(&layout.frame), strip);
                let pixels = glazed(&layout, &look, &beneath, strip);
                for y in strip.y..strip.bottom() {
                    for x in strip.x..strip.right() {
                        assert_eq!(
                            at(&pixels, strip, x, y),
                            at(&whole, bounds, x, y),
                            "({x}, {y})"
                        );
                    }
                }
            }
            // What is around the box is the halo's.
            let around = layout.halo();
            assert_eq!(around.len(), 4);
            for part in &around {
                assert!(part.shared(&layout.frame).is_empty());
                let mut pixels = vec![0xaa; Canvas::bytes_of(part)];
                halo(&theme, &layout, &look, &mut Canvas::over(*part, &mut pixels));
                for y in part.y..part.bottom() {
                    for x in part.x..part.right() {
                        assert_eq!(
                            at(&pixels, *part, x, y),
                            at(&whole, bounds, x, y),
                            "({x}, {y})"
                        );
                    }
                }
            }
            for y in bounds.y..bounds.bottom() {
                for x in bounds.x..bounds.right() {
                    let held =
                        layout.strips().iter().chain(&around).any(|part| part.contains(x, y));
                    assert!(held || at(&whole, bounds, x, y) == [0; 4], "({x}, {y})");
                }
            }
        }
    }

    #[test]
    fn only_a_frame_of_glass_that_is_not_maximized_has_a_halo() {
        assert_eq!(normal().halo(), []);
        assert_eq!(of_glass(Shape::Maximized).halo(), []);
        assert_eq!(of_glass(Shape::Maximized).bounds(), of_glass(Shape::Maximized).frame);
        let layout = normal();
        let part = Rect::new(-20, -20, 360, 20);
        let mut pixels = vec![0xaa; Canvas::bytes_of(&part)];
        halo(&Theme::basic(), &layout, &PLAIN, &mut Canvas::over(part, &mut pixels));
        assert!(pixels.iter().all(|byte| *byte == 0));
        // A maximized frame of glass is glass to its square corners.
        let layout = of_glass(Shape::Maximized);
        let (dark, bright) = (
            Beneath::plain(Colour::rgb(0x10_1010), 100, 100),
            Beneath::plain(Colour::rgb(0xf0_e0d0), 100, 100),
        );
        let over_dark = glazed(&layout, &PLAIN, &dark, layout.frame);
        let over_bright = glazed(&layout, &PLAIN, &bright, layout.frame);
        let corner = (at(&over_dark, layout.frame, 0, 0), at(&over_bright, layout.frame, 0, 0));
        assert_eq!((corner.0[3], corner.1[3]), (255, 255));
        assert_ne!(corner.0, corner.1);
    }

    #[test]
    fn an_elevated_frame_of_glass_shows_nothing_through() {
        let layout = of_glass(Shape::Normal);
        let (dark, bright) = (
            Beneath::plain(Colour::rgb(0x10_1010), 100, 100),
            Beneath::plain(Colour::rgb(0xf0_e0d0), 100, 100),
        );
        for strip in layout.strips() {
            assert_eq!(
                glazed(&layout, &ELEVATED, &dark, strip),
                glazed(&layout, &ELEVATED, &bright, strip)
            );
        }
    }

    #[test]
    fn a_title_on_glass_has_its_shadow_all_around_its_letters() {
        let layout = of_glass(Shape::Normal);
        let beneath = Beneath::plain(Colour::rgb(0xf0_f0f0), 100, 100);
        let bar = Rect::new(0, 0, layout.frame.w, layout.content.y);
        let with = glazed(&layout, &PLAIN, &beneath, bar);
        let without = glazed(&layout, &Look { title: "", ..PLAIN }, &beneath, bar);
        // Left of the first letter and above it the bar is darker than
        // a bar with no title, and no letter is there.
        let title = layout.title;
        let letters = &Fixed::new();
        let top = middle(letters, glass().text.title_face(), title.y, title.h);
        let darker = |x: i32, y: i32| {
            let (one, other) = (at(&with, bar, x, y), at(&without, bar, x, y));
            one[0] < other[0] && one[1] < other[1] && one[2] < other[2]
        };
        assert!(darker(title.x - 2, top + 4), "left of the title");
        assert!(darker(title.x + 4, top - 2), "above the title");
        // Far from the title nothing differs.
        let far = (layout.button(Button::Minimize).x - 4, top + 4);
        assert_eq!(at(&with, bar, far.0, far.1), at(&without, bar, far.0, far.1));
    }

    #[test]
    fn a_button_on_glass_under_the_pointer_glows_onto_the_frame_beside_it() {
        let layout = of_glass(Shape::Normal);
        let beneath = Beneath::plain(Colour::rgb(0x20_3040), 100, 100);
        let bar = Rect::new(0, 0, layout.frame.w, layout.content.y);
        let cold = glazed(&layout, &PLAIN, &beneath, bar);
        let lit = Look { lit: Lit::on(Some(Button::Minimize)), ..PLAIN };
        let warm = glazed(&layout, &lit, &beneath, bar);
        let button = layout.button(Button::Minimize);
        let beside = (button.x - 2, button.y + button.h / 2);
        let (one, other) = (at(&cold, bar, beside.0, beside.1), at(&warm, bar, beside.0, beside.1));
        assert!(other[2] > one[2] + 8, "{one:?} {other:?}");
        // Half lit, it glows less; and far from it nothing differs.
        let half = Lit::NONE.towards(Lit::on(Some(Button::Minimize)), FADE_NS / 2);
        let half = Look { lit: half, ..PLAIN };
        let half = at(&glazed(&layout, &half, &beneath, bar), bar, beside.0, beside.1);
        assert!(one[2] < half[2] && half[2] < other[2], "{one:?} {half:?} {other:?}");
        let far = (layout.title.x, 2);
        assert_eq!(at(&cold, bar, far.0, far.1), at(&warm, bar, far.0, far.1));
        // No light is above the frame's top or in the content.
        let bounds = layout.bounds();
        let (cold, warm) =
            (glazed(&layout, &PLAIN, &beneath, bounds), glazed(&layout, &lit, &beneath, bounds));
        for x in bounds.x..bounds.right() {
            assert_eq!(at(&cold, bounds, x, -1), at(&warm, bounds, x, -1), "{x}");
        }
        let inside = (button.x, layout.content.y + 1);
        assert_eq!(at(&warm, bounds, inside.0, inside.1), [0; 4]);
    }

    #[test]
    fn under_a_shared_bars_region_on_glass_lies_the_glass() {
        let theme = glass();
        let region = Rect::new(60, 4, 120, 26);
        let layout = Layout::of(&theme, (320, 240), Shape::Normal, Bar::Shared, Some(region));
        let region = layout.region.unwrap();
        let beneath = Beneath::plain(Colour::rgb(0xf0_e0d0), 100, 100);
        let mut pixels = vec![0xaa; Canvas::bytes_of(&region)];
        let canvas = &mut Canvas::over(region, &mut pixels);
        under_region_over(&theme, &layout, &PLAIN, &beneath, canvas);
        // It is the bar as a frame with no region has it there.
        let whole = Layout::of(&theme, (320, 240), Shape::Normal, Bar::Shared, None);
        let bar = glazed(&whole, &Look { title: "", ..PLAIN }, &beneath, region);
        assert_eq!(pixels, bar);
    }
}
