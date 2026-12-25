// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands around the list of one of the columns: it says when a
//! person turns to it, and takes the arrow keys to both sides, which lists
//! that are read downward leave.

use dukui::access::Node;
use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, KeyCode, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerPhase, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement};

/// What a column says, built with [`column`].
#[derive(Clone, Debug, PartialEq)]
pub struct Column<C> {
    turned: Option<C>,
    across: [C; 2],
}

/// `list` as a column. It sends `turned` for a press anywhere in it and
/// before what a key does there, and one of `across` for the arrow key
/// toward the column before it or toward the one behind it.
pub fn column<C: Commands>(
    list: impl IntoElement<C>,
    turned: Option<C>,
    across: [C; 2],
) -> Element<C> {
    <Around<C> as Widget<C>>::element_with(Column { turned, across }, [list.into_element()])
}

struct Around<C>(Column<C>);

impl<C: Commands> Around<C> {
    fn turn(&self, cx: &mut EventCx<'_, C>) {
        if let Some(turned) = &self.0.turned {
            cx.send(turned.clone());
        }
    }
}

/// Whether `key` goes across the columns, and then whether onward.
fn across(key: &KeyEvent, direction: Direction) -> Option<bool> {
    let held = key.modifiers();
    let forward = direction == Direction::LeftToRight;
    match key.code() {
        _ if held.control || held.shift || held.alt || held.logo => None,
        KeyCode::ArrowLeft => Some(!forward),
        KeyCode::ArrowRight => Some(forward),
        _ => None,
    }
}

/// Whether `key` does nothing by itself, or takes the keyboard elsewhere.
fn passes_by(key: &KeyEvent) -> bool {
    use KeyCode::*;
    matches!(
        key.code(),
        Tab | CapsLock
            | ShiftLeft
            | ShiftRight
            | ControlLeft
            | ControlRight
            | AltLeft
            | AltRight
            | MetaLeft
            | MetaRight
    )
}

impl<C: Commands> Widget<C> for Around<C> {
    type Element = Column<C>;

    fn build(element: &Column<C>, _cx: &mut BuildCx<'_>) -> Self {
        Around(element.clone())
    }

    fn update(&mut self, element: &Column<C>, _cx: &mut UpdateCx<'_>) {
        self.0.clone_from(element);
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
    }

    // The list takes the presses on its rows.
    fn overhears(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) if pointer.phase() == PointerPhase::Down => self.turn(cx),
            Event::Key(key) if key.phase() != KeyPhase::Up => {
                if let Some(onward) = across(key, cx.direction()) {
                    cx.send(self.0.across[usize::from(onward)].clone());
                    return Handled::Yes;
                }
                // What the window does for the key it does here.
                if !passes_by(key) {
                    self.turn(cx);
                }
            }
            _ => {}
        }
        Handled::No
    }

    // The browser around it says which column it is.
    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
