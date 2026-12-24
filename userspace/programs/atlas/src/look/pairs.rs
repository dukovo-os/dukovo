// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Facts in pairs, a label and what it says: two lines of them beside each
//! other, or as many lines as a higher room holds, which shows more of
//! them.

use dukui::layout::{Children, Constraints, Layout, Point, Rect, Size, Space, layout};
use dukui::prelude::*;

/// How many lines there are in a room that is as low as it goes.
const LINES: usize = 2;
/// The room between two columns, in points.
const APART: f64 = 12.0;

/// `pairs` of a label and what it says, of which the `first` show in two
/// lines, and all in a higher room. The two lines are in the middle of a
/// room of the height `low`, and stay there as the room gets higher. A
/// column that is wider than what is left of the room does not show.
pub fn pairs<C: 'static>(
    pairs: impl IntoIterator<Item = (Element<C>, Element<C>)>,
    first: usize,
    low: f64,
) -> Element<C> {
    let parts = pairs
        .into_iter()
        .enumerate()
        .flat_map(|(at, (label, value))| [label.key((at, "label")), value.key((at, "value"))]);
    layout(Pairs { first, low }, parts)
}

struct Pairs {
    first: usize,
    low: f64,
}

/// A pair in its column, and where its two parts go.
struct Put {
    pair: usize,
    parts: [Rect; 2],
}

impl Pairs {
    /// Where the pairs go in `room`, and how large they are together.
    fn arrange(&self, room: Size, children: &mut Children<'_>) -> (Size, Vec<Put>) {
        let loose = Constraints::loose(Size::new(f64::INFINITY, f64::INFINITY));
        let sizes: Vec<Size> = (0..children.len()).map(|at| children.measure(at, loose)).collect();
        let line = sizes.iter().map(|size| size.height).fold(0.0, f64::max);
        let step = line + children.space(Space::Tight);
        let above = ((self.low - line - step) / 2.0).max(0.0);
        // A hair more, for a room that was measured by what is in it.
        let holds = (room.height - above + step - line + 0.1) / step;
        let lines = if holds.is_finite() { (holds.floor() as usize).max(LINES) } else { LINES };
        let all = sizes.len() / 2;
        let shown = if lines > LINES { all } else { all.min(self.first) };

        let mut puts = Vec::with_capacity(shown);
        let (mut left, mut wide, mut high) = (0.0, 0.0, 0.0_f64);
        for column in (0..shown).collect::<Vec<_>>().chunks(lines) {
            let widest = |part: usize| {
                column.iter().map(|pair| sizes[pair * 2 + part].width).fold(0.0, f64::max)
            };
            let (labels, values) = (widest(0) + children.space(Space::Related), widest(1));
            let right = left + labels + values;
            if right > room.width + 0.1 {
                break;
            }
            for (row, &pair) in column.iter().enumerate() {
                let top = above + row as f64 * step;
                let part = |part: usize, left: f64| {
                    Rect::new(Point::new(left, top), sizes[pair * 2 + part])
                };
                puts.push(Put { pair, parts: [part(0, left), part(1, left + labels)] });
                high = high.max(top + line);
            }
            wide = right;
            left = right + APART;
        }
        (Size::new(wide, high), puts)
    }
}

impl Layout for Pairs {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        self.arrange(room.max, children).0
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        for Put { pair, parts } in self.arrange(bounds.size, children).1 {
            for (part, rect) in parts.into_iter().enumerate() {
                children.place(pair * 2 + part, rect.origin, rect.size);
            }
        }
    }
}
