// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `wrap!` and `wrap(iter)`: children along the reading direction, on a new
//! line when the next does not fit (section 11.5 of the design), for chips,
//! tags and filters. Each child is measured once, with the whole width as
//! its room, so a child wider than the room takes a line of its own and
//! shortens as a line's children do.

use crate::layout::{Align, Point, Size, Space};
use crate::widget::{Constraints, LayoutCx};

/// Lays a wrap's children out within `room` and returns its size.
pub(crate) fn lay_out(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
    let gap = cx.spacing(Space::Related);
    let line_gap = cx.line_spacing(Space::Related);
    let align = cx.align(Align::Center);
    let avail = room.max.width;
    let child_room = Constraints::loose(Size::new(avail, room.max.height));
    let sizes: Vec<Size> = (0..cx.len()).map(|index| cx.measure(index, child_room)).collect();

    // Each line: its first child, the child past its last, and its size.
    let mut lines: Vec<(usize, usize, Size)> = Vec::new();
    let mut start = 0;
    let mut line = Size::default();
    // Whether the line has a child yet that stands for something.
    let mut begun = false;
    for (index, size) in sizes.iter().enumerate() {
        if cx.is_nothing(index) {
            continue;
        }
        let along = if begun { line.width + gap + size.width } else { size.width };
        let full = begun && along > avail;
        begun = true;
        if full {
            lines.push((start, index, line));
            start = index;
            line = *size;
        } else {
            line = Size::new(along, line.height.max(size.height));
        }
    }
    if start < sizes.len() {
        lines.push((start, sizes.len(), line));
    }

    let mut down = 0.0;
    let mut widest: f64 = 0.0;
    for (number, &(first, end, line)) in lines.iter().enumerate() {
        if number > 0 {
            down += line_gap;
        }
        let mut along = 0.0;
        for (index, &size) in sizes.iter().enumerate().take(end).skip(first) {
            let align = cx.child(index).align_self.unwrap_or(align);
            cx.place(index, Point::new(along, down + align.offset(line.height, size.height)), size);
            if !cx.is_nothing(index) {
                along += size.width + gap;
            }
        }
        down += line.height;
        widest = widest.max(line.width);
    }
    room.grow(Size::new(widest, down))
}
