// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Something at the start of a line and something at its end, which goes
//! beneath when the line has no room for both: with large text the choices
//! at the foot of a window are read whole, and its buttons stay buttons.

use dukui::layout::{Children, Constraints, Layout, Point, Rect, Size, layout};
use dukui::prelude::*;

/// `first` at the start and `last` at the end, on one line or on two.
pub fn ends<C>(first: impl IntoElement<C>, last: impl IntoElement<C>) -> Element<C> {
    layout(Ends, [first.into_element(), last.into_element()])
}

struct Ends;

/// Both children as large as they are by themselves, and the gap between.
fn measured(width: f64, children: &mut Children<'_>) -> (Size, Size, f64) {
    let room = Constraints::loose(Size::new(width, f64::INFINITY));
    (children.measure(0, room), children.measure(1, room), children.space(Space::Related))
}

impl Layout for Ends {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let width = room.max.width;
        let (first, last, gap) = measured(width, children);
        let height = if first.width + gap + last.width <= width {
            first.height.max(last.height)
        } else {
            first.height + gap + last.height
        };
        Size::new(width, height)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let width = bounds.width();
        let (first, last, gap) = measured(width, children);
        let at_end = (width - last.width).max(0.0);
        let (above, below) = if first.width + gap + last.width <= width {
            let middle = |size: Size| (bounds.height() - size.height) / 2.0;
            (middle(first), middle(last))
        } else {
            (0.0, first.height + gap)
        };
        children.place(0, Point::new(0.0, above), first);
        children.place(1, Point::new(at_end, below), last);
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::layout_of;

    use super::*;

    #[test]
    fn what_has_no_room_at_the_end_goes_beneath() {
        let sizes = [Size::new(200.0, 20.0), Size::new(100.0, 30.0)];
        let at = |width: f64| {
            let room = Constraints::loose(Size::new(width, 500.0));
            let places = layout_of(Ends, &sizes, room).into_iter();
            places.map(|place| place.unwrap().origin).collect::<Vec<_>>()
        };
        assert_eq!(at(400.0), [Point::new(0.0, 5.0), Point::new(300.0, 0.0)]);
        let beneath = at(300.0);
        assert_eq!(beneath[0], Point::new(0.0, 0.0));
        assert!(beneath[1].x == 200.0 && beneath[1].y > 20.0, "{beneath:?}");
    }
}
