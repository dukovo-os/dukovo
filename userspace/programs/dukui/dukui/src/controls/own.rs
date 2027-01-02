// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The controls that a control shows on a popup of its own.
//!
//! A control such as `color_well` takes a value and sends one, and the app
//! knows of nothing else in it. What it opens is a small view all the same,
//! with fields, sliders and buttons, that needs a place for its state and
//! somewhere for its commands to go. Both are the control's widget:
//!
//! - It answers `AnyWidget::surface` with a popup whose content is an
//!   `Element<Own>`, built from what the widget holds, with another version
//!   whenever that changed. The content's nodes are the window's like any
//!   others, so the keyboard, touch, the screen reader and a test reach them
//!   with nothing written for it.
//! - Its commands are an internal group of the control, for which it
//!   implements `Uses` for [`Own`] with the route [`Route::Shower`](crate::command::Route). The host
//!   (`host::surfaces`) hands one that is sent to the widget that shows the
//!   popup, as [`Event::Own`](crate::widget::Event::Own), and takes the
//!   content the widget has after it before anything else runs. The widget
//!   sends the app's command where the value changed.
//!
//! When a press in such a popup does nothing, see that the command's `Uses`
//! names that route: with another one it goes to a component, which the
//! app's log then says does not know it.

use std::any::Any;
use std::fmt;
use std::rc::Rc;

use dukui_render::geometry::{Point, Size};

use crate::access::{self, Role};
use crate::command::{AnyCommand, Attributes, Commands};
use crate::element::{Act, Element, ElementKind, Kind};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, KeyEvent, LayoutCx,
    PaintCx, UpdateCx,
};

/// The group that the views of such a popup are of. It has no commands: the
/// control's own group is one that these views use.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Own {}

impl Commands for Own {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }
}

/// A command that something on a control's own popup sent, for the control.
#[derive(Clone)]
#[doc(hidden)]
pub struct OwnCommand(Rc<dyn AnyCommand>);

impl OwnCommand {
    pub(crate) fn new(command: Rc<dyn AnyCommand>) -> OwnCommand {
        OwnCommand(command)
    }

    /// The command, for the control whose group is `G`.
    pub(crate) fn of<G: Commands>(&self) -> Option<&G> {
        let command: &dyn Any = self.0.as_any();
        command.downcast_ref()
    }
}

impl PartialEq for OwnCommand {
    fn eq(&self, other: &OwnCommand) -> bool {
        self.0.same(&*other.0)
    }
}

impl fmt::Debug for OwnCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("OwnCommand").field(&self.0.id()).finish()
    }
}

/// Holds the parts of such a popup, called `name`: `keys` says what a key
/// does that none of the parts takes.
pub(crate) fn frame(
    name: Text,
    keys: fn(&KeyEvent) -> Option<Act>,
    content: Element<Own>,
) -> Element<Own> {
    Element::new(Kind::Widget(Rc::new(Frame { name, keys })), vec![content], false)
}

#[derive(Clone)]
struct Frame {
    name: Text,
    keys: fn(&KeyEvent) -> Option<Act>,
}

impl ElementKind for Frame {
    fn name(&self) -> &'static str {
        "own_popup"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(self.clone())
    }
}

impl AnyWidget for Frame {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(frame) = element.downcast_ref::<Frame>() else { return };
        if frame.name != self.name {
            cx.accessibility_changed();
        }
        *self = frame.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.measure(0, room);
        cx.place(0, Point::new(0.0, 0.0), size);
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Key(key) = event else { return Handled::No };
        let Some(act) = (self.keys)(key) else { return Handled::No };
        cx.send(act);
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(self.name.clone());
    }
}
