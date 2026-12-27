// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One icon on the desktop: its picture over its name, on the plate of one
//! that is chosen, and what the screen reader and the keyboard find there.

use dukui::access::{Action, Node, Role, State};
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Gradient, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, KeyEvent, LayoutCx, PaintCx,
    PointerButton, PointerPhase, UpdateCx, Widget,
};
use dukui::{Element, IntoElement, Text};

use super::DesktopCommand;
use super::surface::{key_of, sends, typed};
use crate::desktop_icons::Id;
use crate::desktop_icons::grid::{ABOVE, LINE};
use crate::panels::views::parts::ember;

/// The corners of a plate.
const CORNER: f64 = 4.0;

/// The room under a name and at its sides, within its plate.
const UNDER: f64 = 5.0;
const BESIDE: f64 = 2.0;

/// How much of an icon that is faint shows.
const FAINT: f32 = 0.5;

/// How far the shade behind a name reaches past its letters.
const SHADE: f64 = 4.0;

/// What a cell shows.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cell {
    /// What it is.
    pub id: Id,
    /// What the screen reader calls it.
    pub name: Text,
    /// How large its picture is.
    pub icon: f64,
    pub chosen: bool,
    /// Whether the person works in a window: what is chosen here then shows
    /// fainter, as a choice in a list that has not the keyboard.
    pub resting: bool,
    /// Whether what is behind its name is too bright for white letters.
    pub shaded: bool,
    /// Whether it is drawn fainter, as a file that was cut or is hidden.
    pub faint: bool,
    /// Its place among the icons, from 1, and how many there are.
    pub position: (usize, usize),
}

/// `cell` with its `picture` and its `name`.
pub(super) fn cell(
    cell: Cell,
    picture: Element<DesktopCommand>,
    name: Element<DesktopCommand>,
) -> Element<DesktopCommand> {
    <Shown as Widget<DesktopCommand>>::element_with(cell, [picture, name]).own_focus_ring()
}

/// The widget half.
struct Shown {
    cell: Cell,
    size: Size,
    /// Where the name lies.
    name: Rect,
    hovered: bool,
}

impl Shown {
    /// The plate reaches from the top to just under the name.
    fn plate(&self) -> Rect {
        let bottom = (self.name.bottom() + UNDER).min(self.size.height);
        Rect::new(Point::new(0.0, 0.0), Size::new(self.size.width, bottom))
    }

    fn plate_paint(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, plate: Rect) {
        let lit = self.cell.chosen && !self.cell.resting;
        let strength = match (self.cell.chosen, self.hovered) {
            (true, _) => {
                if lit {
                    1.0
                } else {
                    0.6
                }
            }
            (false, true) => 0.45,
            (false, false) => return,
        };
        let edge = RoundedRect::new(plate.inset(0.5), CORNER);
        if cx.scheme() == Scheme::HighContrast {
            let wide = if lit { 2.0 } else { 1.0 };
            painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(wide));
            return;
        }
        let light = |red, green, blue, share: f32| {
            Color::rgb8(red, green, blue).with_alpha(share * strength)
        };
        let from = Point::new(0.0, plate.top());
        let to = Point::new(0.0, plate.bottom());
        let stops = [(0.0, light(120, 180, 255, 0.34)), (1.0, light(80, 140, 230, 0.24))];
        painter.fill(&RoundedRect::new(plate, CORNER), Gradient::linear(from, to, stops));
        painter.stroke(&edge, light(160, 205, 255, 0.75), &StrokeStyle::new(1.0));
    }

    /// What lies behind the name: the theme's ground in high contrast, under
    /// the line of the plate, and else a soft dark shade on the plate where
    /// white reads badly.
    fn behind_name(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, name: Rect) {
        let around = RoundedRect::new(name.inset(-SHADE / 2.0), CORNER);
        if cx.scheme() == Scheme::HighContrast {
            painter.fill(&around, cx.color(Token::Background));
        } else if self.cell.shaded {
            let shade = Color::rgb8(2, 6, 14).with_alpha(0.68);
            painter.blur(SHADE, |painter| painter.fill(&around, shade));
        }
    }
}

impl Widget<DesktopCommand> for Shown {
    type Element = Cell;

    fn build(element: &Cell, _cx: &mut BuildCx<'_>) -> Self {
        let none = Size::new(0.0, 0.0);
        let name = Rect::new(Point::new(0.0, 0.0), none);
        Shown { cell: element.clone(), size: none, name, hovered: false }
    }

    fn update(&mut self, element: &Cell, cx: &mut UpdateCx<'_>) {
        if self.cell != *element {
            if self.cell.icon != element.icon {
                cx.relayout();
            }
            self.cell = element.clone();
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.size = room.fit(Size::new(room.max_width(), room.max_height()));
        let icon = Size::new(self.cell.icon, self.cell.icon);
        cx.layout_child(0, Constraints::tight(icon));
        let left = ((self.size.width - icon.width) / 2.0).floor();
        cx.place_child(0, Point::new(left, ABOVE));
        let most = Size::new(self.size.width - 2.0 * BESIDE, 2.0 * LINE);
        let name = cx.layout_child(1, Constraints::loose(most));
        let at = Point::new(((self.size.width - name.width) / 2.0).floor(), ABOVE + icon.height);
        cx.place_child(1, at);
        self.name = Rect::new(at, name);
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let corner = cx.bounds().origin;
        let here = |rect: Rect| Rect::new(corner + (rect.origin - Point::new(0.0, 0.0)), rect.size);
        let plate = here(self.plate());
        if cx.scheme() == Scheme::HighContrast {
            self.behind_name(cx, painter, here(self.name));
            self.plate_paint(cx, painter, plate);
        } else {
            self.plate_paint(cx, painter, plate);
            self.behind_name(cx, painter, here(self.name));
        }
        let shows = if self.cell.faint { FAINT } else { 1.0 };
        painter.opacity(shows, |painter| {
            cx.paint_child(0, painter);
            cx.paint_child(1, painter);
        });
        if cx.ringed() && cx.scheme() == Scheme::HighContrast {
            // The ember there is the edge of an icon that is chosen.
            cx.focus_ring(painter, &RoundedRect::new(plate, CORNER));
        } else if cx.ringed() {
            ember(cx, painter, plate, CORNER, (1.0, 0.0));
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn wants_first(&self, key: &KeyEvent) -> bool {
        // The direction does not decide whether a key is taken.
        key_of(key, false).is_some()
    }

    fn event(&mut self, cx: &mut EventCx<'_, DesktopCommand>, event: &Event) -> Handled {
        match event {
            Event::Key(key) => {
                let right_to_left = cx.direction() == dukui::widget::Direction::RightToLeft;
                let Some((taken, shift)) = key_of(key, right_to_left) else { return Handled::No };
                if sends(&taken, key.phase()) {
                    cx.send(DesktopCommand::Key(taken, shift));
                }
                Handled::Yes
            }
            Event::Text(text) => typed(cx, text),
            Event::Focus(true) => {
                cx.send(DesktopCommand::Focused(self.cell.id.clone()));
                Handled::No
            }
            Event::Action(Action::Default) => {
                cx.send(DesktopCommand::Open(self.cell.id.clone()));
                Handled::Yes
            }
            Event::Pointer(pointer) => {
                match pointer.phase() {
                    PointerPhase::Enter | PointerPhase::Leave => {
                        self.hovered = pointer.phase() == PointerPhase::Enter;
                        cx.repaint();
                    }
                    PointerPhase::Down if pointer.button() == Some(PointerButton::Secondary) => {
                        cx.send(DesktopCommand::MenuAt(Some(self.cell.id.clone())));
                    }
                    _ => {}
                }
                // The desktop's ground has the rest.
                Handled::No
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::ListItem);
        node.set_name(self.cell.name.clone());
        let (at, of) = self.cell.position;
        node.set_position(at, of);
        if self.cell.chosen {
            node.set_state(State::Selected);
        }
        node.add_action(Action::Default);
    }
}
