// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `filter_chip(words, on, command)`: a round button for one thing a list
//! is narrowed to, filled where it counts. `.removable()` puts a cross on
//! it, for one of several things that the app understood or that the person
//! added, and `.menu(open)` a sign below which a menu opens.
//!
//! The chip keeps nothing: a press sends the command, and the view that
//! follows shows the chip as it then is, or not at all. Chips stand in a
//! [`wrap`](crate::layout::wrap), which takes them to the next line where
//! the window is narrow. Chips made from a list have their places in it as
//! their `.key(..)`, so that the keyboard is on the next one when one goes.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::look::{Shown, Touch};
use super::{canvas, text};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::layout::{Align, Inset, Length};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::{Direction, Env};
use crate::{Text, row};

/// The side of the cross and of the sign for a menu.
const SIGN: f64 = 8.0;

/// What a chip has after its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    Nothing,
    Cross,
    /// The sign of a menu, which is open or not.
    Menu(bool),
}

/// A chip, as [`filter_chip`] makes it.
pub struct FilterChip<C, G> {
    words: Text,
    on: bool,
    command: G,
    after: After,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A round button that says `words`, filled while it is `on`, which sends
/// `command` when it is pressed.
#[track_caller]
pub fn filter_chip<C, G: Commands>(
    words: impl Into<Text>,
    on: bool,
    command: G,
) -> FilterChip<C, G> {
    FilterChip {
        words: words.into(),
        on,
        command,
        after: After::Nothing,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G> FilterChip<C, G> {
    /// Puts a cross after the words, for a chip whose press takes it away.
    /// Delete and Backspace do the same, and the screen reader says
    /// **Remove**.
    #[must_use]
    pub fn removable(mut self) -> FilterChip<C, G> {
        self.after = After::Cross;
        self
    }

    /// Puts the sign of a menu after the words, and sends the command as
    /// the button goes down, as a button that opens a menu does. `open`
    /// says whether the menu is open.
    #[must_use]
    pub fn menu(mut self, open: bool) -> FilterChip<C, G> {
        self.after = After::Menu(open);
        self
    }
}

impl<C: Uses<G> + 'static, G: Commands> IntoElement<C> for FilterChip<C, G> {
    fn into_element(self) -> Element<C> {
        let FilterChip { words, on, command, after, made, .. } = self;
        let words_shown = text(words.clone()).single_line();
        let padding = Inset::vertical(2.0).horizontal(9.0);
        let content: Element<C> = match after {
            After::Nothing => words_shown.padding(padding),
            After::Cross | After::Menu(_) => row![words_shown, sign::<C>(after == After::Cross)]
                .spacing(5.0)
                .align(Align::Center)
                .padding(padding),
        };
        let kind = ChipKind { words, on, after, act: Act::new(Rc::new(command), C::route()) };
        Element::new(Kind::Widget(Rc::new(kind)), vec![content], false)
            .made(made)
            .read_as_one()
            .own_focus_ring()
    }
}

/// The cross, or the sign for a menu under the chip.
fn sign<C: 'static>(cross: bool) -> Element<C> {
    canvas::<C>(move |painter, cx| {
        let side = cx.size().width;
        let at = |x: f64, y: f64| {
            let x = if cx.direction() == Direction::RightToLeft { 1.0 - x } else { x };
            Point::new(1.0 + x * (side - 2.0), 1.0 + y * (side - 2.0))
        };
        let mut path = Path::new();
        let color = cx.color(Token::Text);
        if cross {
            path.move_to(at(0.0, 0.0));
            path.line_to(at(1.0, 1.0));
            path.move_to(at(1.0, 0.0));
            path.line_to(at(0.0, 1.0));
            painter.stroke(&path, color, &StrokeStyle::new(1.4));
        } else {
            path.move_to(at(0.0, 0.2));
            path.line_to(at(1.0, 0.2));
            path.line_to(at(0.5, 0.9));
            painter.fill(&path, color);
        }
    })
    .width(Length::Fixed(SIGN))
    .height(Length::Fixed(SIGN))
}

#[derive(Clone)]
struct ChipKind {
    words: Text,
    on: bool,
    after: After,
    act: Act,
}

impl ElementKind for ChipKind {
    fn name(&self) -> &'static str {
        "filter_chip"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.act)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ChipWidget {
            shown: Shown::of(cx.env, &self.act),
            kind: self.clone(),
            touch: Touch::default(),
        })
    }
}

struct ChipWidget {
    kind: ChipKind,
    shown: Shown,
    touch: Touch,
}

impl ChipWidget {
    fn read(&mut self, env: &Env) {
        self.shown = Shown::of(env, &self.kind.act);
    }

    fn send(&self, cx: &mut EventCx<'_>) {
        if self.shown.available {
            cx.send(self.kind.act.clone());
        }
    }
}

impl AnyWidget for ChipWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ChipKind>() else { return };
        let (on, after, available, reason) =
            (self.kind.on, self.kind.after, self.shown.available, self.shown.reason.clone());
        let words = self.kind.words != kind.words;
        self.kind = kind.clone();
        self.read(cx.env);
        if words
            || on != self.kind.on
            || after != self.kind.after
            || available != self.shown.available
            || reason != self.shown.reason
        {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let content = cx.measure(0, room.loosen());
        let size = room.fit(content);
        cx.place(0, Point::new(0.0, (size.height - content.height) / 2.0), content);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let lit = (self.touch.hovered && self.shown.available)
            || matches!(self.kind.after, After::Menu(true));
        let dim = if self.shown.available { 1.0 } else { 0.6 };
        painter.opacity(dim, |painter| {
            ground(cx, painter, bounds, self.kind.on, lit);
            cx.paint_child(0, painter);
        });
        if cx.ringed() {
            let corner = bounds.height() / 2.0;
            cx.focus_ring(painter, &RoundedRect::new(bounds.inset(1.0), corner - 1.0));
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let menu = matches!(self.kind.after, After::Menu(_));
        match event {
            Event::Key(key) => {
                let held = key.modifiers();
                if held.control || held.shift || held.alt || held.logo {
                    return Handled::No;
                }
                let acts = match key.key() {
                    Key::Named(Named::Enter | Named::Space) => true,
                    Key::Named(Named::Delete | Named::Backspace) => self.kind.after == After::Cross,
                    _ => false,
                };
                if !acts || key.phase() == KeyPhase::Up {
                    return Handled::No;
                }
                // A key held down acts once: the next chip has the focus
                // once this one is gone.
                if key.phase() == KeyPhase::Down {
                    self.send(cx);
                }
            }
            Event::Action(Action::Expand | Action::Collapse) if menu => self.send(cx),
            _ => {
                let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
                if touched.changed {
                    cx.repaint();
                }
                // A menu opens as the button goes down, and not as it lifts.
                let down = menu
                    && self.touch.pressed
                    && matches!(event, Event::Pointer(pointer)
                        if pointer.phase() == PointerPhase::Down
                            && pointer.button() == Some(PointerButton::Primary));
                let lifted = matches!(event, Event::Pointer(_)) && touched.activated && menu;
                if down || (touched.activated && !lifted) {
                    self.send(cx);
                }
            }
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_name(self.kind.words.clone());
        node.set_role(match self.kind.after {
            After::Nothing => Role::ToggleButton,
            After::Cross => Role::Button,
            After::Menu(_) => Role::PopupButton,
        });
        match self.kind.after {
            After::Nothing if self.kind.on => node.set_state(State::Checked),
            After::Menu(true) => {
                node.set_state(State::Expanded);
                node.add_action(Action::Collapse);
            }
            After::Menu(false) => {
                node.set_state(State::Collapsed);
                node.add_action(Action::Expand);
            }
            After::Cross => node.set_description(Text::message("dukui-chip-remove")),
            After::Nothing => {}
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// The ground of a chip, filled where it is `on`.
fn ground(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, on: bool, lit: bool) {
    let corner = rect.height() / 2.0;
    let shape = RoundedRect::new(rect, corner);
    let (fill, line) = if on {
        (cx.color_named("chip.fill"), cx.color_named("chip.border"))
    } else {
        (cx.color(Token::Background), cx.color(Token::Border))
    };
    painter.fill(&shape, fill);
    if lit {
        painter.fill(&shape, cx.color_named("chip.lit"));
    }
    edge(painter, rect, corner, line);
    if on && cx.high_contrast() {
        // Color alone does not say it: the line is twice as thick.
        edge(painter, rect.inset(1.0), corner - 1.0, line);
    }
}

/// A line around `rect`'s inside.
fn edge(painter: &mut Painter<'_>, rect: Rect, corner: f64, color: Color) {
    let line = RoundedRect::new(rect.inset(0.5), corner - 0.5);
    painter.stroke(&line, color, &StrokeStyle::new(1.0));
}
