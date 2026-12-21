// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Section 22.3's rating widget, as an app's file holds it: the element
//! half (`rating`), which keeps `value_command(value, make)`, and the
//! widget half, which compares each new element with its state, draws
//! five stars from the theme's tokens in the way the text reads, and turns
//! the arrow keys, a press and the screen reader's actions into the
//! command with the new value in its value field.
//!
//! DukUI's own golden images of it (`controls/display_golden.rs`) take
//! this same file.

use dukui::access::{Action, Node, Role};
use dukui::layout::{Path, Point, Rect, Size};
use dukui::render::{Join, Painter, StrokeStyle};
use dukui::style::Token;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, LayoutCx, PaintCx,
    PointerButton, PointerPhase, UpdateCx, Widget, value_command,
};
use dukui::{Element, IntoElement, SetsValue, Uses};

/// How many stars a rating has.
const STARS: u8 = 5;

/// The least height of a control a finger can hit, in logical pixels,
/// which the screen reader's check asks of every control.
const TARGET: f64 = 24.0;

/// A row of stars for a rating: the element half.
pub struct Rating<C> {
    value: u8,
    command: C,
}

/// A rating showing `value` stars, which sends the command `make` gives
/// for a new value.
pub fn rating<C: SetsValue<u8>>(value: u8, make: impl Fn(u8) -> C) -> Rating<C> {
    // By the rule of section 10.1: `make` is called now, with the value
    // shown, and its command is kept; a debug build calls it with another
    // value and checks that the two differ only in the value field.
    let value = value.min(STARS);
    Rating { value, command: value_command(value, make) }
}

impl<V: Uses<C>, C: SetsValue<u8>> IntoElement<V> for Rating<C> {
    fn into_element(self) -> Element<V> {
        RatingWidget::element(self)
    }
}

/// The widget half.
pub struct RatingWidget<C> {
    value: u8,
    command: C,
    /// A star's side, from the icon size of the controls around it.
    star: f64,
    /// How wide its layout made it, which is wider than its stars where
    /// its parent stretches it.
    width: f64,
}

impl<C> RatingWidget<C> {
    /// The star under `x`, from the widget's left edge, counted from 1:
    /// the first star is at the right edge where text reads from the right,
    /// as `paint` draws them from the start edge.
    fn star_at(&self, x: f64, direction: Direction) -> u8 {
        let along = match direction {
            Direction::LeftToRight => x,
            Direction::RightToLeft => self.width - x,
        };
        // Within 1 and STARS by the clamp, so the cast keeps the value.
        (along / self.star).floor().clamp(0.0, f64::from(STARS - 1)) as u8 + 1
    }
}

impl<C: SetsValue<u8>> Widget<C> for RatingWidget<C> {
    type Element = Rating<C>;

    fn build(element: &Rating<C>, _cx: &mut BuildCx<'_>) -> Self {
        RatingWidget {
            value: element.value,
            command: element.command.clone(),
            star: 16.0,
            width: 16.0 * f64::from(STARS),
        }
    }

    fn update(&mut self, element: &Rating<C>, cx: &mut UpdateCx<'_>) {
        if self.command != element.command {
            // A recycled place acts on its new item.
            self.command = element.command.clone();
            cx.accessibility_changed();
        }
        if self.value != element.value {
            self.value = element.value;
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.star = cx.icon_size();
        let size = room.fit(Size::new(f64::from(STARS) * self.star, self.star.max(TARGET)));
        self.width = size.width;
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        for index in 0..STARS {
            let along = f64::from(index) * self.star;
            let left = match cx.direction() {
                Direction::LeftToRight => bounds.left() + along,
                Direction::RightToLeft => bounds.right() - along - self.star,
            };
            let top = bounds.top() + (bounds.height() - self.star) / 2.0;
            let cell = Rect::new(Point::new(left, top), Size::new(self.star, self.star));
            if index < self.value {
                painter.fill(&star(cell), cx.color(Token::Accent));
            } else {
                let line = StrokeStyle::new(1.0).join(Join::Round);
                painter.stroke(&star(cell), cx.color(Token::Muted), &line);
            }
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        let new = match event {
            Event::Key(key) if key.is_forward(cx.direction()) => {
                self.value.saturating_add(1).min(STARS)
            }
            Event::Key(key) if key.is_backward(cx.direction()) => self.value.saturating_sub(1),
            Event::Pointer(pointer)
                if pointer.phase() == PointerPhase::Down
                    && pointer.button().is_none_or(|button| button == PointerButton::Primary) =>
            {
                self.star_at(pointer.position().x, cx.direction())
            }
            // From the screen reader.
            Event::Action(Action::Increment) => self.value.saturating_add(1).min(STARS),
            Event::Action(Action::Decrement) => self.value.saturating_sub(1),
            _ => return Handled::No,
        };
        if new != self.value {
            cx.send(self.command.clone().with_value(new));
        }
        Handled::Yes
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Slider);
        node.set_name(cx.label(&self.command));
        node.set_value(f64::from(self.value), 0.0..=f64::from(STARS));
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        if let Some(keys) = cx.shortcut(&self.command) {
            node.set_shortcut(keys);
        }
    }
}

/// A five-pointed star in the middle of `cell`.
fn star(cell: Rect) -> Path {
    let center = cell.center();
    let (outer, inner) = (cell.width() / 2.0 - 1.0, cell.width() / 4.2);
    let mut path = Path::new();
    for point in 0..10 {
        let radius = if point % 2 == 0 { outer } else { inner };
        let angle = std::f64::consts::PI * (f64::from(point) / 5.0) - std::f64::consts::FRAC_PI_2;
        let at = Point::new(center.x + radius * angle.cos(), center.y + radius * angle.sin());
        if point == 0 {
            path.move_to(at);
        } else {
            path.line_to(at);
        }
    }
    path.close();
    path
}
