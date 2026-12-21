// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `.placeholder_while(loading)` and a collection's `.placeholder_rows(..)`:
//! what shows while content loads (section 12).
//!
//! `.placeholder_while` wraps the element, which keeps its place in its
//! parent (the wrapper takes the element's key, name and modifiers), so the
//! window keeps its shape and nothing jumps when the data arrive, and the
//! element's widgets keep their state across the change. While `loading`
//! the wrapper lays the element out, notes the place of each of its leaves
//! (as `window_tree::pass::settle` places them) and then leaves the element
//! unplaced, so its controls cannot be focused, hit or read: the window
//! tree's walks stop at an unplaced node, whatever the nodes inside it
//! last held. It draws a soft bar for each line of a text, as the text
//! was laid out in its own style, and a soft block for every other leaf,
//! in the theme's placeholder color; high contrast makes that color the
//! background's, so there each is outlined in the text color. The bars
//! pulse through `AnyWidget::loops`, and hold still at full strength while
//! the person reduces motion, since the pulse only decorates the wait
//! (section 17.5); nothing moves a loop until a widget can draw in a layer
//! of its own (docs/deferred.md). The screen reader finds one node,
//! "Loading", marked busy.
//!
//! `.placeholder_rows(loading, n)` of a list, grid list, table or tree is
//! the same for a collection with no items yet: its `.empty` content is
//! `n` rows of its row's height, never more than fill the view. It comes
//! after `.empty(..)`, which it replaces while `loading` is true.
//!
//! The real content shows at once when it loads: fading it in over the
//! placeholder needs element layers (docs/deferred.md).

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size, Vector};
use dukui_render::layer::Property;
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use crate::Text;
use crate::access::{self, Role, State};
use crate::element::{Element, ElementKind, Kind};
use crate::layout::Align;
use crate::reconcile::Retained;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, Loop, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::Direction;

/// How long a round of the pulse takes.
const PULSE: Duration = Duration::from_millis(1600);

/// How faint the pulse gets, as a share of the placeholder's opacity.
const FAINTEST: f64 = 0.5;

/// How tall a bar is, as a share of its line.
const BAR: f64 = 0.62;

/// How much of the last line of a text its bar covers.
const LAST_LINE: f64 = 0.7;

/// The most rows `placeholder_rows` shows, whatever the view's height.
const MOST_ROWS: usize = 64;

/// The most bars a text's placeholder draws, however many lines it has.
const MOST_LINES: usize = 64;

/// What the wrapper of `.placeholder_while(loading)` is.
pub(crate) fn kind(loading: bool) -> Kind {
    Kind::Widget(Rc::new(Placeholder { loading }))
}

#[derive(Clone, Debug, PartialEq)]
struct Placeholder {
    loading: bool,
}

impl ElementKind for Placeholder {
    fn name(&self) -> &'static str {
        "placeholder"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PlaceholderWidget {
            loading: self.loading,
            blocks: Vec::new(),
            direction: Direction::LeftToRight,
        })
    }
}

/// What a leaf of the element is drawn as.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// A text of this many lines.
    Lines(usize),
    /// Any other leaf.
    Block,
}

/// A leaf's place in the wrapper, as the window will not place it, and
/// the direction it reads in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Leaf {
    place: Rect,
    shape: Shape,
    direction: Direction,
}

struct PlaceholderWidget {
    loading: bool,
    blocks: Vec<Leaf>,
    direction: Direction,
}

impl AnyWidget for PlaceholderWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Placeholder>() else { return };
        if next.loading != self.loading {
            self.loading = next.loading;
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.blocks.clear();
        self.direction = cx.inherited.direction;
        if cx.len() == 0 {
            return room.fit(Size::new(0.0, 0.0));
        }
        let size = cx.measure(0, room);
        cx.place(0, Point::new(0.0, 0.0), size);
        if self.loading {
            let outer = Rect::new(Point::new(0.0, 0.0), size);
            leaves(&cx.children[0], outer, self.direction, &mut self.blocks);
            // Unplaced, the element's subtree is out of the focus order,
            // hit-testing and the reader's tree.
            cx.children[0].laid.placed = false;
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if !self.loading {
            cx.paint_children(painter);
            return;
        }
        let bounds = cx.bounds();
        let radius = cx.token_size("corner.field");
        // `leaves` already placed each leaf as the window would, mirrored
        // where its parent mirrors, so a leaf only moves with the wrapper.
        let at = |rect: Rect| {
            Rect::new(bounds.origin + Vector::new(rect.origin.x, rect.origin.y), rect.size)
        };
        for leaf in &self.blocks {
            match leaf.shape {
                Shape::Block => soft(cx, painter, at(leaf.place), radius),
                Shape::Lines(count) => {
                    for line in bars(leaf.place, count, leaf.direction) {
                        soft(cx, painter, at(line), radius);
                    }
                }
            }
        }
    }

    fn loops(&self, bounds: Rect) -> Vec<Loop> {
        if !self.loading {
            return Vec::new();
        }
        vec![Loop {
            part: bounds,
            property: Property::Opacity,
            from: 1.0,
            to: FAINTEST,
            period: PULSE,
            while_reduced: false,
        }]
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        if self.loading {
            node.set_role(Role::Group);
            node.set_name(loading_words());
            node.set_state(State::Busy);
        }
    }
}

fn loading_words() -> Text {
    Text::message("dukui-loading")
}

/// Draws one soft bar or block at `rect`. High contrast gives the
/// placeholder color the background's, so there the shape is outlined in
/// the text color, as a key cap is.
fn soft(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, radius: f64) {
    painter.fill(&RoundedRect::new(rect, radius), cx.color_named("placeholder"));
    if cx.high_contrast() {
        painter.stroke(
            &RoundedRect::new(rect.inset(0.5), radius),
            cx.color(Token::Text),
            &StrokeStyle::new(1.0),
        );
    }
}

/// The bars of a text of `count` lines in `place`, which reads in
/// `direction`: each line's bar is `BAR` of its line high, the last one
/// shorter, all from the start edge.
fn bars(place: Rect, count: usize, direction: Direction) -> Vec<Rect> {
    let count = count.max(1);
    let line = place.height() / count as f64;
    (0..count)
        .map(|index| {
            let width = if index + 1 == count && count > 1 {
                (place.width() * LAST_LINE).round()
            } else {
                place.width()
            };
            let height = (line * BAR).round().max(1.0);
            let top = place.top() + line * index as f64 + ((line - height) / 2.0).round();
            let left = match direction {
                Direction::LeftToRight => place.left(),
                Direction::RightToLeft => place.right() - width,
            };
            Rect::new(Point::new(left, top), Size::new(width, height))
        })
        .collect()
}

/// Notes the leaves of `node`, which sits in `outer` (from the wrapper's
/// top left, in the wrapper's content), as the window will not settle them.
/// This follows `window_tree::pass::settle`'s placing of each child.
fn leaves(node: &Retained, outer: Rect, around: Direction, out: &mut Vec<Leaf>) {
    let padding = node.laid.padding;
    let area = Rect::new(
        outer.origin + Vector::new(padding, padding),
        Size::new(
            (outer.width() - 2.0 * padding).max(0.0),
            (outer.height() - 2.0 * padding).max(0.0),
        ),
    );
    let content = node.laid.content;
    let align = node.modifiers.align_self.unwrap_or(Align::Start);
    let along = align.offset(area.width(), content.width);
    let x = match around {
        Direction::LeftToRight => area.left() + along,
        Direction::RightToLeft => area.right() - along - content.width,
    };
    let y = area.top() + align.offset(area.height(), content.height);
    let origin = Point::new(x, y);
    let placed: Vec<&Retained> = node.children.iter().filter(|child| child.laid.placed).collect();
    if placed.is_empty() {
        if let Some(shape) = shape_of(node) {
            out.push(Leaf { place: outer, shape, direction: around });
        }
        return;
    }
    for child in placed {
        let mut relative = child.laid.relative;
        if node.laid.mirrors {
            relative.origin.x = content.width - relative.origin.x - relative.width();
        }
        let window =
            Rect::new(origin + Vector::new(relative.origin.x, relative.origin.y), relative.size);
        leaves(child, window, node.laid.direction, out);
    }
}

/// How a leaf of kind `node.name` is drawn: none for what draws nothing a
/// person sees (a spacer, a gap). A text has a bar for each line it was
/// laid out in, in its own style and size.
fn shape_of(node: &Retained) -> Option<Shape> {
    match node.name {
        "spacer" | "empty" => None,
        "text" => {
            let lines = node
                .state
                .as_deref()
                .and_then(super::text::laid)
                .map_or(1, |laid| laid.lines().len());
            Some(Shape::Lines(lines.clamp(1, MOST_LINES)))
        }
        _ => Some(Shape::Block),
    }
}

/// `rows` rows of placeholder for a collection with no items yet.
pub(crate) fn rows<C>(rows: usize) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(Rows { rows: rows.min(MOST_ROWS) })), Vec::new(), false)
}

#[derive(Clone, Debug, PartialEq)]
struct Rows {
    rows: usize,
}

impl ElementKind for Rows {
    fn name(&self) -> &'static str {
        "placeholder_rows"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RowsWidget { kind: self.clone(), shown: self.rows })
    }
}

struct RowsWidget {
    kind: Rows,
    /// How many rows fit the room the last layout had.
    shown: usize,
}

/// How wide a rows' placeholder is when its parent does not say.
const ROWS_WIDTH: f64 = 240.0;

impl RowsWidget {
    fn row_height(cx: &LayoutCx<'_>) -> f64 {
        cx.token_size("control-size.height")
    }
}

impl AnyWidget for RowsWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Rows>() else { return };
        if next != &self.kind {
            self.kind = next.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let row = Self::row_height(cx).max(1.0);
        let fit = if room.max.height.is_finite() {
            (room.max.height / row).floor() as usize
        } else {
            usize::MAX
        };
        self.shown = self.kind.rows.min(fit);
        let width = if room.max.width.is_finite() { room.max.width } else { ROWS_WIDTH };
        room.fit(Size::new(width, row * self.shown as f64))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        if self.shown == 0 {
            return;
        }
        let row = bounds.height() / self.shown as f64;
        let radius = cx.token_size("corner.field");
        for index in 0..self.shown {
            let top = bounds.top() + row * index as f64;
            let height = (row * BAR * 0.6).round().max(1.0);
            let inset = ((row - height) / 2.0).round();
            let width = (bounds.width() * if index % 2 == 0 { 0.8 } else { 0.6 }).round();
            let left = match cx.direction() {
                Direction::LeftToRight => bounds.left() + 8.0,
                Direction::RightToLeft => bounds.right() - 8.0 - width,
            };
            let bar = Rect::new(Point::new(left, top + inset), Size::new(width - 8.0, height));
            soft(cx, painter, bar, radius);
        }
    }

    fn loops(&self, bounds: Rect) -> Vec<Loop> {
        vec![Loop {
            part: bounds,
            property: Property::Opacity,
            from: 1.0,
            to: FAINTEST,
            period: PULSE,
            while_reduced: false,
        }]
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(loading_words());
        node.set_state(State::Busy);
    }
}
