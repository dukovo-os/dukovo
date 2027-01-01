// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layout (section 11 of the design): the layout macros `col!`, `row!`,
//! `button_row!`, `wrap!`, `stack!` and `split!`; `spacer()`, `grid(..)`,
//! `grid_auto(..)`, `scroll(..)` and layouts of an app's own; the spacing
//! grid, alignment and `Transform`; `FieldFit`, a field in units of its
//! own; and the shapes, places and sizes in logical pixels that a canvas's
//! painter fills, strokes and clips to.
//!
//! Layout is one pass, as section 11.2 says: a parent gives each child the
//! smallest and the largest size it may take, the child chooses its size,
//! and the parent places it. The window tree (`window_tree::pass`) applies
//! each element's modifiers around its widget's layout; the files here are
//! the widgets of the layout kinds. When a view shows the wrong
//! arrangement, read the node's name in the element's `Debug` output (it
//! is the macro that made it), and a debug build's log, which names each
//! element that does not fit, once.

mod adaptive;
mod custom;
mod ends;
mod field_fit;
mod first_fit;
mod grid;
mod layers;
mod like;
mod linear;
mod scroll;
mod space;
mod split;
mod transform;
mod wrap;

use std::any::Any;
use std::rc::Rc;

pub use adaptive::{Adaptive, Room, adaptive, responsive};
#[cfg(feature = "testing")]
pub(crate) use custom::ChildSource;
pub use custom::{Children, Layout, layout};
pub use dukui_render::geometry::{
    Circle, Line, Path, Point, Rect, RoundedRect, Shape, Size, Vector,
};
pub use ends::row_ends;
pub use field_fit::FieldFit;
pub use first_fit::first_fit;
pub(crate) use grid::widest;
pub use grid::{Grid, grid, grid_auto};
pub(crate) use layers::{Layers, OverlayKind};
pub(crate) use like::high_as;
#[cfg(feature = "preview")]
pub(crate) use scroll::PageTurn;
pub(crate) use scroll::{
    Bar, Coasting, Follow, MOVING_EVERY, ScrollOptions, ScrollWidget, Stride, TRACK, Told,
    edge_speed, next_page, paint_bar, paint_thumb, pixels, record, rows, thumb_layer,
};
pub use scroll::{Edge, Scroll, ScrollPosition, Snap, scroll};
pub(crate) use space::Sides;
pub use space::{Align, Anchor, Gap, Inset, Space};
pub(crate) use split::Splits;
pub use split::{Pane, Split, pane, split};
pub use transform::Transform;

pub use crate::widget::{Constraints, Length};

use crate::IntoElement;
use crate::access;
use crate::element::{Element, ElementKind, Kind};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
pub(crate) use linear::Axis;

/// How a layout node of the macros arranges its children.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrangement {
    /// Children stacked down (`col!`).
    Col,
    /// Children along the reading direction (`row!`).
    Row,
    /// The buttons that end a form, a page or a dialog, one under the other
    /// where they don't fit in a line (`button_row!`).
    ButtonRow,
    /// Children along the reading direction, on a new line when one does
    /// not fit (`wrap!`).
    Wrap,
    /// Children drawn on top of each other (`stack!`).
    Stack,
}

impl ElementKind for Arrangement {
    fn name(&self) -> &'static str {
        match self {
            Arrangement::Col => "col",
            Arrangement::Row => "row",
            Arrangement::ButtonRow => "button_row",
            Arrangement::Wrap => "wrap",
            Arrangement::Stack => "stack",
        }
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Arranged { kind: *self })
    }
}

/// The widget of the layout macros' nodes.
struct Arranged {
    kind: Arrangement,
}

impl AnyWidget for Arranged {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<Arrangement>()
            && *kind != self.kind
        {
            self.kind = *kind;
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let gap = cx.spacing(Space::Related);
        let line = |axis, align, at_end, reversed| linear::Line {
            axis,
            gap,
            align,
            at_end,
            reversed,
            fills: false,
        };
        match self.kind {
            Arrangement::Col => {
                let line = line(Axis::Down, cx.align(Align::Start), false, false);
                linear::lay_out(cx, room, &line)
            }
            Arrangement::Row => {
                let line = line(Axis::Across, cx.align(Align::Center), false, false);
                linear::lay_out(cx, room, &line)
            }
            // No button's words are cut.
            Arrangement::ButtonRow if passes(cx, room, gap) => one_under_the_other(cx, room),
            Arrangement::ButtonRow => {
                // Listed default first, shown in the desktop style's order
                // (section 15.4).
                let reversed = cx.env().style.default_button_last();
                let line = line(Axis::Across, cx.align(Align::Center), true, reversed);
                linear::lay_out(cx, room, &line)
            }
            Arrangement::Wrap => wrap::lay_out(cx, room),
            Arrangement::Stack => Layers.layout(cx, room),
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        // The parts of a stack lie on one another, and so do their shadows.
        if self.kind == Arrangement::Stack {
            cx.paint_children(painter);
        } else {
            cx.paint_side_by_side(painter);
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if self.kind == Arrangement::ButtonRow {
            node.set_role(access::Role::Group);
        }
    }
}

/// Whether the children in one line, `gap` apart, pass the width of `room`.
fn passes(cx: &mut LayoutCx<'_>, room: Constraints, gap: f64) -> bool {
    let each = Constraints::loose(room.max);
    let shown: Vec<usize> = (0..cx.len()).filter(|index| !cx.is_nothing(*index)).collect();
    let mut along = gap * shown.len().saturating_sub(1) as f64;
    for index in shown {
        let fills = cx.child(index).width.shares().is_some();
        along += if fills { 0.0 } else { cx.measure(index, each).width };
    }
    along > room.max.width + linear::SLACK
}

/// Lays the children out down `room`, the first on top, each as wide as it.
fn one_under_the_other(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
    let gap = cx.line_spacing(Space::Related);
    let least = Size::new(room.max.width, 0.0);
    let mut down = 0.0;
    for index in 0..cx.len() {
        let size = cx.measure(index, Constraints { min: least, max: room.max });
        if cx.is_nothing(index) {
            cx.place(index, Point::new(0.0, down), Size::default());
            continue;
        }
        down += if down > 0.0 { gap } else { 0.0 };
        cx.place(index, Point::new(0.0, down), size);
        down += size.height;
    }
    room.grow(Size::new(room.max.width, down))
}

/// A node of `arrangement` holding `children`, for the layout macros.
#[doc(hidden)]
#[track_caller]
pub fn arrange<C>(
    arrangement: Arrangement,
    children: impl IntoIterator<Item = Element<C>>,
) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(arrangement)), children.into_iter().collect(), false)
}

/// Takes the room left over in a row or a column: `row![title, spacer(), button]` puts the button
/// at the end.
#[track_caller]
pub fn spacer<C>() -> Element<C> {
    Element::new(Kind::Widget(Rc::new(SpacerKind)), Vec::new(), false)
        .width(Length::Fill)
        .height(Length::Fill)
}

/// The name of a spacer's node, which a row of items that draws lines
/// between neighbors reads to leave a spacer without one.
pub(crate) const SPACER: &str = "spacer";

/// A spacer's node: nothing to draw.
struct SpacerKind;

impl ElementKind for SpacerKind {
    fn name(&self) -> &'static str {
        SPACER
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Layers)
    }
}

/// Stacks the elements `children` yields down, as `col!` does for children
/// written out. Each child of an iterator needs a key, so the state its
/// widget keeps follows it when the items move.
#[track_caller]
pub fn col<C, E: IntoElement<C>>(children: impl IntoIterator<Item = E>) -> Element<C> {
    yielded(Arrangement::Col, children)
}

/// Stacks the elements `children` yields along the reading direction, as
/// `row!` does for children written out. Each child needs a key, as
/// [`col`]'s do.
#[track_caller]
pub fn row<C, E: IntoElement<C>>(children: impl IntoIterator<Item = E>) -> Element<C> {
    yielded(Arrangement::Row, children)
}

/// Places the elements `children` yields along the reading direction and
/// starts a new line when the next one does not fit, as `wrap!` does for
/// children written out. Each child of an iterator needs a key, so the
/// state its widget keeps follows it when the items move.
#[track_caller]
pub fn wrap<C, E: IntoElement<C>>(children: impl IntoIterator<Item = E>) -> Element<C> {
    yielded(Arrangement::Wrap, children)
}

/// Draws the elements `children` yields on top of each other, the last over
/// all others, as `stack!` does for children written out: the cards of a
/// pile, each with an `.offset_y(..)` of its own. Each child of an iterator
/// needs a key, so the state its widget keeps follows it when the items
/// move.
#[track_caller]
pub fn stack<C, E: IntoElement<C>>(children: impl IntoIterator<Item = E>) -> Element<C> {
    yielded(Arrangement::Stack, children)
}

#[track_caller]
fn yielded<C, E: IntoElement<C>>(
    arrangement: Arrangement,
    children: impl IntoIterator<Item = E>,
) -> Element<C> {
    let children = children.into_iter().map(IntoElement::into_element).collect();
    Element::new(Kind::Widget(Rc::new(arrangement)), children, true)
}

/// Stacks its children down.
#[macro_export]
macro_rules! col {
    ($($child:expr),* $(,)?) => { $crate::__layout!(Col; $($child),*) };
}

/// Stacks its children along the reading direction.
#[macro_export]
macro_rules! row {
    ($($child:expr),* $(,)?) => { $crate::__layout!(Row; $($child),*) };
}

/// Puts its buttons in the row that ends a form, a page or a dialog's own content.
/// Buttons that don't fit in one line stand one under the other, the first
/// on top.
#[macro_export]
macro_rules! button_row {
    ($($child:expr),* $(,)?) => { $crate::__layout!(ButtonRow; $($child),*) };
}

/// Places its children along the reading direction and starts a new line
/// when the next one does not fit. `wrap(iter)` takes them from an
/// iterator.
#[macro_export]
macro_rules! wrap {
    ($($child:expr),* $(,)?) => { $crate::__layout!(Wrap; $($child),*) };
}

/// Draws its children on top of each other, the same size. `stack(iter)`
/// takes them from an iterator.
#[macro_export]
macro_rules! stack {
    ($($child:expr),* $(,)?) => { $crate::__layout!(Stack; $($child),*) };
}

/// Puts its children side by side as panes with handles between them. A
/// child is any element, or a `pane(..)` with its own minimum width and
/// `.collapsible()`; the result takes `.id(..)`, `.compact_pane(..)` and
/// `.down()`, which puts them one under the other.
#[macro_export]
macro_rules! split {
    ($($child:expr),* $(,)?) => {
        $crate::layout::split([$($crate::IntoElement::into_element($child)),*])
    };
}

/// The node of the layout `$layout` holding `$child`ren, which the layout
/// macros share.
#[doc(hidden)]
#[macro_export]
macro_rules! __layout {
    ($layout:ident; $($child:expr),*) => {
        $crate::layout::arrange(
            $crate::layout::Arrangement::$layout,
            [$($crate::IntoElement::into_element($child)),*],
        )
    };
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod macro_tests {
    use crate::element::test_kind::boxed;
    use crate::{Element, IntoElement, wrap};

    fn leaf(name: &'static str) -> Element<()> {
        boxed(name, Vec::new())
    }

    fn shape(element: &Element<()>) -> (&'static str, Vec<&'static str>) {
        let children = element.node.children.iter().map(|child| child.kind.name()).collect();
        (element.node.kind.name(), children)
    }

    #[test]
    fn each_macro_makes_a_node_of_its_kind_holding_its_children() {
        let made: [Element<()>; 5] = [
            col![leaf("a"), leaf("b")],
            row![leaf("a"), leaf("b")],
            button_row![leaf("a"), leaf("b")],
            wrap![leaf("a"), leaf("b")],
            stack![leaf("a"), leaf("b")],
        ];
        let kinds: Vec<&str> = made.iter().map(|element| shape(element).0).collect();
        assert_eq!(kinds, ["col", "row", "button_row", "wrap", "stack"]);
        for element in &made {
            assert_eq!(shape(element).1, ["a", "b"]);
            assert!(!element.node.from_iterator);
        }
    }

    #[test]
    fn a_layout_may_be_empty_and_may_end_with_a_comma() {
        let empty: Element<()> = col![];
        assert!(empty.node.children.is_empty());
        let trailing: Element<()> = row![leaf("a"),];
        assert_eq!(shape(&trailing), ("row", vec!["a"]));
    }

    #[test]
    fn layouts_nest_and_children_keep_their_keys() {
        let inner: Element<()> = row![leaf("a").key(1_u32), leaf("b")];
        let outer: Element<()> = col![inner, leaf("c")];
        assert_eq!(shape(&outer), ("col", vec!["row", "c"]));
        assert_eq!(outer.node.children[0].children[0].key, leaf("a").key(1_u32).node.key);
    }

    #[test]
    fn wrap_over_an_iterator_marks_its_children_as_listed() {
        let chips: Element<()> = wrap(["x", "y", "z"].map(|name| leaf(name).key(name)));
        assert_eq!(shape(&chips), ("wrap", vec!["x", "y", "z"]));
        assert!(chips.node.from_iterator);
    }
}
