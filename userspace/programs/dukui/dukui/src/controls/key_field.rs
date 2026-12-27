// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `key_field(key, make)`: one key of a game's, by its place on the
//! keyboard, as a preferences page lets the person set it.
//!
//! The field shows what the key prints on the person's keyboard, or
//! "None". Enter, Space or a press has it wait, saying "Press a key…"; the
//! next key pressed, a modifier among them, is sent by the command `make`
//! gives. Escape leaves it as it was, as does the focus going. Delete or
//! Backspace on a field that waits for nothing empties it, and its context
//! menu has "First key back" and "No key". The field keeps no key of its
//! own.
//!
//! A key the system keeps ([`GameKeys::refusal`](crate::GameKeys::refusal))
//! is refused, and one that another action has ([`KeyField::used_by`]) is
//! asked about: pressed once more, it is this field's. The field says so in
//! a [`tip`](super::tip) and goes on waiting.
//!
//! The waiting is [`catch`](super::catch)'s. When a key does not arrive,
//! look at what the window's host says it sends (`host/keys.rs`,
//! `held_key`).

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle, Weight};
use dukui_tokens::Token;

use super::catch::{Catch, Caught};
use super::field::frame::paint_box;
use super::look::{DIMMED, Shown, Touch, control_height, same_act};
use super::menu::{Check, MenuArg, Spec, context_menu_of};
use super::tip::tip;
use crate::Text;
use crate::access::{self, Action, Role};
use crate::command::{CommandState, Commands, SetsValue, Uses, label_message};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::game_keys::refusal;
use crate::render::Painter;
use crate::style::Color;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyCode,
    KeyPhase, LayoutCx, PaintCx, Probe, Surface, SurfaceKind, UpdateCx, value_command,
};

/// How wide a field is, unless its parent stretches it or its words need
/// more.
const WIDTH: f64 = 104.0;

/// The room between the words and the box's edge, across.
const PAD: f64 = 8.0;

/// The room between the box and the tip under it.
const TIP_GAP: f64 = 3.0;

/// Half the length of an arrow key's sign, and half the width of its head.
const ARROW: (f64, f64) = (4.5, 3.5);

/// Says which action has a key.
type UsedBy = Rc<dyn Fn(KeyCode) -> Option<Text>>;

/// A key's field, as `key_field(key, make)` makes it.
pub struct KeyField<C, G> {
    key: Option<KeyCode>,
    first: Option<KeyCode>,
    command: G,
    send: Rc<dyn Fn(Option<KeyCode>) -> G>,
    used_by: Option<UsedBy>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A field showing `key`, or "None", which sends the command `make` gives
/// for the next key pressed once it is waiting for one, and for none when
/// it is emptied. The command's label names the field.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn key_field<C, G>(
    key: Option<KeyCode>,
    make: impl Fn(Option<KeyCode>) -> G + 'static,
) -> KeyField<C, G>
where
    G: Commands + SetsValue<Option<KeyCode>>,
{
    KeyField {
        key,
        first: None,
        command: value_command(key, &make),
        send: Rc::new(make),
        used_by: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl Probe for Option<KeyCode> {
    fn other(&self) -> Option<Option<KeyCode>> {
        Some(self.is_none().then_some(KeyCode::Space))
    }
}

impl<C, G> KeyField<C, G> {
    /// The key this place has in the game's first set
    /// ([`GameKeys::first_key`](crate::GameKeys::first_key)), which "First
    /// key back" in the field's menu sends.
    #[must_use]
    pub fn first(mut self, key: Option<KeyCode>) -> KeyField<C, G> {
        self.first = key;
        self
    }

    /// Asks `action` what another action that has the key pressed is called.
    /// For a name the field says who has the key and sends it only once it
    /// is pressed again, so that the person chooses which of the two keeps
    /// it; [`GameKeys::set`](crate::GameKeys::set) then takes it from there.
    #[must_use]
    pub fn used_by(mut self, action: impl Fn(KeyCode) -> Option<Text> + 'static) -> KeyField<C, G> {
        self.used_by = Some(Rc::new(action));
        self
    }
}

impl<C, G> IntoElement<C> for KeyField<C, G>
where
    C: Uses<G>,
    G: Commands + SetsValue<Option<KeyCode>>,
{
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let send = self.send;
        let kind = KeyFieldKind {
            key: self.key,
            shown: Act::new(Rc::new(self.command), route),
            send: Rc::new(move |key| Act::new(Rc::new(send(key)), route)),
            used_by: self.used_by,
        };
        let menu = MenuArg::from_items(kind.menu(self.first));
        let field = Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made);
        context_menu_of(field, &menu)
    }
}

#[derive(Clone)]
struct KeyFieldKind {
    key: Option<KeyCode>,
    /// The command made for the key that shows: it names the field.
    shown: Act,
    send: Rc<dyn Fn(Option<KeyCode>) -> Act>,
    used_by: Option<UsedBy>,
}

impl KeyFieldKind {
    /// "First key back", where the game gave this place a `first` one, and
    /// "No key". The one that would change nothing says so.
    fn menu(&self, first: Option<KeyCode>) -> Vec<Spec> {
        let item = |key: Option<KeyCode>, label: &'static str, needless: &'static str| {
            // What the window answers for the command holds otherwise.
            let state =
                (key == self.key).then(|| CommandState::unavailable(Text::message(needless)));
            Spec::Command {
                act: (self.send)(key),
                label: Some(Text::message(label)),
                check: Check::None,
                state,
                beside: None,
                own: Rc::default(),
            }
        };
        let back = |first| item(Some(first), "dukui-key-field-first", "dukui-key-field-is-first");
        let none = item(None, "dukui-key-field-none", "dukui-key-field-is-empty");
        first.map(back).into_iter().chain([none]).collect()
    }
}

impl ElementKind for KeyFieldKind {
    fn name(&self) -> &'static str {
        "key_field"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut widget = KeyFieldWidget {
            kind: self.clone(),
            words: String::new(),
            waiting: String::new(),
            shown: Shown { available: true, reason: None },
            touch: Touch::default(),
            catch: Catch::default(),
            said: None,
            said_version: 0,
            text: None,
        };
        widget.read(cx.env);
        Box::new(widget)
    }
}

/// What the field says in its tip while it goes on waiting.
struct Said {
    words: Text,
    /// The key of another action that it asks about.
    asks: Option<KeyCode>,
}

struct KeyFieldWidget {
    kind: KeyFieldKind,
    /// The key's label, or "None", in the person's language.
    words: String,
    /// What the field says while it waits.
    waiting: String,
    shown: Shown,
    touch: Touch,
    catch: Catch,
    /// Why the last key pressed was not taken.
    said: Option<Said>,
    /// Counts the changes of `said`.
    said_version: u64,
    text: Option<Arc<Laid>>,
}

impl KeyFieldWidget {
    fn read(&mut self, env: &crate::window_tree::env::Env) {
        let none = || Text::message("dukui-key-field-empty");
        self.words = env.text(&self.kind.key.map_or_else(none, KeyCode::label));
        self.waiting = env.text(&Text::message("dukui-key-field-waiting"));
        self.shown = Shown::of(env, &self.kind.shown);
    }

    fn start(&mut self, cx: &mut EventCx<'_>) {
        self.catch.start(cx, Text::message("dukui-key-field-told"));
        cx.relayout();
    }

    /// Waits no longer and has nothing to say.
    fn stop(&mut self, cx: &mut EventCx<'_>) {
        self.catch.stop(cx);
        self.say(None);
        cx.relayout();
    }

    /// Shows `said` in the tip, or no tip.
    fn say(&mut self, said: Option<Said>) {
        self.said_version += u64::from(self.said.is_some() || said.is_some());
        self.said = said;
    }

    fn send(&self, cx: &mut EventCx<'_>, key: Option<KeyCode>) {
        if key != self.kind.key {
            cx.send_edit((self.kind.send)(key));
        }
    }

    /// Why `code` is not taken yet: it is one of the system's, or another
    /// action has it and the person was not asked.
    fn objection(&self, code: KeyCode) -> Option<Said> {
        if let Some(words) = refusal(code) {
            return Some(Said { words, asks: None });
        }
        let asked = self.said.as_ref().is_some_and(|said| said.asks == Some(code));
        let used_by = self.kind.used_by.as_ref().filter(|_| !asked && self.kind.key != Some(code));
        let action = used_by.and_then(|used_by| used_by(code))?;
        let words =
            Text::message("dukui-key-field-used").arg("key", code.label()).arg("action", action);
        Some(Said { words, asks: Some(code) })
    }

    /// Takes `code` for the key, or says why not and goes on waiting.
    fn take(&mut self, cx: &mut EventCx<'_>, code: KeyCode) {
        if let Some(said) = self.objection(code) {
            cx.announce(said.words.clone());
            self.say(Some(said));
            cx.relayout();
        } else {
            self.stop(cx);
            self.send(cx, Some(code));
        }
    }
}

impl AnyWidget for KeyFieldWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<KeyFieldKind>() else { return };
        let before = (self.words.clone(), self.shown.available, self.shown.reason.clone());
        let renamed = !same_act(&kind.shown, &self.kind.shown);
        self.kind = kind.clone();
        self.read(cx.env);
        if !self.shown.available && self.catch.catches() {
            self.catch = Catch::default();
            self.say(None);
            cx.relayout();
        }
        if before.0 != self.words {
            cx.relayout();
        } else if before.1 != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if renamed || before.2 != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let catching = self.catch.catches();
        let words = if catching { &self.waiting } else { &self.words };
        let weight =
            if catching || self.kind.key.is_none() { Weight::Regular } else { Weight::Semibold };
        let laid = cx.line(words, &TextStyle::body().weight(weight), None);
        let width = (laid.size().width + 2.0 * PAD).max(WIDTH);
        self.text = Some(laid);
        room.fit(Size::new(width, control_height(cx.inherited.tokens, cx.control_size())))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let catching = self.catch.catches();
        let dim = if self.shown.available { 1.0 } else { DIMMED };
        painter.opacity(dim, |painter| {
            paint_box(cx, painter, bounds, catching, false);
            let quiet = catching || self.kind.key.is_none() || !self.shown.available;
            let ink = cx.color(if quiet { Token::Muted } else { Token::Text });
            if let Some(way) = self.kind.key.and_then(arrow_way).filter(|_| !catching) {
                return paint_arrow(painter, bounds.center(), way, ink);
            }
            let Some(laid) = &self.text else { return };
            let size = laid.size();
            let at = Point::new(
                bounds.left() + ((bounds.width() - size.width) / 2.0).round(),
                bounds.top() + ((bounds.height() - size.height) / 2.0).round(),
            );
            laid.paint(painter, at, ink, Antialias::Gray);
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn holds_keys(&self) -> bool {
        self.catch.catches()
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let said = self.said.as_ref()?;
        Some(Surface {
            content: tip(said.words.clone()),
            version: self.said_version,
            kind: SurfaceKind::Popup {
                anchor: None,
                anchor_edge: Edge::Bottom,
                gravity: Edge::Bottom,
                offset: (0.0, TIP_GAP),
                grab: false,
                pointer: false,
            },
        })
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match self.catch.event(cx, event) {
            Caught::Pass => {}
            Caught::Swallowed => return Handled::Yes,
            Caught::Left => {
                self.stop(cx);
                return Handled::Yes;
            }
            Caught::Key(key) => {
                self.take(cx, key.code());
                return Handled::Yes;
            }
        }
        if !self.shown.available {
            return Handled::No;
        }
        if let Event::Key(key) = event
            && key.phase() == KeyPhase::Down
            && matches!(key.key(), Key::Named(Named::Delete | Named::Backspace))
        {
            self.send(cx, None);
            return Handled::Yes;
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.activated {
            if self.catch.catches() {
                self.stop(cx);
            } else {
                self.start(cx);
            }
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.name_by_command(&*self.kind.shown.command);
        node.set_value_text(Text::data(&self.words));
        if let Some(said) = &self.said {
            node.set_description(said.words.clone());
        } else if self.catch.catches() {
            node.set_description(Text::message("dukui-key-field-told"));
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// The way an arrow key's sign points. The field draws the sign, as the key
/// itself has it, and the reader says the label.
fn arrow_way(key: KeyCode) -> Option<(f64, f64)> {
    Some(match key {
        KeyCode::ArrowLeft => (-1.0, 0.0),
        KeyCode::ArrowRight => (1.0, 0.0),
        KeyCode::ArrowUp => (0.0, -1.0),
        KeyCode::ArrowDown => (0.0, 1.0),
        _ => return None,
    })
}

/// An arrow that points `(x, y)`, with its middle at `middle`.
fn paint_arrow(painter: &mut Painter<'_>, middle: Point, (x, y): (f64, f64), ink: Color) {
    let (reach, head) = ARROW;
    // `along` the way it points, and `aside` to its right.
    let at = |along: f64, aside: f64| {
        Point::new(middle.x + x * along - y * aside, middle.y + y * along + x * aside)
    };
    let mut path = Path::new();
    path.move_to(at(-reach, 0.0));
    path.line_to(at(reach, 0.0));
    path.move_to(at(reach - head, -head));
    path.line_to(at(reach, 0.0));
    path.line_to(at(reach - head, head));
    painter.stroke(&path, ink, &StrokeStyle::new(1.5));
}

#[cfg(test)]
mod tests;
