// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is pressed on the frame of the window: Back and Forward, the tabs,
//! and the steps of the address. They differ in their [`Face`] and are
//! pressed in one way: the primary button, Enter or Space, and the middle
//! button for a tab more.

use dukui::access::{Action, Node, Role, State};
use dukui::layout::{Circle, Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Gradient, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, KeyCode, KeyEvent,
    KeyPhase, LayoutCx, LookState, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx,
    Widget,
};
use dukui::{Commands, Element, IntoElement, Text};

use super::{black, down, white};

/// The corners at the top of a tab.
const TAB_CORNER: f64 = 4.0;
/// The corners of a step of the address and of a tab's cross.
const STEP_CORNER: f64 = 2.0;

/// What a press looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// A ball of glass: Back and Forward.
    Ball,
    /// A tab, which stands on the edge under it.
    Tab {
        /// It is the one that shows.
        shown: bool,
    },
    /// The cross of a tab, or the sign for a tab more.
    Sign,
    /// The same with a thin line around it, beside words.
    Framed,
    /// A step of the address, or the arrow between two.
    Step,
    /// A round button that says what is looked for.
    Chip {
        /// It counts.
        on: bool,
    },
}

/// Something to press, built with [`press`].
#[derive(Clone, Debug, PartialEq)]
pub struct Press<C> {
    face: Face,
    name: Text,
    command: C,
    middle: Option<C>,
    beside: Option<[C; 2]>,
    opens: Option<bool>,
    at_once: bool,
    refused: Option<Text>,
    focusable: bool,
}

/// What looks as `face`, which the screen reader calls `name`, and sends
/// `command`.
pub fn press<C: Commands>(face: Face, name: impl Into<Text>, command: C) -> Press<C> {
    Press {
        face,
        name: name.into(),
        command,
        middle: None,
        beside: None,
        opens: None,
        at_once: false,
        refused: None,
        focusable: true,
    }
}

impl<C: Commands> Press<C> {
    /// Sends `command` for the middle button.
    #[must_use]
    pub fn middle(self, command: C) -> Press<C> {
        Press { middle: Some(command), ..self }
    }

    /// Sends the first for the arrow key toward the row's start and the
    /// second for the one toward its end.
    #[must_use]
    pub fn beside(self, commands: [C; 2]) -> Press<C> {
        Press { beside: Some(commands), ..self }
    }

    /// Opens a menu, which is open or not, as soon as the button goes down.
    #[must_use]
    pub fn opens(self, open: bool) -> Press<C> {
        Press { opens: Some(open), at_once: true, ..self }
    }

    /// Acts as the button goes down, as a tab does.
    #[must_use]
    pub fn at_once(self) -> Press<C> {
        Press { at_once: true, ..self }
    }

    /// Why it cannot be pressed now, if so.
    #[must_use]
    pub fn refused(self, why: Option<Text>) -> Press<C> {
        Press { refused: why, ..self }
    }

    fn available(&self) -> bool {
        self.refused.is_none()
    }

    /// Out of the Tab key's order, for what another key does too.
    #[must_use]
    pub fn by_pointer(self) -> Press<C> {
        Press { focusable: false, ..self }
    }

    /// With `content` in its middle, beginning where the row begins.
    pub fn holds(self, content: impl IntoElement<C>) -> Element<C> {
        // The reader says the name, not the parts of the content.
        <Pressed<C> as Widget<C>>::element_with(self, [content.into_element()])
            .read_as_one()
            .own_focus_ring()
    }
}

struct Pressed<C> {
    press: Press<C>,
    size: Size,
    hovered: bool,
    /// The button that went down on it and has not come up.
    held: Option<PointerButton>,
}

impl<C: Commands> Pressed<C> {
    fn send(&self, cx: &mut EventCx<'_, C>, middle: bool) {
        let command = if middle { self.press.middle.as_ref() } else { Some(&self.press.command) };
        if let Some(command) = command.filter(|_| self.press.available()) {
            cx.send(command.clone());
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_, C>, pointer: &PointerEvent) -> Handled {
        let button = pointer.button();
        let middle = button == Some(PointerButton::Middle);
        let taken = match button {
            Some(PointerButton::Primary) | None => true,
            Some(PointerButton::Middle) => self.press.middle.is_some(),
            // Its menu, or nothing.
            Some(_) => false,
        };
        if !taken {
            return Handled::No;
        }
        let at = pointer.position();
        let inside =
            (0.0..self.size.width).contains(&at.x) && (0.0..self.size.height).contains(&at.y);
        let before = (self.hovered, self.held);
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => self.hovered = inside,
            PointerPhase::Leave | PointerPhase::Cancel => (self.hovered, self.held) = (false, None),
            PointerPhase::Down if inside => {
                self.hovered = true;
                self.held = Some(button.unwrap_or(PointerButton::Primary));
                if self.press.at_once && !middle {
                    self.send(cx, false);
                }
            }
            PointerPhase::Up => {
                let pressed = self.held.take().is_some();
                self.hovered = inside;
                if pressed && inside && (middle || !self.press.at_once) {
                    self.send(cx, middle);
                }
            }
            _ => {}
        }
        if before != (self.hovered, self.held) {
            cx.repaint();
        }
        Handled::Yes
    }

    fn key(&self, cx: &mut EventCx<'_, C>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        if key.phase() == KeyPhase::Up || held.control || held.shift || held.alt || held.logo {
            return Handled::No;
        }
        let forward = cx.direction() == Direction::LeftToRight;
        let step = |to_end: bool| self.press.beside.as_ref().map(|both| &both[usize::from(to_end)]);
        let command = match key.code() {
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                self.send(cx, false);
                return Handled::Yes;
            }
            KeyCode::ArrowLeft => step(!forward),
            KeyCode::ArrowRight => step(forward),
            _ => None,
        };
        let Some(command) = command else { return Handled::No };
        cx.send(command.clone());
        Handled::Yes
    }
}

impl<C: Commands> Widget<C> for Pressed<C> {
    type Element = Press<C>;

    fn build(element: &Press<C>, _cx: &mut BuildCx<'_>) -> Self {
        Pressed { press: element.clone(), size: Size::new(0.0, 0.0), hovered: false, held: None }
    }

    fn update(&mut self, element: &Press<C>, cx: &mut UpdateCx<'_>) {
        if self.press != *element {
            self.press = element.clone();
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let content = cx.layout_child(0, room.loosen());
        self.size = room.fit(content);
        let centered = matches!(self.press.face, Face::Ball | Face::Sign | Face::Framed);
        let left = if centered { (self.size.width - content.width) / 2.0 } else { 0.0 };
        cx.place_child(0, Point::new(left, (self.size.height - content.height) / 2.0));
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let lit = self.press.available() && (self.hovered || self.press.opens == Some(true));
        let state = LookState {
            hovered: lit,
            pressed: lit && self.held == Some(PointerButton::Primary),
            ..LookState::default()
        };
        match self.press.face {
            Face::Ball if self.press.available() => ball(cx, painter, bounds, state),
            Face::Ball => painter.opacity(0.45, |painter| ball(cx, painter, bounds, state)),
            Face::Tab { shown } => tab(cx, painter, bounds, shown, lit),
            Face::Sign | Face::Framed | Face::Step if lit => {
                plate(cx, painter, bounds, state.pressed);
            }
            Face::Framed => edge(painter, bounds, STEP_CORNER, cx.color(Token::Border)),
            Face::Sign | Face::Step => {}
            Face::Chip { on } => chip(cx, painter, bounds, on, lit),
        }
        cx.paint_child(0, painter);
        if cx.ringed() {
            let corner = match self.press.face {
                Face::Ball => bounds.width() / 2.0,
                Face::Chip { .. } => bounds.height() / 2.0,
                Face::Tab { .. } => TAB_CORNER,
                Face::Sign | Face::Framed | Face::Step => STEP_CORNER,
            };
            cx.focus_ring(painter, &RoundedRect::new(bounds.inset(1.0), corner - 1.0));
        }
    }

    fn focusable(&self) -> bool {
        self.press.focusable && self.press.available()
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Action(Action::Default) => {
                self.send(cx, false);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_name(self.press.name.clone());
        node.add_action(Action::Default);
        node.set_role(match (self.press.face, self.press.opens) {
            (Face::Tab { .. }, _) => Role::Tab,
            (_, Some(_)) => Role::PopupButton,
            (Face::Chip { .. }, _) => Role::ToggleButton,
            _ => Role::Button,
        });
        match self.press.face {
            Face::Tab { shown: true } => node.set_state(State::Selected),
            Face::Chip { on: true } => node.set_state(State::Checked),
            _ => {}
        }
        if let Some(open) = self.press.opens {
            node.set_state(if open { State::Expanded } else { State::Collapsed });
        }
        if let Some(why) = &self.press.refused {
            node.set_disabled(why.clone());
        }
    }
}

/// A line around `shape`'s inside.
fn edge(painter: &mut Painter<'_>, rect: Rect, corner: f64, color: Color) {
    let line = RoundedRect::new(rect.inset(0.5), corner - 0.5);
    painter.stroke(&line, color, &StrokeStyle::new(1.0));
}

/// The glass ball of Back and of Forward, brighter under the pointer.
fn ball(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, state: LookState) {
    let radius = rect.width() / 2.0;
    let shape = Circle::new(rect.center(), radius);
    if cx.scheme() == Scheme::HighContrast {
        let (ground, line) = if state.hovered {
            (Token::Accent, Token::OnAccent)
        } else {
            (Token::Background, Token::Text)
        };
        painter.fill(&shape, cx.color(ground));
        return edge(painter, rect, radius, cx.color(line));
    }
    let under = Point::new(rect.center().x, rect.top() + rect.height() * 0.8);
    let (bright, deep) =
        if state.hovered { ("#8cceff", "#2f74c9") } else { ("#6fb7f2", "#1f5fb0") };
    let body = [(0.0, Color::hex(bright)), (1.0, Color::hex(deep))];
    painter.fill(&shape, Gradient::radial(under, rect.height() * 0.7, body));
    let above = Point::new(rect.center().x, rect.top() + rect.height() * 0.22);
    let shine = [(0.0, white(0.85)), (1.0, white(0.0))];
    painter.fill(&shape, Gradient::radial(above, rect.height() * 0.45, shine));
    if state.pressed {
        painter.fill(&shape, black(0.2));
    }
    edge(painter, rect.inset(1.0), radius - 1.0, white(0.4));
    edge(painter, rect, radius, Color::rgb8(10, 30, 60).with_alpha(0.7));
}

/// A tab's plate, which is open to what is under it.
fn tab(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, shown: bool, lit: bool) {
    // Its lower corners are cut off with the edge under them.
    let whole = Rect::new(rect.origin, Size::new(rect.width(), rect.height() + TAB_CORNER));
    let shape = RoundedRect::new(whole, TAB_CORNER);
    painter.clip(&rect, |painter| match cx.scheme() {
        Scheme::Dark => {
            let blue = |r, g, b, share| Color::rgb8(r, g, b).with_alpha(share);
            if shown {
                let fill = down(&rect, blue(150, 200, 255, 0.42), blue(90, 140, 200, 0.26));
                painter.fill(&shape, fill);
            } else {
                let fill = if lit { blue(60, 100, 150, 0.5) } else { blue(10, 20, 35, 0.35) };
                painter.fill(&shape, fill);
            }
            edge(painter, whole, TAB_CORNER, blue(150, 195, 255, 0.35));
        }
        Scheme::Light => {
            let share = match (shown, lit) {
                (true, _) => 0.85,
                (_, true) => 0.6,
                _ => 0.35,
            };
            painter.fill(&shape, white(share));
            edge(painter, whole, TAB_CORNER, Color::rgb8(20, 40, 70).with_alpha(0.4));
        }
        _ => {
            painter.fill(&shape, cx.color(Token::Background));
            let line = if shown || lit { Token::Accent } else { Token::Text };
            edge(painter, whole, TAB_CORNER, cx.color(line));
            if shown {
                let mark = Rect::new(rect.origin, Size::new(rect.width(), 3.0));
                painter.fill(&mark, cx.color(Token::Accent));
            }
        }
    });
}

/// The ground of a round button, filled where it is `on`.
fn chip(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, on: bool, lit: bool) {
    let corner = rect.height() / 2.0;
    let shape = RoundedRect::new(rect, corner);
    let (fill, line) = match (cx.scheme(), on) {
        (Scheme::Dark, true) => (Color::hex("#1d4a80"), Color::hex("#4c8fd6")),
        (Scheme::Dark, false) => (cx.color(Token::Background), cx.color(Token::Border)),
        (Scheme::Light, true) => (Color::hex("#c9e0fa"), Color::hex("#4a86c8")),
        (Scheme::Light, false) => (cx.color(Token::Background), cx.color(Token::Border)),
        (_, true) => (cx.color(Token::Background), cx.color(Token::Accent)),
        (_, false) => (cx.color(Token::Background), cx.color(Token::Text)),
    };
    painter.fill(&shape, fill);
    if lit && matches!(cx.scheme(), Scheme::Dark | Scheme::Light) {
        painter.fill(&shape, Color::rgb8(110, 175, 240).with_alpha(0.2));
    }
    edge(painter, rect, corner, line);
    if on && !matches!(cx.scheme(), Scheme::Dark | Scheme::Light) {
        // Color alone does not say it: the line is twice as thick.
        edge(painter, rect.inset(1.0), corner - 1.0, line);
    }
}

/// What lights up under the pointer behind a step or a sign.
fn plate(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, pressed: bool) {
    let shape = RoundedRect::new(rect, STEP_CORNER);
    let deep = if pressed { 0.5 } else { 0.3 };
    let (fill, line) = match cx.scheme() {
        Scheme::Dark => (Color::rgb8(110, 175, 240), Color::rgb8(150, 200, 255)),
        Scheme::Light => (Color::rgb8(70, 130, 200), Color::rgb8(40, 90, 160)),
        _ => return edge(painter, rect, STEP_CORNER, cx.color(Token::Accent)),
    };
    painter.fill(&shape, fill.with_alpha(deep));
    edge(painter, rect, STEP_CORNER, line.with_alpha(0.6));
}
