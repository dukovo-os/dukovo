// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The box-drawing and block characters, U+2500 to U+259F, which the
//! terminal draws itself (ADR 0864).
//!
//! A font draws them for its own cell, and the terminal's cell is the
//! font's rounded to whole pixels, so a font's lines would stop short of
//! the cell's edge or run past it. Drawn here, a line reaches each edge
//! of its cell at the same rows and columns as its neighbour's does, at
//! every size, and a block fills its share of the cell to the pixel.
//!
//! A line character is up to four arms that meet in the cell's middle,
//! each light, heavy or double. Light and heavy arms are bars that reach
//! through the middle; double arms meet as Unicode's charts draw them,
//! by one rule for all four directions ([`reach`]).

use window_frame::canvas::Line;
use window_frame::{Canvas, Colour, Rect};

/// What an arm of a line character is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Arm {
    /// No arm.
    None,
    /// A light line.
    Light,
    /// A heavy line, twice the light one.
    Heavy,
    /// Two light lines with a light line's gap between them.
    Double,
}

use Arm::{Double as D, Heavy as H, Light as L, None as N};

/// The arms of U+2500 to U+257F: left, right, up, down. The dashed
/// lines, the arcs and the diagonals have none here and are drawn by
/// their own code.
#[rustfmt::skip]
const ARMS: [[Arm; 4]; 128] = [
    // U+2500
    [L, L, N, N], [H, H, N, N], [N, N, L, L], [N, N, H, H],
    [N, N, N, N], [N, N, N, N], [N, N, N, N], [N, N, N, N],
    [N, N, N, N], [N, N, N, N], [N, N, N, N], [N, N, N, N],
    [N, L, N, L], [N, H, N, L], [N, L, N, H], [N, H, N, H],
    // U+2510
    [L, N, N, L], [H, N, N, L], [L, N, N, H], [H, N, N, H],
    [N, L, L, N], [N, H, L, N], [N, L, H, N], [N, H, H, N],
    [L, N, L, N], [H, N, L, N], [L, N, H, N], [H, N, H, N],
    [N, L, L, L], [N, H, L, L], [N, L, H, L], [N, L, L, H],
    // U+2520
    [N, L, H, H], [N, H, H, L], [N, H, L, H], [N, H, H, H],
    [L, N, L, L], [H, N, L, L], [L, N, H, L], [L, N, L, H],
    [L, N, H, H], [H, N, H, L], [H, N, L, H], [H, N, H, H],
    [L, L, N, L], [H, L, N, L], [L, H, N, L], [H, H, N, L],
    // U+2530
    [L, L, N, H], [H, L, N, H], [L, H, N, H], [H, H, N, H],
    [L, L, L, N], [H, L, L, N], [L, H, L, N], [H, H, L, N],
    [L, L, H, N], [H, L, H, N], [L, H, H, N], [H, H, H, N],
    [L, L, L, L], [H, L, L, L], [L, H, L, L], [H, H, L, L],
    // U+2540
    [L, L, H, L], [L, L, L, H], [L, L, H, H], [H, L, H, L],
    [L, H, H, L], [H, L, L, H], [L, H, L, H], [H, H, H, L],
    [H, H, L, H], [H, L, H, H], [L, H, H, H], [H, H, H, H],
    [N, N, N, N], [N, N, N, N], [N, N, N, N], [N, N, N, N],
    // U+2550
    [D, D, N, N], [N, N, D, D], [N, D, N, L], [N, L, N, D],
    [N, D, N, D], [D, N, N, L], [L, N, N, D], [D, N, N, D],
    [N, D, L, N], [N, L, D, N], [N, D, D, N], [D, N, L, N],
    [L, N, D, N], [D, N, D, N], [N, D, L, L], [N, L, D, D],
    // U+2560
    [N, D, D, D], [D, N, L, L], [L, N, D, D], [D, N, D, D],
    [D, D, N, L], [L, L, N, D], [D, D, N, D], [D, D, L, N],
    [L, L, D, N], [D, D, D, N], [D, D, L, L], [L, L, D, D],
    [D, D, D, D], [N, N, N, N], [N, N, N, N], [N, N, N, N],
    // U+2570
    [N, N, N, N], [N, N, N, N], [N, N, N, N], [N, N, N, N],
    [L, N, N, N], [N, N, L, N], [N, L, N, N], [N, N, N, L],
    [H, N, N, N], [N, N, H, N], [N, H, N, N], [N, N, N, H],
    [L, H, N, N], [N, N, L, H], [H, L, N, N], [N, N, H, L],
];

/// Whether the terminal draws `character` itself.
pub fn draws(character: char) -> bool {
    ('\u{2500}'..='\u{259f}').contains(&character)
}

/// How thick a light line is in a cell `width` pixels wide: a pixel in
/// the cell of 14-pixel text, and more as the text grows.
fn light(width: i32) -> i32 {
    ((width + 4) / 8).max(1)
}

/// Of the three strips a double arm's middle is, how many the arm's
/// stroke reaches into from its own side: the one stroke of a light arm
/// (`side` is `None`), or of a double arm the stroke on the side of the
/// arm `beside` (the other side's arm is `far`). `across` is the arm
/// opposite.
///
/// A stroke that meets a double arm on its own side turns there, at the
/// first strip. One whose line goes on across the middle goes through.
/// The outer stroke of a corner goes round the far strip, and a stroke
/// that ends at a light line ends in the middle one.
fn reach(arm: Arm, across: Arm, beside: Arm, far: Arm) -> i32 {
    if arm == Arm::Double {
        if beside == Arm::Double {
            1
        } else if across == Arm::Double || far == Arm::Double {
            3
        } else {
            2
        }
    } else if across != Arm::None {
        3
    } else {
        match (beside == Arm::Double, far == Arm::Double) {
            (true, true) => 1,
            (false, false) => 2,
            _ => 3,
        }
    }
}

/// Draws a line character whose arms are light or heavy: each arm a bar
/// from its edge through the middle, as far as the arms across it are
/// thick, so that corners are whole.
fn bars(canvas: &mut Canvas<'_>, cell: Rect, arms: [Arm; 4], colour: Colour) {
    let thin = light(cell.w);
    let thick = |arm: Arm| match arm {
        Arm::None => 0,
        Arm::Heavy => thin * 2,
        Arm::Light | Arm::Double => thin,
    };
    let [left, right, up, down] = arms.map(thick);
    // How wide the upright strokes are where they cross, and how high
    // the level ones: an arm alone ends as far in as it is thick.
    let upright = up.max(down);
    let level = left.max(right);
    let middle_x = |own: i32| if upright > 0 { upright } else { own };
    let middle_y = |own: i32| if level > 0 { level } else { own };
    let column = |thick: i32| cell.x + (cell.w - thick) / 2;
    let row = |thick: i32| cell.y + (cell.h - thick) / 2;
    if left > 0 {
        let end = column(middle_x(left)) + middle_x(left);
        canvas.fill(Rect::new(cell.x, row(left), end - cell.x, left), colour);
    }
    if right > 0 {
        let start = column(middle_x(right));
        canvas.fill(Rect::new(start, row(right), cell.right() - start, right), colour);
    }
    if up > 0 {
        let end = row(middle_y(up)) + middle_y(up);
        canvas.fill(Rect::new(column(up), cell.y, up, end - cell.y), colour);
    }
    if down > 0 {
        let start = row(middle_y(down));
        canvas.fill(Rect::new(column(down), start, down, cell.bottom() - start), colour);
    }
}

/// Draws a line character that has a double arm. The middle is three
/// strips each way, a light line thick: a double arm's strokes are in
/// the outer two, a light arm's in the middle one, and each reaches
/// into the middle as [`reach`] says.
fn doubles(canvas: &mut Canvas<'_>, cell: Rect, arms: [Arm; 4], colour: Colour) {
    let thin = light(cell.w);
    let [left, right, up, down] = arms;
    let (x, y) = (cell.x + (cell.w - 3 * thin) / 2, cell.y + (cell.h - 3 * thin) / 2);
    // The strips a stroke of `arm` is in, with the arm beside each and
    // the arm on the far side.
    let strokes = |arm: Arm, first: Arm, last: Arm| match arm {
        Arm::None => vec![],
        Arm::Double => vec![(0, first, last), (2, last, first)],
        Arm::Light | Arm::Heavy => vec![(1, first, last)],
    };
    for (strip, beside, far) in strokes(left, up, down) {
        let end = x + reach(left, right, beside, far) * thin;
        canvas.fill(Rect::new(cell.x, y + strip * thin, end - cell.x, thin), colour);
    }
    for (strip, beside, far) in strokes(right, up, down) {
        let start = x + (3 - reach(right, left, beside, far)) * thin;
        canvas.fill(Rect::new(start, y + strip * thin, cell.right() - start, thin), colour);
    }
    for (strip, beside, far) in strokes(up, left, right) {
        let end = y + reach(up, down, beside, far) * thin;
        canvas.fill(Rect::new(x + strip * thin, cell.y, thin, end - cell.y), colour);
    }
    for (strip, beside, far) in strokes(down, left, right) {
        let start = y + (3 - reach(down, up, beside, far)) * thin;
        canvas.fill(Rect::new(x + strip * thin, start, thin, cell.bottom() - start), colour);
    }
}

/// Draws a dashed line: `dashes` dashes along the cell, level or
/// upright, `thick` pixels thick, each followed by a gap.
fn dashed(canvas: &mut Canvas<'_>, cell: Rect, dashes: i32, upright: bool, thick: i32, colour: Colour) {
    let length = if upright { cell.h } else { cell.w };
    let gap = (length / (dashes * 3)).max(1);
    for dash in 0..dashes {
        let (from, to) = (dash * length / dashes, (dash + 1) * length / dashes - gap);
        let rect = if upright {
            Rect::new(cell.x + (cell.w - thick) / 2, cell.y + from, thick, to - from)
        } else {
            Rect::new(cell.x + from, cell.y + (cell.h - thick) / 2, to - from, thick)
        };
        canvas.fill(rect, colour);
    }
}

/// Draws `lines` as strokes `thick` pixels thick in `colour`, cut to
/// `cell`: a stroke that slants or bends is drawn past the cell's edge,
/// so that it meets its neighbour's, and what is past it is left out.
fn strokes(canvas: &mut Canvas<'_>, cell: Rect, lines: &[Line], thick: i32, colour: Colour) {
    let mut pixels = vec![0; Canvas::bytes_of(&cell)];
    Canvas::over(cell, &mut pixels).stroke(lines, thick as f32, Colour::WHITE);
    let cover: Vec<u8> = pixels.as_chunks::<4>().0.iter().map(|pixel| pixel[3]).collect();
    canvas.mask(cell, &cover, colour);
}

/// Draws an arc, U+256D to U+2570: a light line from the middle of one
/// edge round a quarter circle to the middle of the next. `right` and
/// `down` say which edges.
fn arc(canvas: &mut Canvas<'_>, cell: Rect, right: bool, down: bool, colour: Colour) {
    /// How many straight pieces the quarter circle is drawn as.
    const PIECES: u16 = 8;
    let thin = light(cell.w);
    // The middle of the light lines the arc joins.
    let x = (cell.x + (cell.w - thin) / 2) as f32 + thin as f32 / 2.0;
    let y = (cell.y + (cell.h - thin) / 2) as f32 + thin as f32 / 2.0;
    let radius = (cell.w.min(cell.h) / 2) as f32;
    let (to_x, to_y) = (if right { 1.0 } else { -1.0 }, if down { 1.0 } else { -1.0 });
    // The circle's middle is towards both edges the arc reaches.
    let centre = (x + to_x * radius, y + to_y * radius);
    let mut lines = Vec::with_capacity(usize::from(PIECES) + 2);
    let edge_x = if right { cell.right() } else { cell.x } as f32;
    let edge_y = if down { cell.bottom() } else { cell.y } as f32;
    lines.push(Line { from: (x, edge_y), to: (x, centre.1) });
    let mut from = (x, centre.1);
    for piece in 1..=PIECES {
        let angle = f32::from(piece) / f32::from(PIECES) * std::f32::consts::FRAC_PI_2;
        let to = (centre.0 - to_x * radius * angle.cos(), centre.1 - to_y * radius * angle.sin());
        lines.push(Line { from, to });
        from = to;
    }
    lines.push(Line { from, to: (edge_x, y) });
    strokes(canvas, cell, &lines, thin, colour);
}

/// Draws a diagonal, U+2571 to U+2573, from corner to corner.
fn diagonal(canvas: &mut Canvas<'_>, cell: Rect, rising: bool, falling: bool, colour: Colour) {
    let (left, right) = (cell.x as f32, cell.right() as f32);
    let (top, bottom) = (cell.y as f32, cell.bottom() as f32);
    // Past the corners by a pixel each way, so that the stroke's square
    // end is outside the cell.
    let (across, along) = (1.0, (bottom - top) / (right - left));
    let mut lines = Vec::new();
    if rising {
        lines.push(Line {
            from: (left - across, bottom + along),
            to: (right + across, top - along),
        });
    }
    if falling {
        lines.push(Line {
            from: (left - across, top - along),
            to: (right + across, bottom + along),
        });
    }
    strokes(canvas, cell, &lines, light(cell.w), colour);
}

/// Draws a block character, U+2580 to U+259F.
fn block(canvas: &mut Canvas<'_>, cell: Rect, character: char, colour: Colour) {
    let eighth_down = |eighths: i32| cell.y + (cell.h * eighths + 4) / 8;
    let eighth_across = |eighths: i32| cell.x + (cell.w * eighths + 4) / 8;
    // The rectangle between eighths of the cell: columns, then rows.
    let part = |from_x: i32, to_x: i32, from_y: i32, to_y: i32| {
        let (x, y) = (eighth_across(from_x), eighth_down(from_y));
        Rect::new(x, y, eighth_across(to_x) - x, eighth_down(to_y) - y)
    };
    let number = character as u32 - 0x2580;
    match number {
        0x00 => canvas.fill(part(0, 8, 0, 4), colour),
        // The lower eighth to the whole cell.
        0x01..=0x08 => canvas.fill(part(0, 8, 8 - number as i32, 8), colour),
        // The left seven eighths down to the left eighth.
        0x09..=0x0f => canvas.fill(part(0, 0x10 - number as i32, 0, 8), colour),
        0x10 => canvas.fill(part(4, 8, 0, 8), colour),
        // A quarter, a half and three quarters of the colour.
        0x11..=0x13 => {
            let cover = (number - 0x10) * u32::from(colour.cover) / 4;
            canvas.fill(cell, colour.covering(cover as u8));
        }
        0x14 => canvas.fill(part(0, 8, 0, 1), colour),
        0x15 => canvas.fill(part(7, 8, 0, 8), colour),
        _ => {
            // The quadrants: upper left, upper right, lower left, lower
            // right.
            let quadrants: [bool; 4] = match number {
                0x16 => [false, false, true, false],
                0x17 => [false, false, false, true],
                0x18 => [true, false, false, false],
                0x19 => [true, false, true, true],
                0x1a => [true, false, false, true],
                0x1b => [true, true, true, false],
                0x1c => [true, true, false, true],
                0x1d => [false, true, false, false],
                0x1e => [false, true, true, false],
                _ => [false, true, true, true],
            };
            let parts = [part(0, 4, 0, 4), part(4, 8, 0, 4), part(0, 4, 4, 8), part(4, 8, 4, 8)];
            for (part, _) in parts.into_iter().zip(quadrants).filter(|(_, shown)| *shown) {
                canvas.fill(part, colour);
            }
        }
    }
}

/// Draws `character`, one of those [`draws`] holds, in `colour` into
/// `cell`.
pub fn draw(canvas: &mut Canvas<'_>, cell: Rect, character: char, colour: Colour) {
    let number = character as u32;
    if number >= 0x2580 {
        block(canvas, cell, character, colour);
        return;
    }
    let thin = light(cell.w);
    match number {
        // Three dashes, then four: light and heavy, level and upright.
        0x2504..=0x250b => {
            let from = number - 0x2504;
            let dashes = if from < 4 { 3 } else { 4 };
            dashed(canvas, cell, dashes, from % 4 >= 2, thin * (1 + from as i32 % 2), colour);
        }
        // Two dashes.
        0x254c..=0x254f => {
            let from = number - 0x254c;
            dashed(canvas, cell, 2, from >= 2, thin * (1 + from as i32 % 2), colour);
        }
        0x256d => arc(canvas, cell, true, true, colour),
        0x256e => arc(canvas, cell, false, true, colour),
        0x256f => arc(canvas, cell, false, false, colour),
        0x2570 => arc(canvas, cell, true, false, colour),
        0x2571 => diagonal(canvas, cell, true, false, colour),
        0x2572 => diagonal(canvas, cell, false, true, colour),
        0x2573 => diagonal(canvas, cell, true, true, colour),
        _ => {
            let arms = ARMS[(number - 0x2500) as usize];
            if arms.contains(&Arm::Double) {
                doubles(canvas, cell, arms, colour);
            } else {
                bars(canvas, cell, arms, colour);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cell 8 by 20 with a pixel of ground around it.
    const CELL: Rect = Rect::new(1, 1, 8, 20);

    /// `character` drawn in white: a row of text for each row of the
    /// cell and its ground, `#` where it is drawn and `.` where not.
    fn drawn(character: char) -> Vec<String> {
        let around = CELL.grown(1);
        let mut pixels = vec![0; Canvas::bytes_of(&around)];
        draw(&mut Canvas::over(around, &mut pixels), CELL, character, Colour::WHITE);
        pixels
            .as_chunks::<4>()
            .0
            .chunks(around.w as usize)
            .map(|row| row.iter().map(|pixel| if pixel[3] >= 128 { '#' } else { '.' }).collect())
            .collect()
    }

    /// The columns of `row` that are drawn.
    fn columns(row: &str) -> Vec<usize> {
        row.char_indices().filter(|(_, c)| *c == '#').map(|(at, _)| at).collect()
    }

    #[test]
    fn nothing_is_drawn_outside_the_cell() {
        for number in 0x2500..=0x259f {
            let rows = drawn(char::from_u32(number).unwrap());
            let outside = rows.iter().enumerate().any(|(y, row)| {
                row.char_indices().any(|(x, c)| {
                    c == '#' && !CELL.contains(x as i32, y as i32)
                })
            });
            assert!(!outside, "U+{number:04X} leaves its cell: {rows:#?}");
        }
    }

    #[test]
    fn every_character_but_the_blank_draws_something() {
        let around = CELL.grown(1);
        for number in 0x2500..=0x259f {
            let mut pixels = vec![0; Canvas::bytes_of(&around)];
            let character = char::from_u32(number).unwrap();
            draw(&mut Canvas::over(around, &mut pixels), CELL, character, Colour::WHITE);
            assert!(pixels.iter().any(|byte| *byte != 0), "U+{number:04X} is empty");
        }
    }

    #[test]
    fn a_light_line_reaches_both_edges_at_the_middle_row() {
        let rows = drawn('─');
        let lines: Vec<usize> = (0..rows.len()).filter(|y| rows[*y].contains('#')).collect();
        assert_eq!(lines, [10]);
        assert_eq!(columns(&rows[10]), (1..=8).collect::<Vec<_>>());
        let rows = drawn('│');
        assert!(rows[1..=20].iter().all(|row| columns(row) == [4]), "{rows:#?}");
    }

    #[test]
    fn a_corner_meets_the_lines_of_the_cells_beside_and_beneath() {
        let rows = drawn('┌');
        // Right from the middle column at the middle row, down from it.
        assert_eq!(columns(&rows[10]), (4..=8).collect::<Vec<_>>());
        assert!(rows[1..10].iter().all(|row| columns(row).is_empty()));
        assert!(rows[11..=20].iter().all(|row| columns(row) == [4]));
    }

    #[test]
    fn a_heavy_line_is_twice_the_light_one() {
        let rows = drawn('━');
        let lines: Vec<usize> = (0..rows.len()).filter(|y| rows[*y].contains('#')).collect();
        assert_eq!(lines, [10, 11]);
        // A heavy line across a light one: the light one goes through.
        let rows = drawn('┿');
        assert_eq!(columns(&rows[10]), (1..=8).collect::<Vec<_>>());
        assert_eq!(columns(&rows[5]), [4]);
    }

    #[test]
    fn a_double_corner_has_an_outer_and_an_inner_line() {
        let rows = drawn('╔');
        // The strips are columns 3, 4, 5 and rows 9, 10, 11.
        assert_eq!(columns(&rows[9]), (3..=8).collect::<Vec<_>>());
        assert_eq!(columns(&rows[10]), [3]);
        assert_eq!(columns(&rows[11]), [3, 5, 6, 7, 8]);
        assert_eq!(columns(&rows[20]), [3, 5]);
        assert!(rows[1..9].iter().all(|row| columns(row).is_empty()));
    }

    #[test]
    fn double_lines_that_cross_leave_the_middle_open() {
        let rows = drawn('╬');
        assert_eq!(columns(&rows[9]), [1, 2, 3, 5, 6, 7, 8]);
        assert!(columns(&rows[10]).is_empty());
        assert_eq!(columns(&rows[11]), [1, 2, 3, 5, 6, 7, 8]);
        assert_eq!(columns(&rows[5]), [3, 5]);
        // A light line across a double one goes through it.
        let rows = drawn('╫');
        assert_eq!(columns(&rows[10]), (1..=8).collect::<Vec<_>>());
        assert_eq!(columns(&rows[9]), [3, 5]);
        // A light line that ends at a double one stops at its near side.
        let rows = drawn('╢');
        assert_eq!(columns(&rows[10]), [1, 2, 3, 5]);
    }

    #[test]
    fn a_light_line_that_meets_a_double_one_ends_at_its_near_side() {
        let rows = drawn('╤');
        assert_eq!(columns(&rows[9]), (1..=8).collect::<Vec<_>>());
        assert!(columns(&rows[10]).is_empty());
        assert_eq!(columns(&rows[11]), (1..=8).collect::<Vec<_>>());
        assert_eq!(columns(&rows[12]), [4]);
        assert!(columns(&rows[8]).is_empty());
        // At a corner the double line's strokes end at the light one.
        let rows = drawn('╒');
        assert_eq!(columns(&rows[9]), (4..=8).collect::<Vec<_>>());
        assert_eq!(columns(&rows[10]), [4]);
        assert_eq!(columns(&rows[11]), (4..=8).collect::<Vec<_>>());
    }

    #[test]
    fn blocks_fill_their_share_of_the_cell() {
        let filled = |character: char| -> usize {
            drawn(character).iter().map(|row| columns(row).len()).sum()
        };
        assert_eq!(filled('█'), 160);
        assert_eq!(filled('▀'), 80);
        assert_eq!(filled('▄'), 80);
        assert_eq!(filled('▌'), 80);
        assert_eq!(filled('▐'), 80);
        assert_eq!(filled('▖') + filled('▜'), 160);
        assert_eq!(filled('▂') + filled('▆'), 160);
        // A shade is the whole cell, part of the colour.
        let around = CELL.grown(1);
        let mut pixels = vec![0; Canvas::bytes_of(&around)];
        draw(&mut Canvas::over(around, &mut pixels), CELL, '▒', Colour::WHITE);
        let middle = pixels.as_chunks::<4>().0[(5 * around.w + 5) as usize];
        assert_eq!(middle[3], 127);
    }

    #[test]
    fn an_arc_joins_the_lines_at_the_edges_it_reaches() {
        let rows = drawn('╭');
        // Down at the middle column, right at the middle row.
        assert_eq!(columns(&rows[20]), [4]);
        assert!(columns(&rows[10]).contains(&8), "{rows:#?}");
        assert!(rows[1..9].iter().all(|row| columns(row).is_empty()), "{rows:#?}");
        assert!(!rows[10].starts_with(".#"), "{rows:#?}");
    }

    #[test]
    fn a_diagonal_goes_from_corner_to_corner() {
        let rows = drawn('╲');
        assert!(columns(&rows[1]).contains(&1), "{rows:#?}");
        assert!(columns(&rows[20]).contains(&8), "{rows:#?}");
        assert!(!columns(&rows[1]).contains(&8), "{rows:#?}");
    }
}
