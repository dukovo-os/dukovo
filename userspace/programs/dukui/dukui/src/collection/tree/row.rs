// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tree's row: the app's row moved in by its level, with an arrow at
//! its start when the item is not a leaf, and the busy or empty row under
//! an expanded item that has no children to show.

use std::any::Any;
use std::rc::Rc;

use dukui_render::geometry::{Path, Point, Size};
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_tokens::Token;

use crate::element::{Element, ElementKind, IntoElement, Kind};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::{Text, access, progress, text};

use super::flatten::{Branch, Contents, Node};

/// How far each level moves a row in: the indent of a dependent option.
pub(super) const INDENT: f64 = 18.0;

/// How wide the arrow's place is, which the row's content follows.
pub(super) const ARROW: f64 = 16.0;

/// How far the arrow reaches from the center of its place.
const REACH: f64 = 4.0;

/// How far from the start edge a row's content begins, at `level`.
fn lead(level: usize) -> f64 {
    level.saturating_sub(1) as f64 * INDENT + ARROW
}

/// How far from the start edge the arrow's place begins, at `level`.
pub(super) fn arrow_start(level: usize) -> f64 {
    level.saturating_sub(1) as f64 * INDENT
}

/// The row of `node`, with `content`, the row the app described, as its
/// first child, and a busy or an empty row as its second under an
/// expanded item with nothing else to show, which says what `empty` does
/// or "Empty".
pub(super) fn tree_row<K, C: 'static>(
    node: &Node<K>,
    branch: Option<Branch>,
    content: Element<C>,
    empty: impl FnOnce() -> Option<Text>,
) -> Element<C> {
    let under = branch.filter(|branch| branch.expanded).and_then(|branch| match branch.contents {
        Contents::Loading => {
            Some(progress::ring().accessible_name(Text::message("dukui-tree-loading")))
        }
        Contents::Nothing => {
            let words = empty().unwrap_or_else(|| Text::message("dukui-tree-empty"));
            Some(text(words).caption().into_element())
        }
        Contents::Children => None,
    });
    let kind = TreeRow { level: node.level, expanded: branch.map(|branch| branch.expanded) };
    let children = std::iter::once(content).chain(under).collect();
    Element::new(Kind::Widget(Rc::new(kind)), children, false)
}

/// What a tree's row shows around the app's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TreeRow {
    level: usize,
    /// Whether an arrow shows, and which way it points.
    expanded: Option<bool>,
}

impl ElementKind for TreeRow {
    fn name(&self) -> &'static str {
        "tree_row"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(*self)
    }
}

impl AnyWidget for TreeRow {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(next) = element.downcast_ref::<TreeRow>()
            && *next != *self
        {
            *self = *next;
            cx.relayout();
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if cx.len() == 0 {
            return room.min;
        }
        let beside = lead(self.level);
        let content = cx.measure(0, narrowed(room, beside));
        cx.place(0, Point::new(beside, 0.0), content);
        let mut size = Size::new(beside + content.width, content.height);
        if cx.len() > 1 {
            // The row under the item lines up with the item's children.
            let under = lead(self.level + 1);
            let below = cx.measure(1, narrowed(room, under));
            cx.place(1, Point::new(under, content.height), below);
            size = Size::new(size.width.max(under + below.width), content.height + below.height);
        }
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if let Some(expanded) = self.expanded
            && let Some(content) = cx.child_place(0)
        {
            let bounds = cx.bounds();
            let center = ARROW / 2.0 + arrow_start(self.level);
            let x = match cx.direction() {
                Direction::LeftToRight => bounds.left() + center,
                Direction::RightToLeft => bounds.right() - center,
            };
            let y = content.top() + content.height() / 2.0;
            paint_arrow(cx, painter, Point::new(x, y), expanded);
        }
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

/// Draws the arrow of an item or a section around `center`: down where it
/// is `expanded`, and else toward the end of a line.
pub(in crate::collection) fn paint_arrow(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    center: Point,
    expanded: bool,
) {
    let (x, y) = (center.x, center.y);
    let mut arrow = Path::new();
    if expanded {
        arrow.move_to(Point::new(x - REACH, y - REACH / 2.0));
        arrow.line_to(Point::new(x, y + REACH / 2.0));
        arrow.line_to(Point::new(x + REACH, y - REACH / 2.0));
    } else {
        let onward = match cx.direction() {
            Direction::LeftToRight => REACH / 2.0,
            Direction::RightToLeft => -REACH / 2.0,
        };
        arrow.move_to(Point::new(x - onward, y - REACH));
        arrow.line_to(Point::new(x + onward, y));
        arrow.line_to(Point::new(x - onward, y + REACH));
    }
    let style = StrokeStyle::new(1.5).cap(Cap::Round).join(Join::Round);
    painter.stroke(&arrow, cx.ink(Token::Muted), &style);
}

/// `room` less `lead` of width at its start.
pub(in crate::collection) fn narrowed(room: Constraints, lead: f64) -> Constraints {
    Constraints {
        min: Size::new((room.min.width - lead).max(0.0), 0.0),
        max: Size::new((room.max.width - lead).max(0.0), f64::INFINITY),
    }
}
