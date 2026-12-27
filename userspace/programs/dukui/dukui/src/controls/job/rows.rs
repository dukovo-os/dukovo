// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What gives the jobs of a `job_list` the keyboard. The list is one group
//! whose items are the jobs: Tab goes to a job and on to its buttons, the
//! arrows go from job to job, and Space and Delete do what the job says,
//! also from one of its buttons. The kit's `list` would hide those buttons
//! from the screen reader, whose list items have no parts.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, RoundedRect, Size};

use crate::access::{self, Role};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, UpdateCx,
};

/// How far inside a job its focus ring is, and how round it is: jobs lie
/// edge to edge.
const RING: f64 = 2.0;

/// The keys of one job beside the arrows.
#[derive(Clone, Default)]
pub(super) struct Keys {
    pub(super) space: Option<Act>,
    pub(super) delete: Option<Act>,
    /// What an arrow sends as well: the group takes the keyboard on.
    pub(super) arrows: Option<Act>,
}

/// The group of `jobs`, one under another.
pub(super) fn group<C>(jobs: Element<C>) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(Group)), vec![jobs], false)
}

/// The item of the job called `name`, around its `content`.
pub(super) fn item<C>(name: Text, keys: Keys, content: Element<C>) -> Element<C> {
    let item = Item { name, keys };
    Element::new(Kind::Widget(Rc::new(item)), vec![content], false).own_focus_ring()
}

struct Group;

impl ElementKind for Group {
    fn name(&self) -> &'static str {
        "job_list"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(GroupWidget)
    }
}

struct GroupWidget;

impl AnyWidget for GroupWidget {
    fn update(&mut self, _element: &dyn ElementKind, _cx: &mut UpdateCx<'_>) {}

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        whole(cx, room)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        Focus::Group
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

#[derive(Clone)]
struct Item {
    name: Text,
    keys: Keys,
}

impl ElementKind for Item {
    fn name(&self) -> &'static str {
        "job"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ItemWidget(self.clone()))
    }
}

struct ItemWidget(Item);

impl ItemWidget {
    /// What `key` does to the job.
    fn act(&self, key: &KeyEvent) -> Option<&Act> {
        let held = key.modifiers();
        if key.phase() != KeyPhase::Down || held.control || held.shift || held.alt || held.logo {
            return None;
        }
        match key.key() {
            Key::Named(Named::Space) => self.0.keys.space.as_ref(),
            Key::Named(Named::Delete) => self.0.keys.delete.as_ref(),
            _ => None,
        }
    }
}

impl AnyWidget for ItemWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(item) = element.downcast_ref::<Item>() else { return };
        if item.name != self.0.name {
            cx.accessibility_changed();
        }
        self.0 = item.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        whole(cx, room)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
        if cx.ringed() {
            let ring = RoundedRect::new(cx.bounds().inset(RING), RING);
            cx.focus_ring(painter, &ring);
        }
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn leaves_touches(&self) -> bool {
        true
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Key(key) = event else { return Handled::No };
        if key.phase() != KeyPhase::Up && matches!(key.key(), Key::Named(Named::Up | Named::Down)) {
            self.0.keys.arrows.iter().for_each(|act| cx.send(act.clone()));
            return Handled::No;
        }
        let Some(act) = self.act(key).cloned() else { return Handled::No };
        cx.send(act);
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(self.0.name.clone());
    }
}

/// Lays the one child out over the whole of the widget.
fn whole(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
    let size = cx.measure(0, room);
    cx.place(0, Point::new(0.0, 0.0), size);
    size
}
