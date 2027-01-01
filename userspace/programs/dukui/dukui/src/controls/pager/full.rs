// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `full_view(content, close)`: a picture, or a pager of them, as large as
//! what it lies over, until the person closes it.
//!
//! It hides what stands before it in its parent, and nothing in that is in
//! reach of the keyboard or the screen reader meanwhile
//! (`AnyWidget::covers`). The focus goes into the content as it comes, so
//! the arrow keys turn its pages and move its picture at once. The button of
//! the command that closes it is in the corner, and Escape sends the same.
//! When Escape does something else, see that the view it is in lies over the
//! whole window: a menu, a sheet and a field take Escape before it.

#[cfg(all(test, feature = "testing"))]
mod tests;

use std::any::Any;
use std::rc::Rc;

use dukui_tokens::Token;

use crate::access::{self, Role};
use crate::command::{Commands, Uses};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::layout::{Point, Size, Space};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// The children: what it shows, and the button that closes it. The keyboard
/// comes to the content first.
const CONTENT: usize = 0;
const CLOSE: usize = 1;

/// Something shown as large as the window, as [`full_view`] makes it.
pub struct FullView<C> {
    content: Element<C>,
    /// The button of the command that closes it.
    close: Element<C>,
    name: Option<Text>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows `content` as large as the room it is in and hides what is before it
/// in its parent, usually the whole of the window's view. The button of
/// `close`, in the corner, and Escape send that command, whose `run` leaves
/// the full view out of the next view.
///
/// ```
/// # use dukui::prelude::*;
/// # fn view<C: Commands>(page: Element<C>, pictures: Element<C>, open: bool, close: C) -> Element<C> {
/// let large = open.then(|| full_view(pictures, close).describe(Text::verbatim("Pictures")));
/// stack![page, large]
/// # }
/// ```
#[track_caller]
pub fn full_view<C, G>(content: impl IntoElement<C>, close: G) -> FullView<C>
where
    C: Uses<G> + 'static,
    G: Commands,
{
    FullView {
        content: content.into_element().on_escape(close.clone()),
        close: super::super::button::button(close).into_element(),
        name: None,
        made: MadeAt::here(),
    }
}

impl<C> FullView<C> {
    /// Reads as `name` to the screen reader, such as "Pictures of Pigment".
    #[must_use]
    pub fn describe(mut self, name: impl Into<Text>) -> FullView<C> {
        self.name = Some(name.into());
        self
    }
}

impl<C> IntoElement<C> for FullView<C> {
    fn into_element(self) -> Element<C> {
        let kind = FullKind { name: self.name };
        Element::new(Kind::Widget(Rc::new(kind)), vec![self.content, self.close], false)
            .made(self.made)
    }
}

#[derive(Clone)]
struct FullKind {
    name: Option<Text>,
}

impl ElementKind for FullKind {
    fn name(&self) -> &'static str {
        "full_view"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(self.clone())
    }
}

impl AnyWidget for FullKind {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<FullKind>() else { return };
        if kind.name != self.name {
            self.name.clone_from(&kind.name);
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let all = |max: f64, min: f64| if max.is_finite() { max } else { min };
        let all =
            Size::new(all(room.max.width, room.min.width), all(room.max.height, room.min.height));
        let margin = cx.space(Space::Margin);
        let close = cx.measure(CLOSE, Constraints::loose(all));
        let at_end = all.width - margin - close.width;
        cx.place(CLOSE, Point::new(at_end.max(0.0), margin), close);
        // The button has a line of its own, as one over the picture would
        // hide a corner of it.
        let top = 2.0 * margin + close.height;
        let content = Size::new(all.width, (all.height - top - margin).max(0.0));
        let size = cx.measure(CONTENT, Constraints::tight(content));
        cx.place(CONTENT, Point::new(0.0, top), size);
        all
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        painter.fill(&cx.bounds(), cx.color(Token::Page));
        cx.paint_children(painter);
    }

    fn covers(&self) -> bool {
        true
    }

    /// A press beside the content is not one on what the view hides.
    fn event(&mut self, _cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if event.position().is_some() { Handled::Yes } else { Handled::No }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let Some(name) = &self.name else { return };
        node.set_role(Role::Group);
        node.set_name(name.clone());
    }
}
