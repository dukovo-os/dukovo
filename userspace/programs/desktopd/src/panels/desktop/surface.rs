// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The whole of the desktop, under its icons: what the pointer does there,
//! the keys, and the frame that a drag from an empty place draws.
//!
//! What it sends is in the lengths of a desktop that is read from the left.
//! One that is read from the right is laid out mirrored, so a point is
//! mirrored before it is sent and after it comes back.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dukui::Element;
use dukui::access::Node;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, KeyCode, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx, Widget,
};
use file_kit::menus::Does;

use super::DesktopCommand;
use crate::desktop_icons::pointer::Held;
use crate::desktop_icons::{Arrow, Id, Key};
use crate::look::letter;

/// What the desktop's ground knows.
#[derive(Clone, Debug)]
pub(super) struct Field {
    /// Where each icon lies.
    pub icons: Arc<[(Id, Rect)]>,
    /// The frame that is being dragged.
    pub frame: Option<Rect>,
    /// Whether a name is being typed, whose field has the keys.
    pub typing: bool,
    /// Where it says whether it is read from the right.
    pub mirrored: Arc<AtomicBool>,
}

impl PartialEq for Field {
    fn eq(&self, other: &Field) -> bool {
        (&self.icons, self.frame, self.typing) == (&other.icons, other.frame, other.typing)
    }
}

/// `field` with `child`, which is as large.
pub(super) fn surface(field: Field, child: Element<DesktopCommand>) -> Element<DesktopCommand> {
    <Ground as Widget<DesktopCommand>>::element_with(field, [child])
}

/// The key that `key` is to the desktop, with whether Shift is held.
pub(super) fn key_of(key: &KeyEvent, right_to_left: bool) -> Option<(Key, bool)> {
    let held = key.modifiers();
    if held.logo || held.alt_graph {
        return None;
    }
    let (back, ahead) =
        if right_to_left { (Arrow::Ahead, Arrow::Back) } else { (Arrow::Back, Arrow::Ahead) };
    let arrow = match key.code() {
        KeyCode::ArrowLeft => Some(back),
        KeyCode::ArrowRight => Some(ahead),
        KeyCode::ArrowUp => Some(Arrow::Up),
        KeyCode::ArrowDown => Some(Arrow::Down),
        _ => None,
    };
    if let Some(arrow) = arrow {
        let found = match (held.control, held.alt) {
            (false, false) => Key::Arrow(arrow),
            (true, false) => Key::Walk(arrow),
            (false, true) => Key::Move(arrow),
            (true, true) => return None,
        };
        return Some((found, held.shift));
    }
    let found = match key.code() {
        KeyCode::Enter | KeyCode::NumpadEnter if held.alt && !held.control => Key::Details,
        code if held.control && !held.alt => match (letter(key), held.shift) {
            (Some('a'), _) => Key::All,
            (Some('z'), false) => Key::Undo,
            (Some('z'), true) | (Some('y'), false) => Key::Files(Does::Redo),
            (Some('x'), false) => Key::Files(Does::Cut),
            (Some('c'), false) => Key::Files(Does::Copy),
            (Some('c'), true) => Key::Files(Does::CopyPath),
            (Some('v'), false) => Key::Files(Does::Paste),
            (Some('n'), true) => Key::Files(Does::NewFolder),
            _ if code == KeyCode::Space => Key::Choose,
            _ => return None,
        },
        KeyCode::Space if !held.alt => Key::Choose,
        _ if held.alt || held.control => return None,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Enter | KeyCode::NumpadEnter => Key::Open,
        KeyCode::F2 => Key::Rename,
        KeyCode::Delete if held.shift => Key::Files(Does::DeleteForGood),
        KeyCode::Delete => Key::Delete,
        _ => return None,
    };
    Some((found, held.shift))
}

/// Whether `key` is sent in `phase`. Only arrows repeat while held: a
/// held Delete would leave Undo with the last icon alone, and a held Enter
/// would start an app again and again.
pub(super) fn sends(key: &Key, phase: KeyPhase) -> bool {
    match phase {
        KeyPhase::Down => true,
        KeyPhase::Repeat => matches!(key, Key::Arrow(_) | Key::Walk(_) | Key::Move(_)),
        _ => false,
    }
}

/// Sends the letters of `text`, for the icon whose name starts with them.
pub(super) fn typed(cx: &mut EventCx<'_, DesktopCommand>, text: &str) -> Handled {
    let letters: String = text.chars().filter(|c| !c.is_control()).collect();
    if letters.trim().is_empty() {
        return Handled::No;
    }
    cx.send(DesktopCommand::Key(Key::Letters(letters), false));
    Handled::Yes
}

/// The widget half.
struct Ground {
    field: Field,
    size: Size,
    /// Whether the primary button went down here and is not up.
    held: bool,
}

impl Ground {
    /// `point` as a desktop that is read from the left has it, or back.
    fn mirror(&self, point: Point, direction: Direction) -> Point {
        match direction {
            Direction::LeftToRight => point,
            Direction::RightToLeft => Point::new(self.size.width - point.x, point.y),
        }
    }

    fn over(&self, at: Point) -> Option<Id> {
        let found = self.field.icons.iter().find(|(_, rect)| rect.contains(at));
        found.map(|(id, _)| id.clone())
    }

    fn pointer(&mut self, cx: &mut EventCx<'_, DesktopCommand>, pointer: &PointerEvent) -> Handled {
        let at = self.mirror(pointer.position(), cx.direction());
        match pointer.phase() {
            PointerPhase::Down if pointer.button() == Some(PointerButton::Secondary) => {
                // The icons hear of one with their menus: this may begin a
                // drag.
                cx.send(DesktopCommand::MenuAt(self.over(at)));
                return Handled::No;
            }
            PointerPhase::Down if pointer.button() != Some(PointerButton::Middle) => {
                self.held = true;
                let keys = pointer.modifiers();
                let held = Held { control: keys.control, shift: keys.shift };
                cx.send(DesktopCommand::Press(self.over(at), at, held));
            }
            PointerPhase::Move if self.held => cx.send(DesktopCommand::Move(at)),
            PointerPhase::Up if self.held => {
                self.held = false;
                cx.send(DesktopCommand::Up(self.over(at)));
            }
            PointerPhase::Cancel if self.held => {
                self.held = false;
                cx.send(DesktopCommand::Cancel);
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn paint_frame(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, frame: Rect) {
        let bounds = cx.bounds();
        let left = self.mirror(frame.origin, cx.direction()).x
            - if cx.direction() == Direction::RightToLeft { frame.size.width } else { 0.0 };
        let shown =
            Rect::new(Point::new(bounds.left() + left, bounds.top() + frame.origin.y), frame.size);
        let line = RoundedRect::new(shown.inset(0.5), 1.0);
        if cx.scheme() == Scheme::HighContrast {
            painter.stroke(&line, cx.color(Token::Text), &StrokeStyle::new(2.0));
            return;
        }
        painter.fill(&shown, Color::rgb8(120, 180, 255).with_alpha(0.22));
        let edge = Color::rgb8(160, 205, 255).with_alpha(0.85);
        painter.stroke(&line, edge, &StrokeStyle::new(1.0));
    }
}

impl Widget<DesktopCommand> for Ground {
    type Element = Field;

    fn build(element: &Field, _cx: &mut BuildCx<'_>) -> Self {
        Ground { field: element.clone(), size: Size::new(0.0, 0.0), held: false }
    }

    fn update(&mut self, element: &Field, cx: &mut UpdateCx<'_>) {
        if self.field.frame != element.frame {
            cx.repaint();
        }
        self.field = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let right_to_left = cx.direction() == Direction::RightToLeft;
        self.field.mirrored.store(right_to_left, Ordering::Relaxed);
        cx.paint_child(0, painter);
        if let Some(frame) = self.field.frame {
            self.paint_frame(cx, painter, frame);
        }
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_, DesktopCommand>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) if key.code() == KeyCode::Escape && self.field.frame.is_some() => {
                self.held = false;
                cx.send(DesktopCommand::Cancel);
                Handled::Yes
            }
            Event::Key(_) | Event::Text(_) if self.field.typing => Handled::No,
            Event::Key(key) => {
                let right_to_left = cx.direction() == Direction::RightToLeft;
                let Some((typed, shift)) = key_of(key, right_to_left) else { return Handled::No };
                if sends(&typed, key.phase()) {
                    cx.send(DesktopCommand::Key(typed, shift));
                }
                Handled::Yes
            }
            Event::Text(text) => typed(cx, text),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
