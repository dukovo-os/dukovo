// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pictures of the screens: a box with a picture of each where it
//! stands on the desktop, in scale. A press picks one and a drag moves it;
//! each picture takes the keyboard too, where the arrow keys choose the
//! screen before or after it and Alt with an arrow moves it. The box is a
//! list of them to a screen reader. Where a dragged one comes to stand is
//! the component's to say, which gives the box the places.
//!
//! The box takes the pointer, not the pictures: its corner stays while a
//! picture moves under the pointer. It is not mirrored for a language that
//! reads from the right, as the screens stand on the desk as they do.

use dukui::access::{Action, Node, Role, State};
use dukui::layout::{Children, Layout, Point, Rect, RoundedRect, Size, layout};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Gradient, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, KeyCode, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, TextLayout, UpdateCx, Widget,
};
use dukui::{Element, IntoElement, Text, TextStyle, Weight};

use super::ScreensCommand;
use crate::arrange::Side;

/// The size of the box.
pub(super) const BOX: Size = Size::new(470.0, 112.0);

/// One picture.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Card {
    /// The screen's name.
    pub(super) key: String,
    /// Where it stands in the box.
    pub(super) at: Rect,
    /// Its number.
    pub(super) number: usize,
    /// What its monitor is called, and how large it is.
    pub(super) words: Text,
    /// What the screen reader calls it.
    pub(super) said: Text,
    /// Where it stands, in words.
    pub(super) place: Text,
    pub(super) main: bool,
    pub(super) chosen: bool,
    pub(super) used: bool,
    /// Whether it can be moved.
    pub(super) movable: bool,
}

/// What a picture is focused by: its screen's name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct CardOf(pub(super) String);

impl Card {
    fn element(self) -> Element<ScreensCommand> {
        let key = self.key.clone();
        let id = CardOf(key.clone());
        <Picture as Widget<ScreensCommand>>::element(self).key(key).id(id)
    }
}

/// The widget half of a picture: the card with its words laid out.
pub(super) struct Picture {
    card: Card,
    laid: Option<Laid>,
}

/// A picture's words.
struct Laid {
    number: TextLayout,
    words: TextLayout,
    /// The width that the words were laid out in.
    room: f64,
    main: TextLayout,
}

impl Widget<ScreensCommand> for Picture {
    type Element = Card;

    fn build(element: &Card, _cx: &mut BuildCx<'_>) -> Self {
        Picture { card: element.clone(), laid: None }
    }

    fn update(&mut self, element: &Card, cx: &mut UpdateCx<'_>) {
        if self.card != *element {
            self.card.clone_from(element);
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(self.card.at.size);
        let large = TextStyle::body().size(20.0).weight(Weight::Semibold);
        let small = TextStyle::body().size(9.0);
        let words = cx.words(&self.card.words);
        let main = cx.words(&dukui::t!("screen-main-badge"));
        let across = (size.width - 8.0).max(1.0);
        self.laid = Some(Laid {
            number: cx.layout_text(&self.card.number.to_string(), &large, None),
            words: cx.layout_text(&words, &small, Some(across)),
            room: across,
            main: cx.layout_text(&main, &small, None),
        });
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let around = RoundedRect::new(bounds.inset(1.0), 3.0);
        let scheme = cx.scheme();
        let (mut ink, fill) = match (scheme, self.card.chosen) {
            (Scheme::HighContrast, _) => (cx.color(Token::Text), None),
            (Scheme::Dark, true) => {
                (Color::rgb8(255, 255, 255), Some(((44, 92, 156), (31, 68, 120))))
            }
            (Scheme::Dark, false) => {
                (Color::rgb8(236, 242, 250), Some(((30, 56, 96), (20, 40, 72))))
            }
            (_, true) => (Color::rgb8(255, 255, 255), Some(((60, 124, 200), (36, 90, 164)))),
            (_, false) => (cx.color(Token::Text), Some(((226, 236, 248), (200, 216, 236)))),
        };
        if let Some((top, under)) = fill {
            let (top, under) = (Color::rgb8(top.0, top.1, top.2), under);
            let under = Color::rgb8(under.0, under.1, under.2);
            let corner = Point::new(bounds.left(), bounds.bottom());
            painter
                .fill(&around, Gradient::linear(bounds.origin, corner, [(0.0, top), (1.0, under)]));
        }
        let (color, wide) = if self.card.chosen {
            (cx.color(Token::Focus), 2.0)
        } else {
            (cx.color(Token::Border), 1.0)
        };
        painter.stroke(&around, color, &StrokeStyle::new(wide));
        if !self.card.used {
            ink = ink.with_alpha(0.6);
        }

        let Some(Laid { number, words, room, main }) = &self.laid else { return };
        // The words are left out where the picture has no room for them.
        let both = number.height() + words.height() <= bounds.height() - 4.0;
        let high = number.height() + if both { words.height() } else { 0.0 };
        let top = bounds.top() + (bounds.height() - high) / 2.0;
        let middle = |width: f64| bounds.left() + (bounds.width() - width) / 2.0;
        cx.draw_text(painter, number, Point::new(middle(number.width()), top), ink);
        if both {
            // Lines that read from the right stand at the right of the room.
            let before = match cx.direction() {
                Direction::LeftToRight => 0.0,
                Direction::RightToLeft => room - words.width(),
            };
            let at = Point::new(middle(words.width()) - before, top + number.height());
            cx.draw_text(painter, words, at, ink);
        }
        if self.card.main {
            let size = Size::new(main.width() + 8.0, main.height() + 2.0);
            let at = Point::new(bounds.right() - size.width - 4.0, bounds.top() + 4.0);
            let badge = RoundedRect::new(Rect::new(at, size), 2.0);
            painter.fill(&badge, cx.color(Token::Accent));
            let at = Point::new(at.x + 4.0, at.y + 1.0);
            cx.draw_text(painter, main, at, cx.color(Token::OnAccent));
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, ScreensCommand>, event: &Event) -> Handled {
        let pick = ScreensCommand::Pick(self.card.key.clone());
        match event {
            Event::Key(key) if matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) => {
                let held = key.modifiers();
                if held.control || held.shift || held.logo {
                    return Handled::No;
                }
                let way = match key.code() {
                    KeyCode::ArrowLeft => Side::Left,
                    KeyCode::ArrowRight => Side::Right,
                    KeyCode::ArrowUp => Side::Above,
                    KeyCode::ArrowDown => Side::Below,
                    KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space if !held.alt => {
                        cx.send(pick);
                        return Handled::Yes;
                    }
                    _ => return Handled::No,
                };
                let its = self.card.key.clone();
                cx.send(if held.alt {
                    ScreensCommand::Toward(its, way)
                } else {
                    ScreensCommand::Step(its, matches!(way, Side::Right | Side::Below))
                });
            }
            Event::Focus(true) | Event::Action(Action::Default) => cx.send(pick),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::ListItem);
        node.set_name(self.card.said.clone());
        let place = self.card.place.clone();
        node.set_description(if self.card.movable {
            dukui::t!("screen-place-moves", place = place)
        } else {
            place
        });
        if self.card.chosen {
            node.set_state(State::Selected);
        }
        node.add_action(Action::Default);
    }
}

/// Each picture at its place in the box, which is not mirrored.
struct Stand(Vec<Rect>);

impl Layout for Stand {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        for (at, place) in self.0.iter().enumerate().take(children.len()) {
            children.measure(at, Constraints::tight(place.size));
        }
        room.fit(BOX)
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        for (at, place) in self.0.iter().enumerate().take(children.len()) {
            let corner = Point::new(bounds.left() + place.left(), bounds.top() + place.top());
            children.place(at, corner, place.size);
        }
    }

    fn mirrors(&self) -> bool {
        false
    }
}

/// The box with the pictures.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Board {
    /// The pictures, from the first screen's.
    pub(super) cards: Vec<Card>,
}

/// The widget half.
pub(super) struct Held {
    board: Board,
    /// Whether the pointer holds a picture.
    held: bool,
}

impl Board {
    /// The box as an element.
    pub(super) fn element(self) -> Element<ScreensCommand> {
        let at = Stand(self.cards.iter().map(|card| card.at).collect());
        let cards = layout(at, self.cards.iter().map(|card| card.clone().element()));
        <Held as Widget<ScreensCommand>>::element_with(self, [cards])
    }
}

impl Held {
    fn pointer(&mut self, cx: &mut EventCx<'_, ScreensCommand>, pointer: &PointerEvent) -> Handled {
        let at = pointer.position();
        match pointer.phase() {
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                // The one drawn last is on top.
                let hit = self.board.cards.iter().rev().find(|card| card.at.contains(at));
                let Some(card) = hit else { return Handled::No };
                self.held = true;
                cx.send(ScreensCommand::Grab(card.key.clone(), (at.x, at.y)));
            }
            PointerPhase::Move if self.held => cx.send(ScreensCommand::Drag((at.x, at.y))),
            PointerPhase::Up if std::mem::take(&mut self.held) => cx.send(ScreensCommand::Drop),
            PointerPhase::Cancel if std::mem::take(&mut self.held) => {
                cx.send(ScreensCommand::Cancel);
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }
}

impl Widget<ScreensCommand> for Held {
    type Element = Board;

    fn build(element: &Board, _cx: &mut BuildCx<'_>) -> Self {
        Held { board: element.clone(), held: false }
    }

    fn update(&mut self, element: &Board, cx: &mut UpdateCx<'_>) {
        if self.board != *element {
            self.board.clone_from(element);
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(BOX);
        cx.layout_child(0, Constraints::tight(size));
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        painter.fill(&RoundedRect::new(bounds, 3.0), cx.color(Token::Sunken));
        let edge = RoundedRect::new(bounds.inset(0.5), 3.0);
        painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
        cx.paint_child(0, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_, ScreensCommand>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::List);
        node.set_name(dukui::t!("your-screens"));
    }
}
