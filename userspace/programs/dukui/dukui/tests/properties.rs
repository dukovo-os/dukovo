// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layout properties over random trees (section 11.2 of the design): every
//! size a node chooses meets the constraints it was asked under, every
//! place sits on device pixels at the window's scale, and no child is
//! measured under a third set of constraints in a pass, which fails a
//! debug build. The trees are drawn from a seeded generator, so a failure
//! names a seed that fails again on every run.

#![forbid(unsafe_code)]

// The seeded generator of PR 2c, which draws the same on every machine.
#[path = "../src/rng.rs"]
mod rng;

use std::panic::{self, AssertUnwindSafe};

use dukui::layout::{
    Align, Arrangement, Children, Constraints, Layout, Length, Point, Rect, Size, Space, arrange,
    grid, grid_auto, layout, scroll, spacer, split,
};
use dukui::testing::lay_out_in_window;
use dukui::{Element, IntoElement};
use rng::Rng;

type E = Element<()>;

/// How many trees each run lays out.
const TREES: u64 = 1000;

/// How far a size may pass its constraints: the rounding of sums of
/// floating-point lengths.
const SLACK: f64 = 1e-6;

/// Draws from a seeded generator, in the shapes a tree needs.
struct Draw(Rng);

impl Draw {
    fn below(&mut self, end: u64) -> u64 {
        self.0.next_u64() % end
    }

    fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }

    fn px(&mut self, most: u64) -> f64 {
        self.below(most * 4 + 1) as f64 / 4.0
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.below(from.len() as u64) as usize]
    }

    fn length(&mut self) -> Length {
        match self.below(6) {
            0 => Length::Fill,
            1 => Length::Share(1 + self.below(3) as u32),
            2 => Length::Fixed(self.px(120)),
            _ => Length::Shrink,
        }
    }
}

/// Places its children on a diagonal, each at its own size.
struct Diagonal;

impl Layout for Diagonal {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let mut corner = Size::default();
        for index in 0..children.len() {
            let size = children.measure(index, room.loosen());
            corner = Size::new(corner.width + size.width, corner.height + size.height);
        }
        room.fit(corner)
    }

    fn place(&self, _bounds: Rect, children: &mut Children<'_>) {
        let mut at = Point::new(0.0, 0.0);
        let space = children.space(Space::Tight);
        for index in 0..children.len() {
            let size = children.measure(index, Constraints::unbounded());
            children.place(index, at, size);
            at = Point::new(at.x + size.width + space, at.y + size.height);
        }
    }
}

fn leaf(draw: &mut Draw) -> E {
    let mut element =
        E::empty().width(Length::Fixed(draw.px(90))).height(Length::Fixed(draw.px(60)));
    if draw.chance(4) {
        element = E::empty().min_width(draw.px(80)).min_height(draw.px(40));
    }
    if draw.chance(5) {
        element = spacer();
    }
    element
}

fn children(draw: &mut Draw, depth: u32) -> Vec<E> {
    (0..draw.below(5)).map(|index| tree(draw, depth + 1).key(index)).collect()
}

fn tree(draw: &mut Draw, depth: u32) -> E {
    if depth >= 4 || (depth > 0 && draw.chance(3)) {
        let leaf = leaf(draw);
        return modified(draw, leaf);
    }
    let element = match draw.below(10) {
        0 => arrange(Arrangement::Row, children(draw, depth)),
        1 => arrange(Arrangement::Wrap, children(draw, depth)),
        2 => arrange(Arrangement::Stack, children(draw, depth)),
        3 => split(children(draw, depth)).into_element(),
        4 => arrange(Arrangement::ButtonRow, children(draw, depth)),
        5 => {
            let columns: Vec<Length> = (0..=draw.below(3)).map(|_| draw.length()).collect();
            let rows: Vec<Vec<E>> = (0..draw.below(3)).map(|_| children(draw, depth)).collect();
            grid(columns).rows(rows).into_element()
        }
        6 => grid_auto(draw.px(80) + 1.0, children(draw, depth)),
        7 => {
            let content = tree(draw, depth + 1);
            match draw.below(3) {
                0 => scroll(content).into_element(),
                1 => scroll(content).horizontal().into_element(),
                _ => scroll(content).both().into_element(),
            }
        }
        8 => layout(Diagonal, children(draw, depth)),
        _ => arrange(Arrangement::Col, children(draw, depth)),
    };
    modified(draw, element)
}

fn modified(draw: &mut Draw, mut element: E) -> E {
    if draw.chance(3) {
        element = element.padding(draw.px(8));
    }
    if draw.chance(3) {
        element = element.spacing(draw.pick(&[Space::Tight, Space::Related, Space::Section]));
    }
    if draw.chance(3) {
        element = element.width(draw.length());
    }
    if draw.chance(3) {
        element = element.height(draw.length());
    }
    if draw.chance(6) {
        element = element.min_width(draw.px(100));
    }
    if draw.chance(6) {
        element = element.max_height(draw.px(100));
    }
    if draw.chance(8) {
        element = element.aspect_ratio(0.5 + draw.px(2));
    }
    if draw.chance(5) {
        element = element.shrink_priority(draw.below(3) as i32);
    }
    if draw.chance(4) {
        element = element.align_self(draw.pick(&[
            Align::Start,
            Align::Center,
            Align::End,
            Align::Stretch,
        ]));
    }
    if draw.chance(8) {
        element = element.quarter_turns(draw.below(4) as i32);
    }
    if draw.chance(8) {
        element = element.rotate(draw.px(90)).scale(0.5 + draw.px(2));
    }
    element
}

fn on_device_pixels(length: f64, scale: f64) -> bool {
    let device = length * scale;
    (device - device.round()).abs() < 1e-6
}

#[test]
fn every_size_meets_its_constraints_and_every_place_its_pixels() {
    for seed in 0..TREES {
        let mut draw = Draw(Rng::seeded(seed));
        let view = tree(&mut draw, 0);
        let scale = draw.pick(&[1.0, 1.25, 1.5, 2.0]);
        // A window is a whole number of device pixels.
        let device = (20 + draw.below(560), 20 + draw.below(420));
        let window = Size::new(device.0 as f64 / scale, device.1 as f64 / scale);
        let right_to_left = draw.chance(2);
        let laid = panic::catch_unwind(AssertUnwindSafe(|| {
            lay_out_in_window(&view, window, scale, right_to_left)
        }));
        let nodes = laid.unwrap_or_else(|_| panic!("seed {seed} fails its layout pass: {view:?}"));
        assert_eq!(
            nodes[0].place,
            Rect::new(Point::new(0.0, 0.0), window),
            "seed {seed}: the root fills the window"
        );
        for node in &nodes {
            for (room, size) in &node.measured {
                let meets = size.width >= room.min.width - SLACK
                    && size.width <= room.max.width + SLACK
                    && size.height >= room.min.height - SLACK
                    && size.height <= room.max.height + SLACK;
                assert!(meets, "seed {seed}: {} chose {size:?} under {room:?}", node.name);
            }
            let place = node.place;
            for edge in [place.left(), place.top(), place.right(), place.bottom()] {
                assert!(
                    edge.is_finite() && on_device_pixels(edge, scale),
                    "seed {seed}: {} at {place:?} is off the pixels at {scale}",
                    node.name
                );
            }
        }
    }
}
