// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget of `color_well`: a small button that shows the color, and what
//! the popover it opens holds until it closes (`panel.rs`).
//!
//! The well shows the app's color and sends each change of it as an edit, so
//! a drag is one undo step. Beside the color it keeps the shade the parts of
//! the popover show, which has a hue also for a gray, and the text of the
//! box while the person types. When a part does the wrong thing, start at
//! `WellWidget::own`, which each part's command comes to.

use std::any::Any;
use std::rc::Rc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::{Resolved, Token};

use super::chip::paint_color;
use super::hue::Shade;
use super::panel::{Shown as Shows, WellCmd};
use super::used::UsedColors;
use super::{code, eyedropper, said};
use crate::CommandState;
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::clipboard::ClipboardData;
use crate::command::label_message;
use crate::controls::look::{Emphasis, Shown, Touch, button_face, control_height, same_act};
use crate::controls::own::Own;
use crate::element::{Act, Element, ElementKind, Node};
use crate::render::Painter;
use crate::standard::Standard;
use crate::style::DataColor;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Effect, Event, EventCx, Focus, Handled,
    LayoutCx, PaintCx, PopupEvent, Surface, SurfaceKind, UpdateCx,
};
use crate::window_tree::env::Env;
use crate::window_tree::paint;

/// How wide the well is, in logical pixels, and the room between its edge
/// and the color in it.
const WIDTH: f64 = 44.0;
const ROOM: f64 = 4.0;

/// How far the popover is from the well.
const GAP: f64 = 2.0;

/// The most colors that wait for the app's answer: a drag sends one with
/// each move, and an app that takes none of them answers none.
const MOST_SENT: usize = 16;

/// The element a color well makes.
#[derive(Clone)]
pub(super) struct WellKind {
    pub(super) color: Color,
    /// The command made for the color that shows.
    pub(super) shown: Act,
    pub(super) send: Rc<dyn Fn(Color) -> Act>,
    pub(super) has_alpha: bool,
    pub(super) swatches: Rc<[DataColor]>,
    pub(super) readable_on: Option<Token>,
    pub(super) eyedropper: bool,
}

impl ElementKind for WellKind {
    fn name(&self) -> &'static str {
        "color_well"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(WellWidget::new(self.clone(), cx.env))
    }
}

struct WellWidget {
    kind: WellKind,
    /// The color it shows: the app's, or the one just sent to the app.
    color: Color,
    shown: Shown,
    touch: Touch,
    used: Rc<UsedColors>,
    open: Option<Open>,
    /// The colors sent that the app has not answered yet, the last
    /// [`MOST_SENT`] of them.
    sent: Vec<Color>,
    /// Changes whenever the popover's content does.
    version: u64,
    /// The swatches and the ground, as the scheme of its region has them.
    swatches: Vec<Color>,
    ground: Option<Color>,
    size: Size,
}

/// The popover while it is open.
struct Open {
    /// The color there was as it opened, or the one that the app set by
    /// itself since: Escape takes back what the person did here, and not
    /// what came from elsewhere.
    before: Color,
    shade: Shade,
    /// The text of the box, which is the color's code while nothing else is
    /// typed.
    code: String,
    /// Whether the person typed text that is still to be taken as a color.
    is_typed: bool,
    is_wrong: bool,
    /// The colors used before it opened: one that is used now does not move
    /// the others under the pointer.
    used: Vec<Color>,
    content: Rc<Node>,
}

impl WellWidget {
    fn new(kind: WellKind, env: &Env) -> WellWidget {
        WellWidget {
            color: kind.color,
            shown: Shown::of(env, &kind.shown),
            touch: Touch::default(),
            used: Rc::clone(&env.used_colors),
            open: None,
            sent: Vec::new(),
            version: 0,
            swatches: Vec::new(),
            ground: None,
            size: Size::default(),
            kind,
        }
    }

    fn open(&mut self, cx: &mut EventCx<'_>) {
        if !self.shown.available {
            return;
        }
        self.open = Some(Open {
            before: self.color,
            shade: Shade::of(self.color),
            code: code::write(self.color),
            is_typed: false,
            is_wrong: false,
            used: self.used.all(),
            content: Element::<Own>::empty().node,
        });
        self.describe();
        cx.relayout();
        cx.accessibility_changed();
    }

    /// Closes the popover and keeps the color, which is one the person used
    /// where it is another than before.
    fn keep(&mut self, cx: &mut EventCx<'_>) {
        self.settle_code(cx);
        let Some(open) = self.open.take() else { return };
        if self.color != open.before {
            cx.effect(Effect::ColorUsed(self.color));
        }
        cx.relayout();
        cx.accessibility_changed();
    }

    /// Closes the popover and gives the app back the color from before.
    fn take_back(&mut self, cx: &mut EventCx<'_>) {
        let Some(open) = self.open.take() else { return };
        self.send(cx, open.before);
        cx.relayout();
        cx.accessibility_changed();
    }

    /// Sends `color` if it is another than the one it shows.
    fn send(&mut self, cx: &mut EventCx<'_>, color: Color) {
        if color == self.color || !self.shown.available {
            return;
        }
        self.color = color;
        if self.sent.len() == MOST_SENT {
            self.sent.remove(0);
        }
        self.sent.push(color);
        cx.send_edit((self.kind.send)(color));
        cx.repaint();
        cx.accessibility_changed();
    }

    /// Whether the app has `color` from this well: it is one of those sent,
    /// or the app made another of it while one was on its way.
    fn is_answer(&mut self, color: Color) -> bool {
        let answers = !self.sent.is_empty();
        let answered = self.sent.iter().position(|sent| *sent == color).unwrap_or(0);
        self.sent.drain(..(answered + 1).min(self.sent.len()));
        answers
    }

    /// `color` as the person may choose it: it lets something through only
    /// where they can see and change that.
    fn allowed(&self, color: Color) -> Color {
        if self.kind.has_alpha { color } else { color.with_alpha(1.0) }
    }

    /// Takes `color` from a part that gives a whole one.
    fn choose(&mut self, cx: &mut EventCx<'_>, color: Color) {
        let color = self.allowed(color);
        if let Some(open) = &mut self.open {
            open.shade = open.shade.following(color);
        }
        self.send(cx, color);
    }

    /// Takes the shade that a bar or the field changed.
    fn shade(&mut self, cx: &mut EventCx<'_>, change: impl FnOnce(&mut Shade)) {
        let Some(open) = &mut self.open else { return };
        change(&mut open.shade);
        let color = open.shade.color();
        self.send(cx, self.allowed(color));
        self.write_code();
    }

    /// Has the box show the color's code.
    fn write_code(&mut self) {
        if let Some(open) = &mut self.open {
            open.code = code::write(self.color);
            (open.is_typed, open.is_wrong) = (false, false);
        }
    }

    /// The person typed `text` into the box. A color it names is taken at
    /// once, but for a code of three or four digits, which more may follow.
    fn type_code(&mut self, cx: &mut EventCx<'_>, text: &str) {
        let Some(open) = &mut self.open else { return };
        text.clone_into(&mut open.code);
        (open.is_typed, open.is_wrong) = (true, false);
        let digits = text.trim().trim_start_matches('#');
        let may_go_on = digits.len() < 5 && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        if !may_go_on && let Some(color) = code::read(text) {
            self.choose(cx, color);
        }
    }

    /// Takes what is typed into the box as the person goes on. Returns
    /// whether it was a color.
    fn settle_code(&mut self, cx: &mut EventCx<'_>) -> bool {
        let Some(open) = &mut self.open else { return true };
        if !open.is_typed {
            return !open.is_wrong;
        }
        match code::read(&open.code) {
            Some(color) => {
                self.choose(cx, color);
                self.write_code();
                true
            }
            None => {
                (open.is_typed, open.is_wrong) = (false, true);
                false
            }
        }
    }

    /// Does what a part of the popover sent.
    fn own(&mut self, cx: &mut EventCx<'_>, command: &WellCmd) {
        match command {
            WellCmd::Field(saturation, brightness) => self.shade(cx, |shade| {
                (shade.saturation, shade.brightness) = (*saturation, *brightness);
            }),
            WellCmd::Hue(hue) => self.shade(cx, |shade| shade.hue = *hue),
            WellCmd::Alpha(alpha) => self.shade(cx, |shade| shade.alpha = *alpha),
            WellCmd::Code(text) => self.type_code(cx, text),
            WellCmd::CodeDone => {
                if self.settle_code(cx) {
                    self.keep(cx);
                }
            }
            WellCmd::CodeFocus(has_it) => {
                if !has_it {
                    self.settle_code(cx);
                }
            }
            WellCmd::Pick(color) | WellCmd::Nearest(color) | WellCmd::Picked(color) => {
                self.choose(cx, *color);
                self.write_code();
            }
            WellCmd::FromScreen => {
                cx.effect(Effect::PickColor(label_message(&*self.kind.shown.command)));
            }
            WellCmd::Keep => self.keep(cx),
            WellCmd::Back => self.take_back(cx),
        }
        self.describe();
        cx.relayout();
    }

    /// Describes the popover's content again, if it is open.
    fn describe(&mut self) {
        let Some(open) = &mut self.open else { return };
        let shows = Shows {
            name: label_message(&*self.kind.shown.command),
            shade: open.shade,
            color: self.color,
            code: &open.code,
            is_wrong: open.is_wrong,
            has_alpha: self.kind.has_alpha,
            swatches: &self.swatches,
            used: &open.used,
            ground: self.ground,
            eyedropper: self.kind.eyedropper && eyedropper::is_there(),
        };
        open.content = shows.surface();
        self.version += 1;
    }

    /// Reads the swatches and the ground from `tokens`. Returns whether they
    /// are others than before.
    fn read_tokens(&mut self, tokens: &Resolved) -> bool {
        let swatches = self.kind.swatches.iter().map(|color| color.in_scheme(tokens)).collect();
        let ground = self.kind.readable_on.map(|token| paint::color(tokens.color(token)));
        let changed = self.swatches != swatches || self.ground != ground;
        (self.swatches, self.ground) = (swatches, ground);
        changed
    }
}

impl AnyWidget for WellWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<WellKind>() else { return };
        let shown = Shown::of(cx.env, &kind.shown);
        let recolored = kind.color != self.color;
        let is_set = kind.color != self.kind.color;
        let changed = recolored
            || shown.available != self.shown.available
            || shown.reason != self.shown.reason
            || !same_act(&kind.shown, &self.kind.shown);
        let other_parts = kind.has_alpha != self.kind.has_alpha
            || kind.swatches != self.kind.swatches
            || kind.readable_on != self.kind.readable_on
            || kind.eyedropper != self.kind.eyedropper;
        self.kind = kind.clone();
        self.shown = shown;
        if !self.shown.available && self.open.take().is_some() {
            cx.relayout();
        }
        let answers = !is_set || self.is_answer(kind.color);
        if recolored {
            self.color = kind.color;
            if let Some(open) = &mut self.open {
                open.shade = open.shade.following(kind.color);
                if !answers {
                    open.before = kind.color;
                }
            }
            self.write_code();
        }
        if changed || other_parts {
            self.describe();
            cx.relayout();
        }
        if changed {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        if self.read_tokens(cx.inherited.tokens) {
            self.describe();
        }
        let height = control_height(cx.inherited.tokens, cx.control_size());
        self.size = room.fit(Size::new(WIDTH, height));
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.shown.available || cx.high_contrast() { 1.0 } else { 0.55 };
        painter.opacity(dim, |painter| {
            button_face(cx, painter, bounds, self.touch.face(), Emphasis::Plain);
            paint_color(cx, painter, bounds.inset(ROOM), self.color);
        });
        if cx.ringed() {
            let ring = RoundedRect::new(bounds.inset(-1.0), cx.token_size("corner.button") + 1.0);
            painter.stroke(&ring, cx.color(Token::Focus), &StrokeStyle::new(2.0));
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        vec![
            (Standard::Copy, CommandState::available()),
            (Standard::Paste, CommandState::available()),
        ]
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let open = self.open.as_ref()?;
        // The gap is in the anchor, not in an offset, which the window
        // server would not turn over when it flips the popup.
        let anchor = Rect::new(
            Point::new(0.0, -GAP),
            Size::new(self.size.width, self.size.height + 2.0 * GAP),
        );
        Some(Surface {
            content: Rc::clone(&open.content),
            version: self.version,
            kind: SurfaceKind::Popup {
                anchor: Some(anchor),
                anchor_edge: Edge::Bottom,
                gravity: Edge::Bottom,
                offset: (0.0, 0.0),
                grab: true,
                pointer: true,
            },
        })
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Own(sent) => {
                if let Some(command) = sent.of::<WellCmd>() {
                    self.own(cx, command);
                }
                return Handled::Yes;
            }
            // A press outside keeps the color, as Enter does.
            Event::Popup(PopupEvent::Dismiss) => {
                self.keep(cx);
                return Handled::Yes;
            }
            Event::Standard(Standard::Copy) => {
                cx.copy(ClipboardData::text(code::write(self.color)));
                cx.announce(Text::message("dukui-field-copied"));
                return Handled::Yes;
            }
            Event::Standard(Standard::Paste) => {
                cx.paste();
                return Handled::Yes;
            }
            Event::Pasted(text) => {
                match code::read(text) {
                    Some(color) => {
                        self.choose(cx, color);
                        self.write_code();
                        self.describe();
                        cx.relayout();
                    }
                    None => cx.announce(Text::message("dukui-color-not-a-color")),
                }
                return Handled::Yes;
            }
            _ => {}
        }
        if !self.shown.available {
            return Handled::No;
        }
        let toggles = matches!(event, Event::Action(Action::Expand | Action::Collapse));
        let touched = self.touch.event(event, cx.size());
        if touched.is_some_and(|touched| touched.changed) {
            cx.repaint();
        }
        if toggles || touched.is_some_and(|touched| touched.activated) {
            if self.open.is_some() {
                self.keep(cx);
            } else {
                self.open(cx);
            }
        }
        if toggles || touched.is_some() { Handled::Yes } else { Handled::No }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.name_by_command(&*self.kind.shown.command);
        node.set_value_text(said(self.color));
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => {
                let is_open = self.open.is_some();
                node.set_state(if is_open { State::Expanded } else { State::Collapsed });
                node.add_action(Action::Default);
                node.add_action(if is_open { Action::Collapse } else { Action::Expand });
            }
        }
    }
}
