// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The grounds of the window's parts: the panes beside the picture and the
//! dark stage it is on, each with a line where it ends, the frame around a
//! picture there is something to say of, and the box around what is noted.

use dukui::access::Node;
use dukui::layout::Edge;
use dukui::prelude::*;
use dukui::render::StrokeStyle;
use dukui::widget::{
    AccessCx, BuildCx, Direction, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};

/// The width of a line in points.
const LINE: f64 = 1.0;
/// The width of a frame in points.
const FRAME: f64 = 2.0;
/// How round the corners of a box are, in points.
const ROUND: f64 = 4.0;

/// A part of the window on a ground of its own.
pub struct Ground<C> {
    /// Its color, if it is not the one of what it is on.
    token: Option<Token>,
    /// The side it has a line on, if it has one.
    line: Option<Edge>,
    /// The color of the frame over it, if it has one.
    frame: Option<Token>,
    /// Its corners are round, and its frame is a line.
    is_box: bool,
    /// Is told how large it is, and the screen's pixels to a point of it.
    sized: Option<fn(f64, f64, f64) -> C>,
}

impl<C> Clone for Ground<C> {
    fn clone(&self) -> Self {
        Ground { ..*self }
    }
}

impl<C: Commands> Ground<C> {
    fn below<V: Uses<C>>(self, content: impl IntoElement<V>) -> Element<V> {
        GroundWidget::<C>::element_with(self, [content.into_element()])
    }
}

/// `content` on a ground of the color `token`, with a line on its side
/// `line`.
pub fn ground<C: Commands>(
    token: Token,
    line: Option<Edge>,
    content: impl IntoElement<C>,
) -> Element<C> {
    Ground::<C> { token: Some(token), line, frame: None, is_box: false, sized: None }.below(content)
}

/// The same with no line, which tells its size.
pub fn measured<C: Commands>(
    token: Token,
    sized: fn(f64, f64, f64) -> C,
    content: impl IntoElement<C>,
) -> Element<C> {
    Ground { token: Some(token), line: None, frame: None, is_box: false, sized: Some(sized) }
        .below(content)
}

/// `content` with a line below it.
pub fn lined<C: Commands>(content: impl IntoElement<C>) -> Element<C> {
    Ground::<C> { token: None, line: Some(Edge::Bottom), frame: None, is_box: false, sized: None }
        .below(content)
}

/// `content` in a frame of the color `token`.
pub fn framed<C: Commands>(token: Token, content: impl IntoElement<C>) -> Element<C> {
    Ground::<C> { token: None, line: None, frame: Some(token), is_box: false, sized: None }
        .below(content)
}

/// `content` in a box of the color `token`, with a line of the color `around`
/// around it: something to be noted.
pub fn boxed<C: Commands>(token: Token, around: Token, content: impl IntoElement<C>) -> Element<C> {
    let (token, frame) = (Some(token), Some(around));
    Ground::<C> { token, line: None, frame, is_box: true, sized: None }.below(content)
}

struct GroundWidget<C>(Ground<C>);

impl<C: Commands> Widget<C> for GroundWidget<C> {
    type Element = Ground<C>;

    fn build(element: &Ground<C>, _cx: &mut BuildCx<'_>) -> Self {
        GroundWidget(element.clone())
    }

    fn update(&mut self, element: &Ground<C>, cx: &mut UpdateCx<'_>) {
        let looks = |ground: &Ground<C>| (ground.token, ground.line, ground.frame, ground.is_box);
        if looks(&self.0) != looks(element) {
            cx.repaint();
        }
        self.0 = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        if let Some(token) = self.0.token {
            let round = if self.0.is_box { ROUND } else { 0.0 };
            painter.fill(&RoundedRect::new(bounds, round), cx.color(token));
        }
        cx.paint_child(0, painter);
        if let Some(line) = self.0.line {
            let line = along(line, bounds, cx.direction());
            painter.fill(&line, cx.color(Token::Border));
        }
        if let Some(token) = self.0.frame {
            let (width, round) = if self.0.is_box { (LINE, ROUND) } else { (FRAME, 0.0) };
            let line = RoundedRect::new(bounds.inset(width / 2.0), round);
            painter.stroke(&line, cx.color(token), &StrokeStyle::new(width));
        }
    }

    fn sized(&self, size: Size, scale: f64) -> Option<C> {
        self.0.sized.map(|make| make(size.width, size.height, scale))
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// The line at the side `edge` of `bounds`, where lines run as `direction`
/// says.
fn along(edge: Edge, bounds: Rect, direction: Direction) -> Rect {
    let begins = bounds.origin;
    let (across, down) = (Size::new(bounds.width(), LINE), Size::new(LINE, bounds.height()));
    let is_left = (edge == Edge::Start) == (direction == Direction::LeftToRight);
    match edge {
        Edge::Top => Rect::new(begins, across),
        Edge::Bottom => Rect::new(Point::new(begins.x, bounds.bottom() - LINE), across),
        Edge::Start | Edge::End if is_left => Rect::new(begins, down),
        Edge::Start | Edge::End => Rect::new(Point::new(bounds.right() - LINE, begins.y), down),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_at_the_end_of_a_pane_is_at_its_left_where_lines_run_to_the_left() {
        let bounds = Rect::new(Point::new(10.0, 20.0), Size::new(200.0, 100.0));
        let ends = |direction| along(Edge::End, bounds, direction).left();
        assert_eq!(ends(Direction::LeftToRight), 209.0);
        assert_eq!(ends(Direction::RightToLeft), 10.0);
        assert_eq!(along(Edge::Bottom, bounds, Direction::RightToLeft).top(), 119.0);
    }
}
