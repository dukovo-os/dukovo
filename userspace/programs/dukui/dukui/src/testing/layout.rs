// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Laying out alone: a layout of an app's own over children of given sizes
//! (section 11.10 of the design), and, for DukUI's own property tests, a
//! whole element in a window of a given size.
//!
//! [`layout_of`] measures and places through the same `Children` a window
//! gives a layout, in the built-in theme, and fails as a window's pass
//! fails when a child is measured under a third set of constraints.

use std::any::Any;

use dukui_tokens::Resolved;

use crate::element::Element;
use crate::layout::{ChildSource, Children, Constraints, Layout, Point, Rect, Size, Space};
use crate::log;
use crate::reconcile::Retained;
use crate::window_tree::WindowTree;
use crate::window_tree::env::{Direction, Env};

/// Gives the places `layout` chooses within `room` for children of `sizes`, in
/// order, from the layout's start corner; `None` for a child it did not
/// place. Each child takes the size nearest its own that meets the
/// constraints it is measured under.
///
/// # Panics
///
/// In a debug build, when the layout measures a child under more than two
/// different constraints, as a window's layout pass does.
#[expect(
    clippy::needless_pass_by_value,
    reason = "section 11.10 hands the layout over by value, as `layout(..)` takes it"
)]
pub fn layout_of(layout: impl Layout, sizes: &[Size], room: Constraints) -> Vec<Option<Rect>> {
    let mut children = Fixed {
        sizes,
        asked: vec![Vec::new(); sizes.len()],
        places: vec![None; sizes.len()],
        tokens: Resolved::built_in(),
    };
    let size = room.fit(layout.size(room, &mut Children::new(&mut children)));
    layout.place(Rect::new(Point::new(0.0, 0.0), size), &mut Children::new(&mut children));
    children.places
}

/// Children of fixed sizes.
struct Fixed<'a> {
    sizes: &'a [Size],
    /// The different constraints each child was measured under.
    asked: Vec<Vec<Constraints>>,
    places: Vec<Option<Rect>>,
    tokens: &'a Resolved,
}

impl ChildSource for Fixed<'_> {
    fn len(&self) -> usize {
        self.sizes.len()
    }

    fn measure(&mut self, index: usize, room: Constraints) -> Size {
        let asked = &mut self.asked[index];
        if !asked.contains(&room) {
            if asked.len() == 2 {
                log::bug(format_args!(
                    "child {index} was asked its size under a third set of constraints \
                     ({room:?}); a layout may measure a child under two at most"
                ));
            }
            asked.push(room);
        }
        room.fit(self.sizes[index])
    }

    fn place(&mut self, index: usize, origin: Point, size: Size) {
        self.places[index] = Some(Rect::new(origin, size));
    }

    fn data(&self, _index: usize) -> Option<&dyn Any> {
        None
    }

    fn space(&self, space: Space) -> f64 {
        space.px(self.tokens)
    }
}

/// What laying an element out in a window gave one of its nodes.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct LaidNode {
    /// The node's kind: `col`, `scroll`, `empty`.
    pub name: &'static str,
    /// How many nodes are above it.
    pub depth: usize,
    /// Each set of constraints it was measured under in the pass that
    /// last laid it out, with the size it chose.
    pub measured: Vec<(Constraints, Size)>,
    /// Its place in the window, snapped to device pixels, before its
    /// transforms.
    pub place: Rect,
}

/// Lays `element` out in a window of `size` logical pixels at screen
/// `scale`, right to left when `right_to_left`, and gives every node that
/// was placed, parents before their children.
#[doc(hidden)]
pub fn lay_out_in_window<C>(
    element: &Element<C>,
    size: Size,
    scale: f64,
    right_to_left: bool,
) -> Vec<LaidNode> {
    let mut env = Env::for_tests();
    env.scale = scale;
    if right_to_left {
        env.direction = Direction::RightToLeft;
    }
    let mut window = WindowTree::new(env);
    window.show(&element.node);
    window.layout(size);
    let mut nodes = Vec::new();
    if let Some(root) = window.node(&[]) {
        collect(root, 0, &mut nodes);
    }
    nodes
}

fn collect(node: &Retained, depth: usize, nodes: &mut Vec<LaidNode>) {
    nodes.push(LaidNode {
        name: node.name,
        depth,
        measured: node.laid.measured().map(|(room, measure)| (room, measure.size)).collect(),
        place: node.place,
    });
    for child in node.children.iter().filter(|child| child.laid.placed) {
        collect(child, depth + 1, nodes);
    }
}

#[cfg(test)]
mod tests {
    use super::layout_of;
    use crate::layout::{Children, Constraints, Layout, Point, Rect, Size, Space};

    /// Pictures in columns of equal width, each placed in the shortest
    /// column so far: section 11.10's sample.
    struct Masonry {
        columns: usize,
        gap: Space,
    }

    impl Layout for Masonry {
        fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
            room.fit(self.place_all(room.max_width(), children, false))
        }

        fn place(&self, bounds: Rect, children: &mut Children<'_>) {
            self.place_all(bounds.width(), children, true);
        }
    }

    impl Masonry {
        fn place_all(&self, width: f64, children: &mut Children<'_>, place: bool) -> Size {
            let gap = children.space(self.gap);
            let column = (width - gap * (self.columns - 1) as f64) / self.columns as f64;
            let mut heights = vec![0.0_f64; self.columns];
            for i in 0..children.len() {
                let size = children.measure(i, Constraints::width(column));
                let (shortest, top) =
                    heights.iter().copied().enumerate().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
                if place {
                    children.place(i, Point::new(shortest as f64 * (column + gap), top), size);
                }
                heights[shortest] = top + size.height + gap;
            }
            Size::new(width, heights.into_iter().fold(0.0, f64::max) - gap)
        }
    }

    fn at(x: f64, y: f64, height: f64) -> Option<Rect> {
        Some(Rect::new(Point::new(x, y), Size::new(102.0, height)))
    }

    #[test]
    fn the_masonry_sample_fills_the_shortest_column() {
        let sizes = [100.0, 50.0, 80.0, 60.0, 40.0].map(|height| Size::new(100.0, height));
        let room = Constraints::loose(Size::new(320.0, f64::INFINITY));
        let places = layout_of(Masonry { columns: 3, gap: Space::Related }, &sizes, room);
        assert_eq!(
            places,
            [
                at(0.0, 0.0, 100.0),
                at(109.0, 0.0, 50.0),
                at(218.0, 0.0, 80.0),
                at(109.0, 57.0, 60.0),
                at(218.0, 87.0, 40.0)
            ]
        );
    }

    /// A layout that measures its child under a new width on each call.
    struct Restless;

    impl Layout for Restless {
        fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
            children.measure(0, Constraints::width(10.0));
            children.measure(0, Constraints::width(20.0));
            room.min
        }

        fn place(&self, _bounds: Rect, children: &mut Children<'_>) {
            children.measure(0, Constraints::width(30.0));
        }
    }

    #[test]
    #[should_panic(expected = "child 0 was asked its size under a third set of constraints")]
    fn a_third_set_of_constraints_fails_as_in_a_window() {
        layout_of(Restless, &[Size::new(5.0, 5.0)], Constraints::unbounded());
    }

    /// A layout that shows its first child only, at its own size.
    struct FirstOnly;

    impl Layout for FirstOnly {
        fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
            children.measure(0, room)
        }

        fn place(&self, _bounds: Rect, children: &mut Children<'_>) {
            let size = children.measure(0, Constraints::unbounded());
            children.place(0, Point::new(0.0, 0.0), size);
        }
    }

    #[test]
    fn a_child_left_unplaced_has_no_place() {
        let sizes = [Size::new(5.0, 5.0), Size::new(6.0, 6.0)];
        let places = layout_of(FirstOnly, &sizes, Constraints::loose(Size::new(4.0, 4.0)));
        assert_eq!(places, [Some(Rect::new(Point::new(0.0, 0.0), Size::new(5.0, 5.0))), None]);
    }
}
