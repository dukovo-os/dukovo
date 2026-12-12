// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layout macros (sections 11.3 and 11.5 of the design): `col!`,
//! `row!`, `button_row!`, `wrap!` and `wrap(iter)`, `stack!` and `split!`;
//! and the shapes, places and sizes in logical pixels that a canvas's
//! painter fills, strokes and clips to (sections 11 and 22.1).
//!
//! Each makes an element node that records its kind and its children and
//! lays out nothing: sizes, spacing and alignment come with the layout
//! pass. The macros take each child through [`IntoElement`], so a builder,
//! an element and the result of a helper mix in one list. When a view
//! shows the wrong arrangement, read the node's name in the element's
//! `Debug` output: it is the macro that made it.

use std::rc::Rc;

use crate::IntoElement;
use crate::element::{Element, ElementKind, Kind};

pub use dukui_render::geometry::{
    Circle, Line, Path, Point, Rect, RoundedRect, Shape, Size, Transform, Vector,
};

/// How a layout node arranges its children.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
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

impl ElementKind for Layout {
    fn name(&self) -> &'static str {
        match self {
            Layout::Col => "col",
            Layout::Row => "row",
            Layout::ButtonRow => "button_row",
            Layout::Wrap => "wrap",
            Layout::Stack => "stack",
            Layout::Split => "split",
        }
    }
}

/// A node of `layout` holding `children`, for the layout macros.
#[doc(hidden)]
pub fn arrange<C>(layout: Layout, children: impl IntoIterator<Item = Element<C>>) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(layout)), children.into_iter().collect(), false)
}

/// Places the elements `children` yields along the reading direction and
/// starts a new line when the next one does not fit, as `wrap!` does for
/// children written out. Each child of an iterator needs a key, so the
/// state its widget keeps follows it when the items move.
pub fn wrap<C, E: IntoElement<C>>(children: impl IntoIterator<Item = E>) -> Element<C> {
    let children = children.into_iter().map(IntoElement::into_element).collect();
    Element::new(Kind::Widget(Rc::new(Layout::Wrap)), children, true)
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
            $crate::layout::Layout::$layout,
            [$($crate::IntoElement::into_element($child)),*],
        )
    };
}

#[cfg(test)]
mod tests {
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
