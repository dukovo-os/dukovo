// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where Spread puts the windows: near where they are, made smaller and
//! pushed apart until none covers another, or in rows when that does not
//! work or would show them much smaller than rows do. Also which window an
//! arrow goes to.

use dukui::layout::{Point, Rect, Size};

/// The room between two windows.
pub const GAP: f64 = 24.0;

/// The room under a window for its label, which counts as part of it.
pub const LABEL: f64 = 32.0;

/// How often the windows are pushed apart before the factor is made smaller.
const ROUNDS: usize = 8;

/// The most windows that are pushed apart; more lie in rows, which are read
/// faster.
const PUSHED_MOST: usize = 12;

/// What the factor is multiplied by to try again.
const SMALLER: f64 = 0.9;

/// How large the windows that are pushed apart are at least, as a share of
/// what the best rows would make them: near its place a window is found
/// again, which is worth a little size and not much of it.
const AS_ROWS: f64 = 0.8;

/// How far two boxes can reach into each other and still count as apart, for
/// the rounding of the arithmetic.
const CLOSE: f64 = 1e-6;

/// A window as far as its place goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Its number, which decides between windows that lie alike.
    pub id: u64,
    /// Its place and size now.
    pub place: Rect,
}

/// Which way an arrow goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// To the left.
    Left,
    /// To the right.
    Right,
    /// Up.
    Up,
    /// Down.
    Down,
}

/// Where each of `windows` goes within `room`, in the order of the list:
/// none covers another or leaves the room, and the same windows get the same
/// places whatever their order.
#[must_use]
pub fn places(room: Rect, windows: &[Shape]) -> Vec<Rect> {
    let room = Rect::new(room.origin, Size::new(room.width().max(1.0), room.height().max(1.0)));
    let shapes: Vec<Rect> = windows.iter().map(|window| whole(window.place)).collect();
    let mut order: Vec<usize> = (0..windows.len()).collect();
    order.sort_by(|&a, &b| reading(&shapes[a], windows[a].id, &shapes[b], windows[b].id));
    let sorted: Vec<Rect> = order.iter().map(|&at| shapes[at]).collect();
    let rows = best_rows(room, &sorted);
    let pushed = (sorted.len() <= PUSHED_MOST)
        .then(|| pushed(room, &sorted, rows.factor * AS_ROWS))
        .flatten();
    let placed = pushed
        .unwrap_or_else(|| laid(room, &sorted, &rows.lines, rows.factor, rows.gap, rows.label));
    let mut places = vec![Rect::default(); windows.len()];
    for (&at, place) in order.iter().zip(placed) {
        places[at] = place;
    }
    places
}

/// `place` with a size of at least one, which a window has once it is drawn.
fn whole(place: Rect) -> Rect {
    Rect::new(place.origin, Size::new(place.width().max(1.0), place.height().max(1.0)))
}

/// From left to right and top to bottom.
fn reading(a: &Rect, a_id: u64, b: &Rect, b_id: u64) -> std::cmp::Ordering {
    let (first, second) = (a.center(), b.center());
    first
        .y
        .total_cmp(&second.y)
        .then(first.x.total_cmp(&second.x))
        .then(a.width().total_cmp(&b.width()))
        .then(a.height().total_cmp(&b.height()))
        .then(a_id.cmp(&b_id))
}

/// The windows made smaller by one factor about their middles and pushed
/// apart, or none if no factor of at least `least` settles it.
fn pushed(room: Rect, shapes: &[Rect], least: f64) -> Option<Vec<Rect>> {
    let largest = shapes.iter().fold(1.0, |most: f64, shape| {
        most.min(room.width() / shape.width())
            .min((room.height() - LABEL).max(1.0) / shape.height())
    });
    let mut factor = largest;
    while factor >= least {
        let mut boxes: Vec<Rect> = shapes.iter().map(|shape| boxed(room, shape, factor)).collect();
        for _ in 0..ROUNDS {
            push(room, &mut boxes);
        }
        if apart(&boxes) && boxes.iter().all(|b| within(room, b)) {
            let window = |b: &Rect| Rect::new(b.origin, Size::new(b.width(), b.height() - LABEL));
            return Some(boxes.iter().map(window).collect());
        }
        factor *= SMALLER;
    }
    None
}

/// The box of the window `shape` at `factor`, with its label, about where the
/// window's middle is and within `room`.
fn boxed(room: Rect, shape: &Rect, factor: f64) -> Rect {
    let size = Size::new(shape.width() * factor, shape.height() * factor + LABEL);
    let middle = shape.center();
    let corner = Point::new(middle.x - size.width / 2.0, middle.y - size.height / 2.0);
    kept(room, Rect::new(corner, size))
}

/// `place` moved into `room`.
fn kept(room: Rect, place: Rect) -> Rect {
    let x = place.left().min(room.right() - place.width()).max(room.left());
    let y = place.top().min(room.bottom() - place.height()).max(room.top());
    Rect::new(Point::new(x, y), place.size)
}

fn within(room: Rect, place: &Rect) -> bool {
    place.left() >= room.left() - CLOSE
        && place.top() >= room.top() - CLOSE
        && place.right() <= room.right() + CLOSE
        && place.bottom() <= room.bottom() + CLOSE
}

/// How far `first`, which lies before `second`, has to go from it in each
/// direction for the gap to be between them; both above zero when they are
/// too close.
fn overlap(first: &Rect, second: &Rect) -> (f64, f64) {
    let along = |from: f64, to: f64, other_from: f64, other_to: f64| {
        if from + to <= other_from + other_to {
            to - other_from + GAP
        } else {
            other_to - from + GAP
        }
    };
    (
        along(first.left(), first.right(), second.left(), second.right()),
        along(first.top(), first.bottom(), second.top(), second.bottom()),
    )
}

fn apart(boxes: &[Rect]) -> bool {
    boxes.iter().enumerate().all(|(at, first)| {
        boxes[at + 1..].iter().all(|second| {
            let (across, down) = overlap(first, second);
            across <= CLOSE || down <= CLOSE
        })
    })
}

/// One round: each pair that is too close moves apart, half each, along the
/// direction in which that takes the shorter way.
fn push(room: Rect, boxes: &mut [Rect]) {
    for first in 0..boxes.len() {
        for second in first + 1..boxes.len() {
            let (across, down) = overlap(&boxes[first], &boxes[second]);
            if across <= CLOSE || down <= CLOSE {
                continue;
            }
            let (one, two) = (boxes[first].center(), boxes[second].center());
            let (x, y) = if across <= down {
                (if one.x <= two.x { across / 2.0 } else { -across / 2.0 }, 0.0)
            } else {
                (0.0, if one.y <= two.y { down / 2.0 } else { -down / 2.0 })
            };
            boxes[first] = moved(room, boxes[first], -x, -y);
            boxes[second] = moved(room, boxes[second], x, y);
        }
    }
}

fn moved(room: Rect, place: Rect, x: f64, y: f64) -> Rect {
    kept(room, Rect::new(Point::new(place.left() + x, place.top() + y), place.size))
}

/// How `shapes`, which are in reading order, lie in rows.
struct Rows {
    lines: Vec<Vec<usize>>,
    factor: f64,
    gap: f64,
    label: f64,
}

/// As many rows as let the windows be largest. The gaps and labels give way
/// in a room so small that they alone would fill it.
fn best_rows(room: Rect, shapes: &[Rect]) -> Rows {
    let (mut gap, mut label) = (GAP, LABEL);
    loop {
        let best = (1..=shapes.len())
            .filter_map(|count| {
                let lines = lines(shapes, shapes.len().div_ceil(count));
                let factor = factor(room, shapes, &lines, gap, label);
                (factor > 0.0).then_some((factor, lines))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((factor, lines)) => return Rows { lines, factor, gap, label },
            None if shapes.is_empty() => {
                return Rows { lines: Vec::new(), factor: 1.0, gap, label };
            }
            None => (gap, label) = (gap / 2.0, label / 2.0),
        }
    }
}

/// The windows in lines of `length`, each from left to right.
fn lines(shapes: &[Rect], length: usize) -> Vec<Vec<usize>> {
    let all: Vec<usize> = (0..shapes.len()).collect();
    all.chunks(length.max(1))
        .map(|line| {
            let mut line = line.to_vec();
            line.sort_by(|&a, &b| shapes[a].center().x.total_cmp(&shapes[b].center().x));
            line
        })
        .collect()
}

fn highest(shapes: &[Rect], line: &[usize]) -> f64 {
    line.iter().map(|&at| shapes[at].height()).fold(0.0, f64::max)
}

/// The largest factor at which `lines` fit in `room`, at most 1; nothing
/// above 0 when the gaps and labels alone do not.
fn factor(room: Rect, shapes: &[Rect], lines: &[Vec<usize>], gap: f64, label: f64) -> f64 {
    let across = lines.iter().map(|line| {
        let wide: f64 = line.iter().map(|&at| shapes[at].width()).sum();
        (room.width() - gap * (line.len() - 1) as f64) / wide
    });
    let high: f64 = lines.iter().map(|line| highest(shapes, line)).sum();
    let count = lines.len() as f64;
    let down = (room.height() - count * label - (count - 1.0).max(0.0) * gap) / high;
    across.chain([down]).fold(1.0, f64::min)
}

/// The places of `lines` at `factor`, the rows and each row's windows in the
/// middle.
fn laid(
    room: Rect,
    shapes: &[Rect],
    lines: &[Vec<usize>],
    factor: f64,
    gap: f64,
    label: f64,
) -> Vec<Rect> {
    let heights: Vec<f64> = lines.iter().map(|line| highest(shapes, line) * factor).collect();
    let count = lines.len() as f64;
    let whole: f64 = heights.iter().sum::<f64>() + count * label + (count - 1.0).max(0.0) * gap;
    let mut top = room.top() + (room.height() - whole) / 2.0;
    let mut places = vec![Rect::default(); shapes.len()];
    for (line, height) in lines.iter().zip(heights) {
        let wide: f64 = line.iter().map(|&at| shapes[at].width() * factor).sum::<f64>()
            + gap * (line.len() - 1) as f64;
        let mut left = room.left() + (room.width() - wide) / 2.0;
        for &at in line {
            let size = Size::new(shapes[at].width() * factor, shapes[at].height() * factor);
            places[at] = Rect::new(Point::new(left, top + (height - size.height) / 2.0), size);
            left += size.width + gap;
        }
        top += height + label + gap;
    }
    places
}

/// The window that the arrow `direction` goes to from `from`: the nearest of
/// those whose middle lies that way, with a way to the side counted twice.
/// None where no window lies that way.
#[must_use]
pub fn next(places: &[Rect], from: usize, direction: Direction) -> Option<usize> {
    let here = places.get(from)?.center();
    let way = |place: &Rect| {
        let there = place.center();
        let (x, y) = (there.x - here.x, there.y - here.y);
        let (ahead, side) = match direction {
            Direction::Left => (-x, y),
            Direction::Right => (x, y),
            Direction::Up => (-y, x),
            Direction::Down => (y, x),
        };
        (ahead > 1.0).then_some(ahead + 2.0 * side.abs())
    };
    places
        .iter()
        .enumerate()
        .filter_map(|(at, place)| Some((at, way(place)?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(at, _)| at)
}

#[cfg(test)]
mod tests;
