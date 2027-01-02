// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the parts of the lines of a box go, from how large each is: the
//! columns are as wide in every line, or stand under the words where the box
//! is narrow. All of it is counted from the box's start corner, which the
//! window mirrors for a language read from the right.

use dukui_render::geometry::{Point, Size};

use crate::widget::Constraints;

/// How large a line's icon is, and the column that it is in the middle of.
const ICON: f64 = 20.0;
const ICON_COLUMN: f64 = 24.0;

/// Room between the box's edge and what is in it, between two columns, and
/// over and under what a line shows.
const EDGE: f64 = 11.0;
const GAP: f64 = 10.0;
const ABOVE: f64 = 5.0;

/// How high a line is at least, without the hairline.
const LEAST: f64 = 30.0;

/// Room between the words and the columns that stand under them.
const UNDER: f64 = 3.0;

/// The most room that the words of a line ask for before the columns go
/// under them, and the part of the box that one column has at most.
const WORDS: f64 = 220.0;
const COLUMN_MOST: f64 = 0.36;

/// How much wider than its widest part a column gets in a box that has room
/// left, so that short words do not stand far from what is said of them.
const SPREAD: f64 = 36.0;

/// The parts of a line, each a child of the box.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Line {
    /// The line itself, where it can be chosen.
    pub(super) ground: Option<usize>,
    pub(super) before: Option<usize>,
    pub(super) icon: Option<usize>,
    pub(super) words: usize,
    pub(super) beside: Vec<usize>,
    pub(super) end: Option<usize>,
}

impl Line {
    /// All that it shows, in the order in which it reads.
    pub(super) fn parts(&self) -> impl Iterator<Item = usize> {
        let first = [self.ground, self.before, self.icon, Some(self.words)];
        first.into_iter().flatten().chain(self.beside.iter().copied()).chain(self.end)
    }
}

/// Where everything goes: each part, each line's top and height, and how
/// large the box is.
#[derive(Default)]
pub(super) struct Plan {
    pub(super) parts: Vec<(usize, Point, Size)>,
    pub(super) lines: Vec<(f64, f64)>,
    pub(super) width: f64,
    pub(super) height: f64,
}

/// `size` with the room to the next column, or nothing for an empty one.
fn after(width: f64) -> f64 {
    if width > 0.0 { width + GAP } else { 0.0 }
}

/// Parts that stand side by side as far as they fit in `room`, and else in
/// more rows: where each is, and how high they all are.
fn flowed(sizes: &[Size], room: f64) -> (Vec<Point>, f64) {
    let (mut across, mut top, mut high) = (0.0, 0.0, 0.0_f64);
    let mut places = Vec::new();
    for size in sizes {
        if size.width > 0.0 && across > 0.0 && across + size.width > room {
            top += high;
            (across, high) = (0.0, 0.0);
        }
        places.push(Point::new(across, top));
        across += after(size.width);
        high = high.max(size.height);
    }
    (places, top + high)
}

/// Lays `lines` out in a box that has `width`, asking `measure` how large a
/// part is under what it is allowed.
///
/// The columns stand beside the words while the words have the room that the
/// widest of them asks for, up to [`WORDS`]. Else they go under the words,
/// and so does an end that is wider than half the box.
pub(super) fn plan(
    lines: &[&Line],
    width: f64,
    measure: &mut dyn FnMut(usize, Constraints) -> Size,
) -> Plan {
    let any = |width: f64| Constraints::loose(Size::new(width, f64::INFINITY));
    let widest = |widths: &mut dyn Iterator<Item = f64>| widths.fold(0.0, f64::max);
    let mut each = |of: &dyn Fn(&Line) -> Option<usize>, most: f64| -> Vec<Size> {
        let mut size = |part| measure(part, any(most));
        lines.iter().map(|line| of(line).map_or(Size::new(0.0, 0.0), &mut size)).collect()
    };
    let before = each(&|line| line.before, width);
    let ends = each(&|line| line.end, width);
    let count = lines.iter().map(|line| line.beside.len()).max().unwrap_or(0);
    // Words with nothing beside them have what is left, however long they are.
    let words = if count > 0 || width.is_infinite() {
        each(&|line| Some(line.words), f64::INFINITY)
    } else {
        vec![Size::new(WORDS, 0.0); lines.len()]
    };
    let beside: Vec<Vec<Size>> = (0..count)
        .map(|at| each(&|line| line.beside.get(at).copied(), width * COLUMN_MOST))
        .collect();

    let wide = |sizes: &[Size]| widest(&mut sizes.iter().map(|size| size.width));
    let icons = if lines.iter().any(|line| line.icon.is_some()) { ICON_COLUMN } else { 0.0 };
    let icon_at = EDGE + after(wide(&before));
    let start = icon_at + after(icons);
    let columns: Vec<f64> = beside.iter().map(|column| wide(column)).collect();
    let end = wide(&ends);
    let taken = columns.iter().map(|column| after(*column)).sum::<f64>() + after(end);
    let longest = wide(&words);
    let width = if width.is_finite() { width } else { start + longest + taken + EDGE };
    let left = width - EDGE - start - taken;
    let are_beside = left >= longest.min(WORDS);
    let is_beside = are_beside || end <= width / 2.0;

    // What the words leave is shared by the columns, up to a little each.
    let filled = columns.iter().filter(|column| **column > 0.0).count();
    let spread = ((left - longest) / (filled + 1) as f64).clamp(0.0, SPREAD);
    let spread = if are_beside { spread } else { 0.0 };
    let columns: Vec<f64> = columns
        .into_iter()
        .map(|column| if column > 0.0 { column + spread } else { 0.0 })
        .collect();
    let room = if are_beside {
        left - spread * filled as f64
    } else {
        width - EDGE - start - if is_beside { after(end) } else { 0.0 }
    }
    .max(0.0);

    let mut plan = Plan { width, ..Plan::default() };
    let mut top = 0.0;
    for (at, line) in lines.iter().enumerate() {
        if at > 0 {
            top += 1.0;
        }
        let words = measure(line.words, any(room));
        // What goes under the words, with where it stands there.
        let mut below: Vec<(usize, Size)> = Vec::new();
        if !are_beside {
            below.extend(line.beside.iter().map(|&part| (part, measure(part, any(room)))));
            below.extend(
                line.end.filter(|_| !is_beside).map(|part| (part, measure(part, any(room)))),
            );
        }
        let sizes: Vec<Size> = below.iter().map(|(_, size)| *size).collect();
        let (places, under) = flowed(&sizes, room);
        let gap = if under > 0.0 { UNDER } else { 0.0 };
        let text = words.height + gap + under;
        let sides = if are_beside {
            beside.iter().map(|column| column[at].height).collect()
        } else {
            Vec::new()
        };
        let tallest = [before[at].height, if is_beside { ends[at].height } else { 0.0 }, text]
            .into_iter()
            .chain(sides)
            .fold(0.0, f64::max);
        let height = (tallest + 2.0 * ABOVE).max(LEAST).round();
        let middle = |high: f64| top + ((height - high) / 2.0).round();
        if let Some(part) = line.before {
            plan.parts.push((part, Point::new(EDGE, middle(before[at].height)), before[at]));
        }
        if let Some(part) = line.icon {
            let size = measure(part, Constraints::tight(Size::new(ICON, ICON)));
            let inset = (ICON_COLUMN - ICON) / 2.0;
            plan.parts.push((part, Point::new(icon_at + inset, middle(ICON)), size));
        }
        plan.parts.push((line.words, Point::new(start, middle(text)), words));
        for ((part, size), place) in below.into_iter().zip(places) {
            let down = middle(text) + words.height + gap + place.y;
            plan.parts.push((part, Point::new(start + place.x, down), size));
        }
        let mut across = start + room + GAP;
        if are_beside {
            for (column, &part) in line.beside.iter().enumerate() {
                let size = beside[column][at];
                plan.parts.push((part, Point::new(across, middle(size.height)), size));
                across += after(columns[column]);
            }
        }
        if let Some(part) = line.end.filter(|_| is_beside) {
            // With columns before them the ends are one, too, and begin
            // under each other; alone they stand at the edge.
            let inset = if are_beside && filled > 0 { end } else { ends[at].width };
            let across = width - EDGE - inset;
            plan.parts.push((part, Point::new(across, middle(ends[at].height)), ends[at]));
        }
        plan.lines.push((top, height));
        top += height;
    }
    plan.height = top;
    plan
}
