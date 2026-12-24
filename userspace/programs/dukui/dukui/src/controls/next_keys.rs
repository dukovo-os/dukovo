// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `next_keys(content)`: a button that waits for keys, for a page where a
//! person says which keys something is to have.
//!
//! `content` is all it shows, such as the keys as they are. Pressed, it waits:
//! the next key that goes down with what is held is `.on_keys`' alone, whole,
//! whatever it does elsewhere, and the waiting ends. While it waits no
//! shortcut of the app's acts and no menu opens, Escape closes nothing, and
//! the window server gives the window its own keys too
//! (`Platform::hold_keys`), so that Super+E and Alt+Tab can be pressed. What
//! stays the window server's whatever a program asks, as Super+Escape does,
//! does what it does. Modifiers alone are not taken: they are held for the
//! key to come.
//!
//! `.on_wait` is told as the waiting begins and as it ends, for the app to
//! show other content meanwhile. It ends by a key, by a second press on the
//! button, and once the focus goes elsewhere. The view keeps the button
//! where it is in the tree meanwhile, or gives it a key: one that is made
//! anew does not wait, and the app is not told.

#[cfg(test)]
mod tests;

use std::any::Any;
use std::rc::Rc;

use dukui_render::geometry::{Point, Size};

use super::look::Touch;
use crate::access::{self, Action, Role};
use crate::command::{Commands, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt, Node};
use crate::host::keys::is_modifier;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, UpdateCx,
};

/// What is done with the keys pressed.
type OnKeys = Rc<dyn Fn(KeyEvent) -> Option<Act>>;

/// What is done as the waiting begins and ends.
type OnWait = Rc<dyn Fn(bool) -> Act>;

/// A button that waits for keys, as `next_keys(content)` makes it.
pub struct NextKeys<C> {
    content: Rc<Node>,
    kind: NextKeysKind,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: std::marker::PhantomData<fn() -> C>,
}

/// `content` as a button that waits for keys once it is pressed.
#[track_caller]
pub fn next_keys<C>(content: impl IntoElement<C>) -> NextKeys<C> {
    NextKeys {
        content: content.into_element().node,
        kind: NextKeysKind { on_keys: None, on_wait: None },
        made: MadeAt::here(),
        _commands: std::marker::PhantomData,
    }
}

impl<C> NextKeys<C> {
    /// Sends the command that `f` makes of the key pressed, with what is held
    /// with it ([`KeyEvent::modifiers`]). For none the key is taken and
    /// nothing is sent.
    #[must_use]
    pub fn on_keys<G: Commands>(
        mut self,
        f: impl Fn(KeyEvent) -> Option<G> + 'static,
    ) -> NextKeys<C>
    where
        C: Uses<G>,
    {
        let route = C::route();
        let act = move |command| Act::new(Rc::new(command), route);
        self.kind.on_keys = Some(Rc::new(move |key| f(key).map(act)));
        self
    }

    /// Sends the command that `f` makes of whether it waits, as that changes.
    /// As the waiting ends by keys, it comes before theirs.
    #[must_use]
    pub fn on_wait<G: Commands>(mut self, f: impl Fn(bool) -> G + 'static) -> NextKeys<C>
    where
        C: Uses<G>,
    {
        let route = C::route();
        self.kind.on_wait = Some(Rc::new(move |waits| Act::new(Rc::new(f(waits)), route)));
        self
    }
}

impl<C> IntoElement<C> for NextKeys<C> {
    fn into_element(self) -> Element<C> {
        let content = vec![Element::from_rc(self.content)];
        Element::new(Kind::Widget(Rc::new(self.kind)), content, false).made(self.made)
    }
}

#[derive(Clone)]
struct NextKeysKind {
    on_keys: Option<OnKeys>,
    on_wait: Option<OnWait>,
}

impl ElementKind for NextKeysKind {
    fn name(&self) -> &'static str {
        "next_keys"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Waiter { kind: self.clone(), touch: Touch::default(), waits: false })
    }
}

/// The widget half.
struct Waiter {
    kind: NextKeysKind,
    touch: Touch,
    waits: bool,
}

impl Waiter {
    fn wait(&mut self, cx: &mut EventCx<'_>, waits: bool) {
        if self.waits != waits {
            self.waits = waits;
            if let Some(on_wait) = &self.kind.on_wait {
                cx.send(on_wait(waits));
            }
        }
    }
}

impl AnyWidget for Waiter {
    fn update(&mut self, element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<NextKeysKind>() {
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let content = cx.measure(0, room);
        cx.place(0, Point::new(0.0, 0.0), content);
        room.fit(content)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn holds_keys(&self) -> bool {
        self.waits
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Focus(false) => {
                self.wait(cx, false);
                return Handled::Yes;
            }
            Event::Key(key) if self.waits => {
                // A repeat is of the key that had it wait.
                if key.phase() == KeyPhase::Down && !is_modifier(key.key()) {
                    self.wait(cx, false);
                    let act = self.kind.on_keys.as_ref().and_then(|on_keys| on_keys(key.clone()));
                    act.into_iter().for_each(|act| cx.send(act));
                }
                return Handled::Yes;
            }
            _ => {}
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.activated {
            self.wait(cx, !self.waits);
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.name_by_title();
        node.read_content_as_value();
        node.add_action(Action::Default);
    }
}
