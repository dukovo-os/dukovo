// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layout (section 11 of the design): the layout macros `col!`, `row!`,
//! `button_row!`, `wrap!`, `stack!` and `split!`; `spacer()`, `grid(..)`,
//! `grid_auto(..)`, `scroll(..)` and layouts of an app's own; the spacing
//! grid, alignment and `Transform`; and the shapes, places and sizes in
//! logical pixels that a canvas's painter fills, strokes and clips to.
//!
//! Layout is one pass, as section 11.2 says: a parent gives each child the
//! smallest and the largest size it may take, the child chooses its size,
//! and the parent places it. The window tree (`window_tree::pass`) applies
//! each element's modifiers around its widget's layout; the files here are
//! the widgets of the layout kinds. When a view shows the wrong
//! arrangement, read the node's name in the element's `Debug` output (it
//! is the macro that made it), and a debug build's log, which names each
//! element that does not fit, once.

mod custom;
mod grid;
mod layers;
mod linear;
mod scroll;
mod space;
mod transform;
mod wrap;

use std::any::Any;
use std::rc::Rc;

#[cfg(feature = "testing")]
pub(crate) use custom::ChildSource;
pub use custom::{Children, Layout, layout};
pub use dukui_render::geometry::{
    Circle, Line, Path, Point, Rect, RoundedRect, Shape, Size, Vector,
};
pub use grid::{Grid, grid, grid_auto};
pub(crate) use layers::{Layers, OverlayKind};
pub(crate) use scroll::{
    Bar, Coasting, ScrollOptions, ScrollWidget, TRACK, Told, next_page, paint_bar, pixels, record,
    rows, thumb_layer,
};
pub use scroll::{Edge, Scroll, ScrollPosition, Snap, scroll};
pub use space::{Align, Anchor, Gap, Space};
pub use transform::Transform;

pub use crate::widget::{Constraints, Length};

use crate::IntoElement;
use crate::access;
use crate::element::{Element, ElementKind, Kind};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use linear::Axis;

/// The width of the line between a split's panes.
const DIVIDER: f64 = 1.0;

/// How a layout node of the macros arranges its children.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrangement {
    /// Children stacked down (`col!`).
    Col,
    /// Children along the reading direction (`row!`).
    Row,
    /// The buttons that end a form, a page or a dialog (`button_row!`).
    ButtonRow,
    /// Children along the reading direction, on a new line when one does
    /// not fit (`wrap!`).
    Wrap,
    /// Children drawn on top of each other (`stack!`).
    Stack,
    /// Panes side by side with handles between them (`split!`).
    Split,
}

impl ElementKind for Arrangement {
    fn name(&self) -> &'static str {
        match self {
            Arrangement::Col => "col",
            Arrangement::Row => "row",
            Arrangement::ButtonRow => "button_row",
            Arrangement::Wrap => "wrap",
            Arrangement::Stack => "stack",
            Arrangement::Split => "split",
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
            Arrangement::ButtonRow => {
                // Listed default first, shown in the desktop style's order
                // (section 15.4).
                let reversed = cx.env().style.default_button_last();
                let line = line(Axis::Across, cx.align(Align::Center), true, reversed);
                linear::lay_out(cx, room, &line)
            }
            Arrangement::Split => {
                let line = linear::Line {
                    gap: DIVIDER,
                    fills: true,
                    ..line(Axis::Across, Align::Stretch, false, false)
                };
                linear::lay_out(cx, room, &line)
            }
            Arrangement::Wrap => wrap::lay_out(cx, room),
            Arrangement::Stack => Layers.layout(cx, room),
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        if self.kind == Arrangement::Split {
            let color = cx.color(dukui_tokens::Token::Border);
            let bounds = cx.bounds();
            let places: Vec<Rect> =
                (0..cx.len()).filter_map(|index| cx.child_place(index)).collect();
            for pair in places.windows(2) {
                let (left, right) = if pair[0].left() < pair[1].left() {
                    (pair[0], pair[1])
                } else {
                    (pair[1], pair[0])
                };
                let divider = Rect::new(
                    Point::new(left.right(), bounds.top()),
                    Size::new((right.left() - left.right()).max(0.0), bounds.height()),
                );
                painter.fill(&divider, color);
            }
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

/// A node of `arrangement` holding `children`, for the layout macros.
#[doc(hidden)]
pub fn arrange<C>(
    arrangement: Arrangement,
    children: impl IntoIterator<Item = Element<C>>,
) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(arrangement)), children.into_iter().collect(), false)
}

/// The room left over in a row or a column: `row![title, spacer(),
/// button]` puts the button at the end.
pub fn spacer<C>() -> Element<C> {
    Element::new(Kind::Widget(Rc::new(SpacerKind)), Vec::new(), false)
        .width(Length::Fill)
        .height(Length::Fill)
}

/// A spacer's node: nothing to draw.
struct SpacerKind;

impl ElementKind for SpacerKind {
    fn name(&self) -> &'static str {
        "spacer"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Layers)
    }
}

/// Places the elements `children` yields along the reading direction and
/// starts a new line when the next one does not fit, as `wrap!` does for
/// children written out. Each child of an iterator needs a key, so the
/// state its widget keeps follows it when the items move.
pub fn wrap<C, E: IntoElement<C>>(children: impl IntoIterator<Item = E>) -> Element<C> {
    let children = children.into_iter().map(IntoElement::into_element).collect();
    Element::new(Kind::Widget(Rc::new(Arrangement::Wrap)), children, true)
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

/// The row of buttons that ends a form, a page or a dialog's own content.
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

/// Draws its children on top of each other, the same size.
#[macro_export]
macro_rules! stack {
    ($($child:expr),* $(,)?) => { $crate::__layout!(Stack; $($child),*) };
}

/// Puts its children side by side as panes with handles between them.
#[macro_export]
macro_rules! split {
    ($($child:expr),* $(,)?) => { $crate::__layout!(Split; $($child),*) };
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
        let made: [Element<()>; 6] = [
            col![leaf("a"), leaf("b")],
            row![leaf("a"), leaf("b")],
            button_row![leaf("a"), leaf("b")],
            wrap![leaf("a"), leaf("b")],
            stack![leaf("a"), leaf("b")],
            split![leaf("a"), leaf("b")],
        ];
        let kinds: Vec<&str> = made.iter().map(|element| shape(element).0).collect();
        assert_eq!(kinds, ["col", "row", "button_row", "wrap", "stack", "split"]);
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
