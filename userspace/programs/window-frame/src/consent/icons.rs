// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The icons of a card, drawn with the canvas's strokes and shapes in
//! whatever box they are given.

use super::Icon;
use crate::canvas::{Canvas, Colour, Line, PIXEL, Rect, all_round};
use crate::draw::Stroke;
use crate::theme::Theme;

/// The side of the box the icons are given in.
const BOX: f32 = 22.0;

/// The four-pointed star of an AI client's sign, and the small one
/// beside it: each star's middle and how far its points reach.
const STARS: [((f32, f32), f32); 2] = [((10.0, 10.0), 7.0), ((16.0, 16.0), 3.0)];

/// The `i` of a note: its dot and its stem.
const NOTE: [Stroke; 2] = [((11.0, 5.0), (11.0, 7.5)), ((11.0, 9.5), (11.0, 17.0))];

/// The triangle of a warning, and its mark.
const TRIANGLE: [(f32, f32); 3] = [(11.0, 2.0), (21.0, 20.0), (1.0, 20.0)];
const MARK: [Stroke; 2] = [((11.0, 8.5), (11.0, 14.0)), ((11.0, 15.8), (11.0, 17.8))];

/// The bar of the sign that nothing can be allowed.
const BAR: [Stroke; 1] = [((5.0, 11.0), (17.0, 11.0))];

/// A globe's equator, its upright, and one side of its meridian.
const EQUATOR: [Stroke; 2] = [((2.0, 11.0), (20.0, 11.0)), ((11.0, 2.0), (11.0, 20.0))];
const MERIDIAN: [(f32, f32); 7] =
    [(11.0, 2.0), (8.0, 4.5), (6.5, 7.5), (6.0, 11.0), (6.5, 14.5), (8.0, 17.5), (11.0, 20.0)];

/// A key's shaft and its two teeth.
const SHAFT: [Stroke; 3] =
    [((11.5, 11.0), (21.0, 11.0)), ((16.5, 11.0), (16.5, 15.0)), ((20.0, 11.0), (20.0, 14.0))];

/// Where a point of the icons' box is in the box `at`.
fn point(at: Rect, (x, y): (f32, f32)) -> (f32, f32) {
    let scale = at.w as f32 / BOX;
    (at.x as f32 + x * scale, at.y as f32 + y * scale)
}

/// Draws `strokes` of the icons' box, `width` wide there, in the box
/// `at`.
fn strokes(canvas: &mut Canvas<'_>, at: Rect, strokes: &[Stroke], width: f32, color: Colour) {
    let lines: Vec<Line> = strokes
        .iter()
        .map(|(from, to)| Line { from: point(at, *from), to: point(at, *to) })
        .collect();
    canvas.stroke(&lines, width * at.w as f32 / BOX, color);
}

/// The part of the box `at` from (`x`, `y`) of the icons' box, `w` by
/// `h` of it.
fn part(at: Rect, (x, y, w, h): (i32, i32, i32, i32)) -> Rect {
    let scaled = |value: i32| (value * at.w + BOX as i32 / 2) / BOX as i32;
    Rect::new(at.x + scaled(x), at.y + scaled(y), scaled(w), scaled(h))
}

/// Fills the circle that reaches the edges of `at`.
pub(super) fn disc(canvas: &mut Canvas<'_>, at: Rect, color: Colour) {
    canvas.round(at, all_round(at.w / 2), |_| color);
}

/// Draws an app's own picture, made the size of the box `at`: each pixel of
/// the box is what those of the picture that it stands for make together.
fn picture(canvas: &mut Canvas<'_>, at: Rect, size: i32, pixels: &[u8]) {
    let from = Rect::new(0, 0, size, size);
    // A picture that is not its size's pixels is left out, as is one of
    // no size.
    if size <= 0 || at.is_empty() || pixels.len() != Canvas::bytes_of(&from) {
        return;
    }
    let sources = pixels.as_chunks::<PIXEL>().0;
    // The picture's rows or columns that the one at `place` of `of` stands
    // for, at least one.
    let stood_for = |place: i32, of: i32| {
        let from = place * size / of;
        from..((place + 1) * size / of).max(from + 1)
    };
    let mut scaled = Vec::with_capacity(Canvas::bytes_of(&at));
    for y in 0..at.h {
        for x in 0..at.w {
            let (mut colors, mut covers, mut count) = ([0u64; 3], 0u64, 0u64);
            for row in stood_for(y, at.h) {
                for column in stood_for(x, at.w) {
                    let [red, green, blue, cover] = sources[(row * size + column) as usize];
                    // A color counts for as much as it covers.
                    for (sum, part) in colors.iter_mut().zip([red, green, blue]) {
                        *sum += u64::from(part) * u64::from(cover);
                    }
                    covers += u64::from(cover);
                    count += 1;
                }
            }
            scaled.extend(colors.map(|sum| (sum / covers.max(1)) as u8));
            scaled.push((covers / count) as u8);
        }
    }
    canvas.picture(at, &scaled);
}

/// Draws `icon` in the square box `at`.
pub(crate) fn draw(canvas: &mut Canvas<'_>, theme: &Theme, icon: Icon<'_>, at: Rect) {
    let colors = &theme.consent;
    let ring = |canvas: &mut Canvas<'_>, around: Rect, color: Colour| {
        let width = (at.w / 11).max(theme.hairline);
        canvas.ring(around, around.w / 2, width, color);
    };
    match icon {
        Icon::Client => {
            disc(canvas, at, colors.accent);
            for ((x, y), reach) in STARS {
                let waist = reach / 4.0;
                // Two thin diamonds make the four points.
                for (across, down) in [(reach, waist), (waist, reach)] {
                    let corners = [(x, y - down), (x + across, y), (x, y + down), (x - across, y)];
                    canvas.shape(&corners.map(|corner| point(at, corner)), colors.on_accent);
                }
            }
        }
        Icon::Note => {
            disc(canvas, at, colors.accent);
            strokes(canvas, at, &NOTE, 2.6, colors.on_accent);
        }
        Icon::Warning => {
            let corners = TRIANGLE.map(|corner| point(at, corner));
            canvas.shape(&corners, colors.warn);
            strokes(canvas, at, &MARK, 2.4, colors.background);
        }
        Icon::Blocked => {
            disc(canvas, at, colors.bad);
            strokes(canvas, at, &BAR, 3.4, colors.background);
        }
        Icon::Lock => {
            ring(canvas, part(at, (6, 2, 10, 12)), colors.text);
            canvas.round(part(at, (3, 9, 16, 12)), all_round(at.w / 11), |_| colors.text);
            strokes(canvas, at, &[((11.0, 12.5), (11.0, 17.0))], 2.0, colors.background);
        }
        Icon::Address => {
            ring(canvas, part(at, (1, 1, 20, 20)), colors.accent);
            strokes(canvas, at, &EQUATOR, 1.4, colors.accent);
            for mirrored in [false, true] {
                let side = |(x, y): (f32, f32)| (if mirrored { BOX - x } else { x }, y);
                let half: Vec<Stroke> =
                    MERIDIAN.windows(2).map(|pair| (side(pair[0]), side(pair[1]))).collect();
                strokes(canvas, at, &half, 1.4, colors.accent);
            }
        }
        Icon::Person => {
            disc(canvas, part(at, (6, 1, 10, 10)), colors.accent);
            let shoulders = part(at, (2, 12, 18, 9));
            let round = shoulders.h * 2 / 3;
            canvas.round(shoulders, [round, round, 0, 0], |_| colors.accent);
        }
        Icon::Key => {
            ring(canvas, part(at, (2, 6, 10, 10)), colors.text);
            strokes(canvas, at, &SHAFT, 2.0, colors.text);
        }
        Icon::App { size, pixels } => picture(canvas, at, size, pixels),
    }
}
