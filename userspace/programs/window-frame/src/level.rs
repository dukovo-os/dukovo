// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The level: a small box that windowd shows over the windows, and
//! sessiond(8) over the sign-in and lock screens, near the bottom of a
//! screen for a moment when the brightness changes, the touchpad key
//! turns the touchpad on or off, or the charger is plugged in or
//! pulled.
//!
//! [`size`] says how large a level is, [`place`] where it goes on a
//! screen and [`draw`] draws it; what a screen reader says of it is
//! [`spoken`]. The box holds an icon, and beside it a bar with its
//! percent, or a word in their place. From the back: the shadow, the
//! box's line, its fill, the icon and the rest. When the box shows,
//! and for how long, is the caller's to know.
//!
//! [`battery`] is the battery icon alone, which the sign-in screens
//! also draw in their corner in their own colors.

use crate::canvas::{Canvas, Colour, Line, Rect, all_round};
use crate::draw::Stroke;
use crate::letters::{Letters, middle};
use crate::panel::{cast, with_shadow};
use crate::theme::{self, Theme};

/// What a level shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// A sun: the screen's brightness.
    Brightness,
    /// A speaker, crossed out while the sound is muted.
    Speaker {
        /// Whether the sound is muted.
        muted: bool,
    },
    /// A battery, with a bolt while the charger is plugged in.
    Battery {
        /// Whether the charger is plugged in.
        charging: bool,
    },
    /// A touchpad, crossed out while it is off.
    Touchpad {
        /// Whether the touchpad is on.
        on: bool,
    },
}

/// Beside the icon: a bar and its percent, or a word in their place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shows {
    /// The bar filled to this many percent, and the percent.
    Percent(u8),
    /// A word, in the place of the bar and the percent.
    Word(&'static str),
}

/// A level: its icon and what is beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    /// The icon.
    pub icon: Icon,
    /// What is beside it.
    pub shows: Shows,
}

/// The side of the box the icons are given in.
const ICON_BOX: f32 = 28.0;

/// The sun's disc has this diameter, in the icon's box.
const SUN_DIAMETER: f32 = 11.0;

/// The sun's eight rays, which run out from its disc.
const SUN_RAYS: [Stroke; 8] = [
    ((14.0, 2.0), (14.0, 5.5)),
    ((14.0, 22.5), (14.0, 26.0)),
    ((2.0, 14.0), (5.5, 14.0)),
    ((22.5, 14.0), (26.0, 14.0)),
    ((5.5, 5.5), (8.0, 8.0)),
    ((20.0, 20.0), (22.5, 22.5)),
    ((5.5, 22.5), (8.0, 20.0)),
    ((20.0, 8.0), (22.5, 5.5)),
];

/// The width of the rays' strokes.
const SUN_STROKE: f32 = 2.2;

/// The speaker's magnet, a box in the icon's box, and its cone, two
/// triangles that open from it.
const SPEAKER_MAGNET: (f32, f32, f32, f32) = (3.0, 10.0, 6.0, 8.0);
const SPEAKER_CONE: [[(f32, f32); 3]; 2] =
    [[(9.0, 10.0), (15.0, 4.0), (15.0, 24.0)], [(9.0, 10.0), (15.0, 24.0), (9.0, 18.0)]];

/// The two waves before the speaker, each of three strokes.
const SPEAKER_WAVES: [Stroke; 6] = [
    ((18.0, 10.5), (19.5, 14.0)),
    ((19.5, 14.0), (18.0, 17.5)),
    ((20.5, 10.5), (21.5, 7.0)),
    ((21.5, 7.0), (24.5, 14.0)),
    ((24.5, 14.0), (21.5, 21.0)),
    ((21.5, 21.0), (20.5, 17.5)),
];

/// The stroke across the speaker that is muted.
const SPEAKER_OFF: Stroke = ((5.0, 24.0), (25.0, 4.0));

/// The widths of the waves' strokes and of the one across.
const SPEAKER_STROKES: (f32, f32) = (1.8, 2.6);

/// The width and the height of the battery icon's box, in points.
pub const BATTERY_BOX: (i32, i32) = (34, 16);

/// The battery's body: its left, its top, its width and its height in
/// the battery's box.
const BATTERY_BODY: (f32, f32, f32, f32) = (1.0, 1.0, 28.0, 14.0);

/// The radius of the body's corners, and the width of its outline.
const BATTERY_BODY_SHAPE: (f32, f32) = (2.5, 1.6);

/// The nub at the body's right end.
const BATTERY_NUB: (f32, f32, f32, f32) = (30.0, 5.0, 3.0, 6.0);

/// The charge when the battery is full: its left, its top, its width
/// and its height.
const BATTERY_CHARGE: (f32, f32, f32, f32) = (3.0, 3.0, 24.0, 10.0);

/// The percent at or under which the charge is a warning, and the
/// percent at or under which it is wrong: `supplies::LOW` and
/// `supplies::VERY_LOW`, at which sessiond warns, which this drawing
/// crate does not depend on.
const LOW: (u8, u8) = (10, 5);

/// The corners of the bolt, which is cut into the triangles it is
/// filled by, because a shape is filled only where it bulges nowhere
/// inwards.
const BOLT: [(f32, f32); 7] =
    [(15.0, 2.0), (10.0, 9.0), (14.0, 9.0), (12.0, 14.0), (18.0, 8.0), (14.0, 8.0), (16.0, 4.0)];

/// The triangles of [`BOLT`], by the places of their corners in it.
const BOLT_TRIANGLES: [[usize; 3]; 5] = [[0, 1, 5], [1, 2, 5], [0, 5, 6], [2, 3, 4], [2, 4, 5]];

/// How far the bolt's edge reaches outside its outline.
const BOLT_EDGE: f32 = 0.6;

/// The touchpad: the pad's left, top, width and height in the icon's
/// box, and the radius of its corners.
const PAD: (f32, f32, f32, f32, f32) = (3.0, 5.0, 22.0, 18.0, 3.0);

/// The line across the lower part of the pad that sets the buttons
/// off, and the stroke that crosses the pad out.
const PAD_BUTTONS: Stroke = ((3.0, 17.0), (25.0, 17.0));

/// See [`PAD_BUTTONS`].
const PAD_OFF: Stroke = ((4.0, 25.0), (24.0, 3.0));

/// The widths of the pad's outline, of its line and of the stroke that
/// crosses it out.
const PAD_STROKES: (f32, f32, f32) = (1.8, 1.6, 2.4);

/// The colors a battery is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatteryColors {
    /// The outline and the nub.
    pub outline: Colour,
    /// What fills the body behind the charge.
    pub back: Colour,
    /// The charge when it is plenty.
    pub good: Colour,
    /// The charge at 10 percent or less.
    pub warn: Colour,
    /// The charge at 5 percent or less.
    pub wrong: Colour,
    /// The bolt of a battery that charges: its fill and its edge.
    pub bolt: [Colour; 2],
}

impl BatteryColors {
    /// The colors the charge has at `percent`.
    fn charge(&self, percent: u8) -> Colour {
        if percent <= LOW.1 {
            self.wrong
        } else if percent <= LOW.0 {
            self.warn
        } else {
            self.good
        }
    }
}

/// The battery's colors in a theme's level.
fn colors_of(level: &theme::Level) -> BatteryColors {
    BatteryColors {
        outline: level.icon_line,
        back: level.icon_back,
        good: level.good,
        warn: level.warn,
        wrong: level.wrong,
        bolt: level.bolt,
    }
}

/// The width and the height of the level written in `letters`, with
/// the rows of its shadow.
pub fn size(theme: &Theme, letters: &dyn Letters) -> (i32, i32) {
    let (level, face) = (&theme.level, theme.text.level_face());
    let content = level.icon_side.max(letters.rows(face));
    let height = 2 * (theme.hairline + level.padding.1) + content;
    (level.width, height + level.shadow_rows)
}

/// The rectangle the level is drawn in, from its box's own top left
/// corner: the box and its shadow, which in a theme read for frames of
/// glass lies on every side of it (ADR 0879).
pub fn bounds(theme: &Theme, letters: &dyn Letters) -> Rect {
    let (width, height) = size(theme, letters);
    let rows = theme.level.shadow_rows;
    with_shadow(theme, Rect::new(0, 0, width, height - rows), rows)
}

/// Where the top left corner of a box `size` large goes on `screen`:
/// in the middle of its width, its bottom [`theme::Level::lift`] above
/// the screen's bottom, and as near to that as leaves the box whole on
/// the screen.
pub fn place(theme: &Theme, size: (i32, i32), screen: Rect) -> (i32, i32) {
    let within = |at: i32, size: i32, from: i32, room: i32| at.min(from + room - size).max(from);
    let boxed = size.1 - theme.level.shadow_rows;
    let (x, y) = (screen.x + (screen.w - size.0) / 2, screen.bottom() - theme.level.lift - boxed);
    (within(x, size.0, screen.x, screen.w), within(y, size.1, screen.y, screen.h))
}

/// What a screen reader says of `level`.
pub fn spoken(level: &Level) -> String {
    let name = match level.icon {
        Icon::Touchpad { on } => return format!("Touchpad {}", if on { "on" } else { "off" }),
        Icon::Brightness => "Brightness",
        Icon::Speaker { muted: true } => return "Muted".to_owned(),
        Icon::Speaker { muted: false } => "Volume",
        Icon::Battery { charging: true } => "Charging",
        Icon::Battery { charging: false } => "On battery",
    };
    match level.shows {
        Shows::Percent(percent) => format!("{name} {percent} percent"),
        Shows::Word(word) => format!("{name} {word}"),
    }
}

/// Where the parts of the level are, from its box's top left corner.
struct Parts {
    icon: Rect,
    /// The bar, with its line, and the column the percent is written
    /// at the right of.
    bar: Rect,
    column: Rect,
    /// The row words are written at, and the column the word that
    /// takes the bar's place starts at.
    words: (i32, i32),
}

/// Where the parts of the level are in a box of the height `height`.
fn parts(theme: &Theme, letters: &dyn Letters, height: i32) -> Parts {
    let (level, line) = (&theme.level, theme.hairline);
    let (aside, above) = (line + level.padding.0, line + level.padding.1);
    let room = height - 2 * above;
    let icon =
        Rect::new(aside, above + (room - level.icon_side) / 2, level.icon_side, level.icon_side);
    let column =
        Rect::new(level.width - aside - level.percent_width, above, level.percent_width, room);
    let start = icon.right() + level.gap;
    let bar = Rect::new(
        start,
        above + (room - level.bar_height) / 2,
        column.x - level.gap - start,
        level.bar_height,
    );
    let row = middle(letters, theme.text.level_face(), above, room);
    Parts { icon, bar, column, words: (start, row) }
}

/// Draws `level`, written in `letters`, on a canvas of its [`bounds`].
/// What the canvas held is gone.
pub fn draw(theme: &Theme, letters: &dyn Letters, level: &Level, canvas: &mut Canvas<'_>) {
    let (sizes, face) = (&theme.level, theme.text.level_face());
    let (width, height) = size(theme, letters);
    let around = Rect::new(0, 0, width, height - sizes.shadow_rows);
    let line = theme.hairline;
    canvas.clear();
    cast(theme, around, sizes.radius, (sizes.shadow_rows, sizes.shadow), canvas);
    // The fill reaches under the line and the line lies over it, so
    // that a fill one sees through shows what is behind the box and
    // not the line's color.
    canvas.round(around, all_round(sizes.radius), |y| sizes.fill.at(y, around.h));
    canvas.ring(around, sizes.radius, line, sizes.line);
    let parts = parts(theme, letters, around.h);
    draw_icon(canvas, sizes, level.icon, parts.icon, shows_percent(level.shows));
    match level.shows {
        Shows::Percent(percent) => {
            draw_bar(canvas, theme, parts.bar, percent);
            let words = format!("{}%", percent.min(100));
            let left = parts.column.right() - letters.width(face, &words);
            letters.write(canvas, (left, parts.words.1), face, &words, sizes.words);
        }
        Shows::Word(word) => letters.write(canvas, parts.words, face, word, sizes.words),
    }
}

/// The percent a battery's charge is drawn at: that of the level, and
/// full where none is shown.
fn shows_percent(shows: Shows) -> u8 {
    match shows {
        Shows::Percent(percent) => percent.min(100),
        Shows::Word(_) => 100,
    }
}

/// Draws the bar in the box `bar`, filled to `percent`.
fn draw_bar(canvas: &mut Canvas<'_>, theme: &Theme, bar: Rect, percent: u8) {
    let (sizes, line) = (&theme.level, theme.hairline);
    let radius = sizes.bar_radius;
    canvas.round(bar, all_round(radius), |_| sizes.track_line);
    let track = bar.grown(-line);
    canvas.round(track, all_round((radius - line).max(0)), |_| sizes.track);
    let width = track.w * i32::from(percent.min(100)) / 100;
    if width == 0 {
        return;
    }
    let filled = Rect::new(track.x, track.y, width, track.h);
    let [from, to] = sizes.bar;
    canvas.round_each(filled, (radius - line).max(0), |x, _| {
        from.towards(to, ((x - filled.x) * 255 / (width - 1).max(1)).clamp(0, 255) as u8)
    });
}

/// Draws `icon` in the box `at`; a battery's charge is `percent`.
fn draw_icon(canvas: &mut Canvas<'_>, sizes: &theme::Level, icon: Icon, at: Rect, percent: u8) {
    let scale = at.w as f32 / ICON_BOX;
    match icon {
        Icon::Brightness => draw_sun(canvas, sizes, at, scale),
        Icon::Speaker { muted } => draw_speaker(canvas, sizes, at, scale, muted),
        Icon::Battery { charging } => {
            let (width, height) =
                (scaled(BATTERY_BOX.0 as f32, scale), scaled(BATTERY_BOX.1 as f32, scale));
            // The battery is wider than the icon's box, and centered in it.
            let corner = (at.x + (at.w - width) / 2, at.y + (at.h - height) / 2);
            battery(canvas, corner, scale, percent, charging, &colors_of(sizes));
        }
        Icon::Touchpad { on } => draw_touchpad(canvas, sizes, at, scale, on),
    }
}

/// `length` points at `scale` pixels to a point, to the nearest pixel.
fn scaled(length: f32, scale: f32) -> i32 {
    (length * scale).round() as i32
}

/// The sun: a disc in the middle of `at` and its rays.
fn draw_sun(canvas: &mut Canvas<'_>, sizes: &theme::Level, at: Rect, scale: f32) {
    let across = scaled(SUN_DIAMETER, scale);
    let disc = Rect::new(at.x + (at.w - across) / 2, at.y + (at.h - across) / 2, across, across);
    canvas.round(disc, all_round(across / 2), |_| sizes.sun);
    let point = |(x, y): (f32, f32)| (at.x as f32 + x * scale, at.y as f32 + y * scale);
    let rays: Vec<Line> =
        SUN_RAYS.iter().map(|&(from, to)| Line { from: point(from), to: point(to) }).collect();
    canvas.stroke(&rays, SUN_STROKE * scale, sizes.sun);
}

/// The speaker: its magnet and cone and, before them, its waves, or a
/// stroke across all of it while the sound is muted.
fn draw_speaker(canvas: &mut Canvas<'_>, sizes: &theme::Level, at: Rect, scale: f32, muted: bool) {
    let (x, y, w, h) = SPEAKER_MAGNET;
    let magnet = Rect::new(
        at.x + scaled(x, scale),
        at.y + scaled(y, scale),
        scaled(w, scale),
        scaled(h, scale),
    );
    canvas.round(magnet, all_round(0), |_| sizes.icon_line);
    let point = |(x, y): (f32, f32)| (at.x as f32 + x * scale, at.y as f32 + y * scale);
    for triangle in SPEAKER_CONE {
        canvas.shape(&triangle.map(point), sizes.icon_line);
    }
    let line = |(from, to): Stroke| Line { from: point(from), to: point(to) };
    if muted {
        canvas.stroke(&[line(SPEAKER_OFF)], SPEAKER_STROKES.1 * scale, sizes.off);
    } else {
        canvas.stroke(&SPEAKER_WAVES.map(line), SPEAKER_STROKES.0 * scale, sizes.icon_line);
    }
}

/// The touchpad: the pad's outline, the line that sets the buttons off
/// and, while it is off, a stroke across all of it.
fn draw_touchpad(canvas: &mut Canvas<'_>, sizes: &theme::Level, at: Rect, scale: f32, on: bool) {
    let (x, y, w, h, radius) = PAD;
    let pad = Rect::new(
        at.x + scaled(x, scale),
        at.y + scaled(y, scale),
        scaled(w, scale),
        scaled(h, scale),
    );
    let stroke = |value: f32| (value * scale).max(1.0);
    canvas.ring(pad, scaled(radius, scale), stroke(PAD_STROKES.0).round() as i32, sizes.icon_line);
    let point = |(x, y): (f32, f32)| (at.x as f32 + x * scale, at.y as f32 + y * scale);
    let line = |(from, to): Stroke| Line { from: point(from), to: point(to) };
    canvas.stroke(&[line(PAD_BUTTONS)], stroke(PAD_STROKES.1), sizes.icon_line);
    if !on {
        canvas.stroke(&[line(PAD_OFF)], stroke(PAD_STROKES.2), sizes.off);
    }
}

/// Draws a battery charged to `percent` whose box's top left corner is
/// `at`, with `scale` pixels to a point: [`BATTERY_BOX`] points
/// across, with a bolt in it while `charging`.
pub fn battery(
    canvas: &mut Canvas<'_>,
    at: (i32, i32),
    scale: f32,
    percent: u8,
    charging: bool,
    colors: &BatteryColors,
) {
    let part = |(x, y, w, h): (f32, f32, f32, f32)| {
        Rect::new(
            at.0 + scaled(x, scale),
            at.1 + scaled(y, scale),
            scaled(w, scale).max(1),
            scaled(h, scale).max(1),
        )
    };
    let (radius, outline) = (scaled(BATTERY_BODY_SHAPE.0, scale), BATTERY_BODY_SHAPE.1 * scale);
    let body = part(BATTERY_BODY);
    // The body's fill lies under its outline: a fill one sees through
    // would otherwise darken the outline's inner half.
    canvas.round(body, all_round(radius), |_| colors.back);
    let percent = percent.min(100);
    let (x, y, w, h) = BATTERY_CHARGE;
    let charge = part((x, y, w * f32::from(percent) / 100.0, h));
    if percent > 0 {
        let radius = scaled(1.2, scale).max(0);
        canvas.round(charge, all_round(radius), |_| colors.charge(percent));
    }
    canvas.ring(body, radius, outline.round().max(1.0) as i32, colors.outline);
    canvas.round(part(BATTERY_NUB), all_round(scaled(1.0, scale)), |_| colors.outline);
    if charging {
        draw_bolt(canvas, at, scale, colors.bolt);
    }
}

/// Draws the bolt of a battery whose box's top left corner is `at`.
fn draw_bolt(canvas: &mut Canvas<'_>, at: (i32, i32), scale: f32, [fill, edge]: [Colour; 2]) {
    let point = |(x, y): (f32, f32)| (at.0 as f32 + x * scale, at.1 as f32 + y * scale);
    let corners = BOLT.map(point);
    // The edge is drawn first, as wide as it shows on both sides of the
    // bolt's outline, so that the fill over it keeps all its pixels.
    let sides: Vec<Line> = (0..corners.len())
        .map(|at| Line { from: corners[at], to: corners[(at + 1) % corners.len()] })
        .collect();
    canvas.stroke(&sides, 2.0 * BOLT_EDGE * scale, edge);
    for triangle in BOLT_TRIANGLES {
        canvas.shape(&triangle.map(|corner| corners[corner]), fill);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::tests::at as pixel;
    use crate::letters::Fixed;
    use crate::theme::{Chosen, Source};

    fn rgb(value: u32) -> [u8; 4] {
        [(value >> 16) as u8, (value >> 8) as u8, value as u8, 255]
    }

    /// The level drawn on a canvas of its bounds, and that canvas.
    fn drawn(theme: &Theme, level: &Level) -> (Vec<u8>, Rect) {
        let letters = Fixed::new();
        let rect = bounds(theme, &letters);
        let mut pixels = vec![0x55; Canvas::bytes_of(&rect)];
        draw(theme, &letters, level, &mut Canvas::over(rect, &mut pixels));
        (pixels, rect)
    }

    fn brightness(percent: u8) -> Level {
        Level { icon: Icon::Brightness, shows: Shows::Percent(percent) }
    }

    /// How many pixels of row `y` of `from` to `to` are `color`.
    fn count(pixels: &[u8], rect: Rect, y: i32, (from, to): (i32, i32), color: u32) -> usize {
        (from..to).filter(|&x| pixel(pixels, rect, x, y) == rgb(color)).count()
    }

    #[test]
    fn a_level_is_a_lined_box_with_an_icon_a_bar_and_a_percent_and_a_shadow_under_it() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        // 300 wide; 28 of icon with 16 of room and a line above and
        // below, and eight rows of shadow.
        let (width, height) = size(&theme, &letters);
        assert_eq!((width, height), (300, 2 * 17 + 28 + 8));
        let (pixels, rect) = drawn(&theme, &brightness(60));
        assert_eq!(rect, Rect::new(0, 0, width, height));
        let at = |x, y| pixel(&pixels, rect, x, y);
        // The corners are round: nothing is there.
        assert_eq!(at(0, 0), [0; 4]);
        // The box's line, then its fill, which lets a little through.
        assert_eq!(at(width / 2, 0), rgb(0x4e_6e96));
        let [red, green, blue, cover] = at(width / 2, 4);
        assert_eq!((red, green, blue, cover), (0x16, 0x23, 0x35, 0xeb));
        // The shadow under the box covers in part.
        assert_eq!(at(width / 2, height - 1)[3], 0x54);
        assert_eq!(at(width / 2, height - 9)[3], 255);
        // The icon is in its box, at the left, and the percent's words
        // in their column at the right, which is 44 wide.
        let lit = |from: i32, to: i32, color: u32| {
            (from..to).any(|x| (17..45).any(|y| at(x, y) == rgb(color)))
        };
        assert!(lit(20, 48, 0xff_d166));
        let named = |from: i32, to: i32| lit(from, to, 0xe8_f0fa);
        assert!(named(236, 280) && !named(180, 236) && !named(280, 300));
    }

    #[test]
    fn the_bar_is_filled_in_proportion_to_the_percent() {
        let theme = Theme::basic();
        // The bar's track is 152 columns across inside its line, from
        // column 66; the columns from 70 to 214 are clear of its round
        // ends.
        let middle = 30;
        let track = |percent: u8| {
            let (pixels, rect) = drawn(&theme, &brightness(percent));
            count(&pixels, rect, middle, (70, 214), 0x0b_121d)
        };
        assert_eq!(track(0), 144);
        assert_eq!(track(60), 214 - (66 + 152 * 60 / 100));
        assert_eq!(track(100), 0);
        // The fill goes from one blue to a lighter one, left to right.
        let (pixels, rect) = drawn(&theme, &brightness(100));
        let left = pixel(&pixels, rect, 68, middle);
        let right = pixel(&pixels, rect, 215, middle);
        assert!(left[0] < right[0] && left[2] > 0xe0 && right[2] == 0xff, "{left:?} {right:?}");
        assert_eq!(left[3], 255);
    }

    #[test]
    fn a_word_takes_the_place_of_the_bar_and_the_percent() {
        let theme = Theme::basic();
        let level = Level { icon: Icon::Touchpad { on: false }, shows: Shows::Word("Off") };
        let (pixels, rect) = drawn(&theme, &level);
        let at = |x, y| pixel(&pixels, rect, x, y);
        let lit = |from: i32, to: i32, color: u32| {
            (from..to).any(|x| (17..45).any(|y| at(x, y) == rgb(color)))
        };
        // The word starts where the bar would, and no track is drawn.
        assert!(lit(64, 64 + 3 * 8 + 1, 0xe8_f0fa));
        assert!(!lit(100, 280, 0xe8_f0fa));
        assert!(!lit(64, 280, 0x0b_121d));
        // The touchpad is crossed out in the icon's box.
        assert!(lit(20, 48, 0xe2_6848));
        let on = Level { icon: Icon::Touchpad { on: true }, ..level };
        let (pixels, rect) = drawn(&theme, &on);
        let crossed =
            (20..48).any(|x| (17..45).any(|y| pixel(&pixels, rect, x, y) == rgb(0xe2_6848)));
        assert!(!crossed);
    }

    #[test]
    fn a_muted_speaker_is_crossed_out_and_has_no_waves() {
        let theme = Theme::basic();
        let crossed = |muted| {
            let level = Level { icon: Icon::Speaker { muted }, shows: Shows::Percent(0) };
            let (pixels, rect) = drawn(&theme, &level);
            (20..48).any(|x| (17..45).any(|y| pixel(&pixels, rect, x, y) == rgb(0xe2_6848)))
        };
        assert!(crossed(true) && !crossed(false));
        let say = |muted, percent| {
            let icon = Icon::Speaker { muted };
            spoken(&Level { icon, shows: Shows::Percent(percent) })
        };
        assert_eq!((say(false, 40), say(true, 0)), ("Volume 40 percent".into(), "Muted".into()));
    }

    #[test]
    fn a_battery_shows_its_charge_in_the_color_of_how_low_it_is_and_a_bolt_when_it_charges() {
        let theme = Theme::basic();
        let charge = |percent: u8, charging: bool| {
            let level = Level { icon: Icon::Battery { charging }, shows: Shows::Percent(percent) };
            drawn(&theme, &level)
        };
        // The battery is 34 wide, centered in the icon's box at 20.
        let row = 31;
        for (percent, color) in [(72, 0x57_c96b), (10, 0xf2_a33a), (5, 0xe2_6848)] {
            let (pixels, rect) = charge(percent, false);
            let wide = count(&pixels, rect, row, (17, 57), color);
            assert_eq!(
                wide as i32,
                (24.0 * f32::from(percent) / 100.0).round() as i32,
                "{percent}"
            );
        }
        // The outline is there, and so is the bolt, in white.
        let (pixels, rect) = charge(72, false);
        assert!(count(&pixels, rect, 24, (17, 57), 0xe3_ebf5) > 20);
        assert_eq!(count(&pixels, rect, 31, (17, 57), 0xff_ffff), 0);
        let (pixels, rect) = charge(72, true);
        let white =
            (17..57).filter(|&x| (24..40).any(|y| pixel(&pixels, rect, x, y) == rgb(0xff_ffff)));
        assert!(white.count() > 2);
    }

    #[test]
    fn the_box_is_placed_across_the_middle_of_a_screen_and_whole_on_it() {
        let (theme, letters) = (Theme::basic(), Fixed::new());
        let size = size(&theme, &letters);
        let screen = Rect::new(0, 0, 1280, 800);
        // The box's bottom is 90 above the screen's bottom.
        let (x, y) = place(&theme, size, screen);
        assert_eq!(x, (1280 - 300) / 2);
        assert_eq!(y + size.1 - theme.level.shadow_rows, 800 - 90);
        // Another screen of a desktop has its own place.
        let (other, _) = place(&theme, size, Rect::new(1280, 0, 1920, 1080));
        assert_eq!(other, 1280 + (1920 - 300) / 2);
        // A screen too short for the lift shows the box as low as it goes up.
        assert_eq!(place(&theme, size, Rect::new(0, 0, 1280, 60)).1, 0);
        // At twice the zoom every length is twice as large.
        let twice = theme.zoomed(crate::Zoom::of(2.0).unwrap());
        let doubled = super::size(&twice, &letters);
        assert_eq!(twice.level.lift, 180);
        let (_, y) = place(&twice, doubled, Rect::new(0, 0, 2560, 1600));
        assert_eq!(y + doubled.1 - twice.level.shadow_rows, 1600 - 180);
    }

    #[test]
    fn a_screen_reader_says_the_level_in_words() {
        let say = |icon, shows| spoken(&Level { icon, shows });
        assert_eq!(say(Icon::Brightness, Shows::Percent(60)), "Brightness 60 percent");
        assert_eq!(
            say(Icon::Battery { charging: false }, Shows::Percent(72)),
            "On battery 72 percent"
        );
        assert_eq!(
            say(Icon::Battery { charging: true }, Shows::Percent(72)),
            "Charging 72 percent"
        );
        assert_eq!(say(Icon::Touchpad { on: true }, Shows::Word("On")), "Touchpad on");
        assert_eq!(say(Icon::Touchpad { on: false }, Shows::Word("Off")), "Touchpad off");
    }

    #[test]
    fn on_glass_the_level_casts_a_soft_shadow_on_every_side_and_the_schemes_have_colors() {
        let (source, letters) = (Source::built_in(), Fixed::new());
        let theme = source.theme(Chosen { glass: true, ..source.first() });
        let soft = theme.pane.unwrap().boxes;
        let (width, height) = size(&theme, &letters);
        let boxed = Rect::new(0, 0, width, height - theme.level.shadow_rows);
        let rect = bounds(&theme, &letters);
        assert_eq!(rect, soft.around(boxed));
        let (pixels, rect) = drawn(&theme, &brightness(60));
        let at = |x, y| pixel(&pixels, rect, x, y);
        assert!(at(width / 2, -2)[3] > 0 && at(-2, boxed.h / 2)[3] > 0);
        assert!(at(width / 2, boxed.h + 2)[3] > at(width / 2, -2)[3]);
        // Every scheme draws a box with its own line.
        for scheme in crate::theme::Scheme::ALL {
            let theme = source.theme(Chosen { scheme, ..source.first() });
            let (pixels, rect) = drawn(&theme, &brightness(60));
            let top = pixel(&pixels, rect, width / 2, 0);
            let line = theme.level.line;
            assert_eq!(top[..3], [line.red, line.green, line.blue], "{}", scheme.name());
        }
    }
}
