// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layouts of an app's own (section 11.10 of the design, ADR 1088): a
//! masonry of pictures, a radial menu, a timeline whose items sit at their
//! times.
//!
//! A [`Layout`] is two methods over its [`Children`]: `size` says how big
//! the layout is in the room its parent allows, and `place` places every
//! child. Both are plain functions of the layout's fields, the room and
//! the children, so DukUI may call them whenever the pass needs. Points
//! are logical pixels from the layout's start corner, and DukUI mirrors
//! them in a right-to-left language unless `mirrors` says not to. The
//! children's order stays the reading and focus order, wherever they sit.
//!
//! `testing::layout_of` runs a layout alone over children of given sizes,
//! through the same [`Children`].

use std::any::{Any, TypeId};
use std::rc::Rc;

use crate::IntoElement;
use crate::access;
use crate::element::{Element, ElementKind, Kind};
use crate::layout::{Point, Rect, Size, Space};
use crate::log;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// Arranges children in a way of the app's own.
pub trait Layout {
    /// How big the layout is within `room`, measuring its children with
    /// `children.measure` as it needs.
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size;

    /// Places each child within `bounds`, the size `size` chose, from the
    /// layout's start corner. A child not placed is not shown.
    fn place(&self, bounds: Rect, children: &mut Children<'_>);

    /// Whether DukUI mirrors the places in a right-to-left language; false
    /// for an arrangement with a direction of its own, such as a clock's
    /// face.
    fn mirrors(&self) -> bool {
        true
    }
}

/// What a layout reads of its children and does to them.
pub(crate) trait ChildSource {
    fn len(&self) -> usize;
    fn measure(&mut self, index: usize, room: Constraints) -> Size;
    fn place(&mut self, index: usize, origin: Point, size: Size);
    fn data(&self, index: usize) -> Option<&dyn Any>;
    fn space(&self, space: Space) -> f64;
}

/// Gives a [`Layout`] its children: their number, their sizes under constraints, their places, and
/// the values `.layout_data(..)` gave them.
pub struct Children<'a> {
    source: &'a mut dyn ChildSource,
}

impl<'a> Children<'a> {
    pub(crate) fn new(source: &'a mut dyn ChildSource) -> Children<'a> {
        Children { source }
    }

    /// How many children there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.source.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.source.len() == 0
    }

    /// Child `index`'s size under `room`, which it meets. Asking again with
    /// the same constraints in one pass costs nothing; a child asked under
    /// more than two different constraints in one pass fails a debug build.
    ///
    /// # Panics
    ///
    /// If `index` is not below [`Children::len`].
    pub fn measure(&mut self, index: usize, room: Constraints) -> Size {
        self.source.measure(index, room)
    }

    /// Places child `index` at `origin`, from the layout's start corner, at
    /// `size`: a size it was measured at, or a smaller one, which clips it.
    ///
    /// # Panics
    ///
    /// If `index` is not below [`Children::len`].
    pub fn place(&mut self, index: usize, origin: Point, size: Size) {
        self.source.place(index, origin, size);
    }

    /// The value of type `T` that `.layout_data(..)` gave child `index`,
    /// if it gave one of that type.
    ///
    /// # Panics
    ///
    /// If `index` is not below [`Children::len`].
    #[must_use]
    pub fn data<T: 'static>(&self, index: usize) -> Option<&T> {
        self.source.data(index)?.downcast_ref()
    }

    /// The size of `space` in the person's theme, in logical pixels.
    #[must_use]
    pub fn space(&self, space: Space) -> f64 {
        self.source.space(space)
    }
}

/// Arranges the elements `children` yields by `layout`. Each child of an
/// iterator needs a key, so the state its widget keeps follows it.
#[track_caller]
pub fn layout<C, L, E>(layout: L, children: impl IntoIterator<Item = E>) -> Element<C>
where
    L: Layout + 'static,
    E: IntoElement<C>,
{
    let children = children.into_iter().map(IntoElement::into_element).collect();
    Element::new(Kind::Widget(Rc::new(CustomKind::of(layout))), children, true)
}

/// The two elements `parts`, which stay what they are from view to view and
/// so need no keys, arranged by `layout`.
#[track_caller]
pub(super) fn two<C>(layout: impl Layout + 'static, parts: [Element<C>; 2]) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(CustomKind::of(layout))), parts.into(), false)
}

struct CustomKind {
    layout: Rc<dyn Layout>,
    /// Which type it is, for one that holds no value: two of it are alike.
    bare: Option<TypeId>,
}

impl CustomKind {
    fn of<L: Layout + 'static>(layout: L) -> CustomKind {
        let bare = (size_of::<L>() == 0).then(TypeId::of::<L>);
        CustomKind { layout: Rc::new(layout), bare }
    }
}

impl ElementKind for CustomKind {
    fn name(&self) -> &'static str {
        "layout"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(CustomWidget { layout: Rc::clone(&self.layout), bare: self.bare })
    }
}

struct CustomWidget {
    layout: Rc<dyn Layout>,
    bare: Option<TypeId>,
}

impl ChildSource for LayoutCx<'_> {
    fn len(&self) -> usize {
        LayoutCx::len(self)
    }

    fn measure(&mut self, index: usize, room: Constraints) -> Size {
        LayoutCx::measure(self, index, room)
    }

    fn place(&mut self, index: usize, origin: Point, size: Size) {
        LayoutCx::place(self, index, origin, size);
    }

    fn data(&self, index: usize) -> Option<&dyn Any> {
        LayoutCx::data(self, index)
    }

    fn space(&self, space: Space) -> f64 {
        LayoutCx::space(self, space)
    }
}

impl AnyWidget for CustomWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<CustomKind>() {
            // A layout is a plain value with no way to compare it, so a new
            // view's layout is laid out again, unless it holds no value at all;
            // its children that did not change keep their sizes.
            if self.bare.is_none() || self.bare != kind.bare {
                cx.relayout();
            }
            self.layout = Rc::clone(&kind.layout);
            self.bare = kind.bare;
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if !self.layout.mirrors() {
            cx.keep_places();
        }
        let asked = self.layout.size(room, &mut Children::new(cx));
        let size = room.fit(asked);
        if size != asked {
            log::debug(format_args!(
                "a layout's size {asked:?} is outside its room {room:?}; it is cut to the room"
            ));
        }
        self.layout.place(Rect::new(Point::new(0.0, 0.0), size), &mut Children::new(cx));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
