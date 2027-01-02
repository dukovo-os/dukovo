// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is around the parts of a merge editor: the keys that answer a place and
//! go from one to the next wherever in it the keyboard is, and what the screen
//! reader is told when a place is answered or another one is gone to. Around one
//! part it is a stop of F6.
//!
//! What the sides and the result do themselves with a key never comes here.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::Key;
use dukui_render::geometry::{Point, Size};

use super::Sends;
use super::words::{Names, place_in_words};
use crate::access::{self, Role};
use crate::controls::PastEnd;
use crate::controls::look::Shown;
use crate::element::{Act, Element, ElementKind, Kind};
use crate::merging::{Answer, MergeDraft, MergeEdit, Standing};
use crate::render::Painter;
use crate::standard::Standard;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Env;
use crate::{CommandState, Text};

/// What goes on past the last place or the first.
pub(super) type GoesOn = Rc<dyn Fn(PastEnd) -> Act>;

/// The whole editor.
#[derive(Clone)]
pub(super) struct FrameKind {
    pub(super) draft: MergeDraft,
    pub(super) names: Names,
    pub(super) name: Option<Text>,
    pub(super) sends: Sends,
    pub(super) past_end: Option<GoesOn>,
}

impl ElementKind for FrameKind {
    fn name(&self) -> &'static str {
        "merge_editor"
    }

    fn sends(&self) -> Vec<Act> {
        let past = self.past_end.iter();
        let past = past.flat_map(|make| [PastEnd::Previous, PastEnd::Next].map(|end| make(end)));
        past.chain([(self.sends)(MergeEdit::show_before(false))]).collect()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Frame { can: can(self, cx.env), kind: self.clone() })
    }
}

fn can(kind: &FrameKind, env: &Env) -> Shown {
    Shown::of(env, &(kind.sends)(MergeEdit::show_before(false)))
}

struct Frame {
    kind: FrameKind,
    can: Shown,
}

impl Frame {
    /// What a key with Ctrl answers, the same on every keyboard: the digits.
    fn answer(key: &KeyEvent) -> Option<Answer> {
        let held = key.modifiers();
        if !held.control || held.alt || held.shift || held.logo {
            return None;
        }
        let Key::Character(typed) = key.key() else { return None };
        match typed.as_str() {
            "1" => Some(Answer::One),
            "2" => Some(Answer::Other),
            "3" => Some(Answer::Both { one_first: true }),
            "0" => Some(Answer::Neither),
            _ => None,
        }
    }

    fn send(&self, cx: &mut EventCx<'_>, act: Act) {
        if self.can.available {
            cx.send(act);
        } else if let Some(reason) = &self.can.reason {
            cx.announce(reason.clone());
        }
    }

    fn go_on(&self, cx: &mut EventCx<'_>, forward: bool) {
        if let Some(next) = self.kind.draft.next_place(forward) {
            self.send(cx, (self.kind.sends)(MergeEdit::go_to(next)));
            return;
        }
        let end = if forward { PastEnd::Next } else { PastEnd::Previous };
        match &self.kind.past_end {
            Some(make) => cx.send(make(end)),
            None => cx.announce(Text::message(match end {
                PastEnd::Next => "dukui-merge-last-place",
                PastEnd::Previous => "dukui-merge-first-place",
            })),
        }
    }

    /// What to tell of the change from `before`: where the person is if they went
    /// somewhere else, and what a place has if it is another answer.
    fn news(&self, before: &MergeDraft) -> Option<Text> {
        let draft = &self.kind.draft;
        if !before.is_of(draft) {
            return None;
        }
        let region = draft.at()?;
        let place = draft.place_at(region);
        let state = |draft: &MergeDraft| draft.place_at(region).map(|place| place.state.clone());
        let count = draft.places().count();
        if state(before) != state(draft) {
            let Some(place) = place else { return Some(self.kind.names.over(draft, region)) };
            let open = draft.open();
            let words = match self.kind.names.how(draft, region) {
                Some(how) if place.standing() != Standing::Open => {
                    Text::message("dukui-merge-answered")
                        .arg("number", place.number)
                        .arg("how", how)
                }
                _ => place_in_words(&place, count),
            };
            return Some(Text::message("dukui-merge-news").arg("words", words).arg("open", open));
        }
        (before.at() != draft.at()).then(|| self.kind.names.over(draft, region))
    }
}

impl AnyWidget for Frame {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<FrameKind>() else { return };
        let before = std::mem::replace(&mut self.kind, kind.clone());
        self.can = can(&self.kind, cx.env);
        if let Some(news) = self.news(&before.draft) {
            cx.announce(news);
        }
        if before.name != self.kind.name || !before.draft.is(&self.kind.draft) {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        fill(cx, room)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Key(key) if key.phase() == KeyPhase::Down => {
                let Some(answer) = Frame::answer(key) else { return Handled::No };
                match self.kind.draft.here() {
                    Some(place) => {
                        self.send(cx, (self.kind.sends)(MergeEdit::answer(place.region, answer)));
                    }
                    None => cx.announce(Text::message("dukui-merge-no-place-here")),
                }
                Handled::Yes
            }
            Event::Standard(Standard::NextChange) => {
                self.go_on(cx, true);
                Handled::Yes
            }
            Event::Standard(Standard::PreviousChange) => {
                self.go_on(cx, false);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        let has_places = self.kind.draft.places().next().is_some();
        let state = if has_places || self.kind.past_end.is_some() {
            CommandState::available()
        } else {
            CommandState::unavailable(Text::message("dukui-merge-no-places"))
        };
        vec![(Standard::NextChange, state.clone()), (Standard::PreviousChange, state)]
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        if let Some(name) = &self.kind.name {
            node.set_name(name.clone());
        }
        let (open, look_over) = (self.kind.draft.open(), self.kind.draft.to_look_over());
        node.set_description(
            Text::message("dukui-merge-count").arg("open", open).arg("look-over", look_over),
        );
    }
}

/// Lays the one child out in all of `room`.
fn fill(cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
    if cx.len() == 0 {
        return room.fit(Size::default());
    }
    let size = cx.measure(0, room);
    cx.place(0, Point::default(), size);
    size
}

/// Makes `content` a stop of F6, which the reader calls `name`.
pub(super) fn stop<C>(name: Text, content: Element<C>) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(StopKind { name })), vec![content], false)
}

struct StopKind {
    name: Text,
}

impl ElementKind for StopKind {
    fn name(&self) -> &'static str {
        "merge_part"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(Stop { name: self.name.clone() })
    }
}

struct Stop {
    name: Text,
}

impl AnyWidget for Stop {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<StopKind>() else { return };
        if kind.name != self.name {
            self.name = kind.name.clone();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        fill(cx, room)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn region(&self) -> bool {
        true
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(self.name.clone());
    }
}
