// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The steps of an address in a row. When they are wider than their room
//! the first ones give way to three dots, and the last one, which is where
//! the person is, stays whatever the room.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dukui::access::Node;
use dukui::layout::{Constraints, Point, Size};
use dukui::prelude::*;
use dukui::widget::{
    AccessCx, BuildCx, Event, EventCx, Handled, LayoutCx, PaintCx, PointerButton, UpdateCx, Widget,
};

/// How many of the steps gave way, for the menu of the dots.
pub type Folded = Arc<AtomicUsize>;

/// `lead`, then `dots` where steps gave way, then `steps`. `folded` says how
/// many did. A press where there is none of them sends `empty`.
pub fn steps<V: Commands>(
    folded: &Folded,
    lead: Element<V>,
    dots: Element<V>,
    steps: Vec<Element<V>>,
    empty: V,
) -> Element<V> {
    let row = Laid { count: BEFORE + steps.len(), folded: Arc::clone(folded), empty };
    let children = [lead, dots].into_iter().chain(steps);
    <Row<V> as Widget<V>>::element_with(row, children)
}

/// What the row is made of beside its children.
#[derive(Clone)]
pub struct Laid<C> {
    /// How many children there are.
    count: usize,
    folded: Folded,
    empty: C,
}

/// The children before the first step.
const BEFORE: usize = 2;
/// The one of them that shows only when steps gave way.
const DOTS: usize = 1;

struct Row<C> {
    laid: Laid<C>,
    /// The children that show.
    shown: Vec<usize>,
}

/// How many of the steps with these widths give way to dots `dots` wide in
/// `room`.
fn giving_way(widths: &[f64], dots: f64, room: f64) -> usize {
    let most = widths.len().saturating_sub(1);
    let fits = |&gone: &usize| {
        let dots = if gone == 0 { 0.0 } else { dots };
        dots + widths[gone..].iter().sum::<f64>() <= room
    };
    (0..most).find(fits).unwrap_or(most)
}

impl<C: Commands> Widget<C> for Row<C> {
    type Element = Laid<C>;

    fn build(laid: &Laid<C>, _cx: &mut BuildCx<'_>) -> Row<C> {
        Row { laid: laid.clone(), shown: Vec::new() }
    }

    fn update(&mut self, laid: &Laid<C>, cx: &mut UpdateCx<'_>) {
        self.laid = laid.clone();
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = room.max.height;
        let loose = Constraints::loose(Size::new(f64::INFINITY, height));
        let sizes: Vec<Size> = (0..self.laid.count).map(|at| cx.layout_child(at, loose)).collect();
        let widths: Vec<f64> = sizes[BEFORE..].iter().map(|size| size.width).collect();
        let left = room.max.width - sizes[0].width;
        let gone = giving_way(&widths, sizes[DOTS].width, left);
        self.laid.folded.store(gone, Ordering::Relaxed);
        let dots = (gone > 0).then_some(DOTS);
        self.shown = [0].into_iter().chain(dots).chain(BEFORE + gone..self.laid.count).collect();
        let mut across = 0.0;
        for &at in &self.shown {
            let mut size = sizes[at];
            if across + size.width > room.max.width {
                let rest = Size::new((room.max.width - across).max(0.0), height);
                size = cx.layout_child(at, Constraints::loose(rest));
            }
            cx.place_child(at, Point::new(across, ((height - size.height) / 2.0).max(0.0)));
            across += size.width;
        }
        room.max
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        for &at in &self.shown {
            cx.paint_child(at, painter);
        }
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer)
                if pointer.phase() == PointerPhase::Down
                    && pointer.button() == Some(PointerButton::Primary) =>
            {
                cx.send(self.laid.empty.clone());
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

#[cfg(test)]
mod tests {
    use super::giving_way;

    #[test]
    fn the_first_steps_give_way_and_the_last_one_never() {
        let widths = [50.0, 60.0, 70.0, 80.0];
        assert_eq!(giving_way(&widths, 20.0, 260.0), 0);
        assert_eq!(giving_way(&widths, 20.0, 259.0), 1);
        assert_eq!(giving_way(&widths, 20.0, 229.0), 2);
        assert_eq!(giving_way(&widths, 20.0, 100.0), 3);
        assert_eq!(giving_way(&widths, 20.0, 10.0), 3);
        assert_eq!(giving_way(&[50.0], 20.0, 10.0), 0);
        assert_eq!(giving_way(&[], 20.0, 10.0), 0);
    }
}
