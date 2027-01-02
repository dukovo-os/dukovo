// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The children a list keeps after its rows for what sits beside them: the
//! menu of its scroll bar's marks, the strip of its sections' names, and
//! the label that shows while the thumb is dragged (sections 11.6 and
//! 13.1).
//!
//! The list's layout places them, found by the [`Part`] their element
//! carries as layout data, and paints them into the window's scene, not
//! into the rows' scroll layer. The reader reads the menu's items and the
//! strip's links; a press on either does what the list does for it, by
//! the [`Jump`] it leaves in the cell the list shares.

use std::any::Any;
use std::cell::Cell;
use std::rc::Rc;

use crate::Text;
use crate::access::{self, Action, Role};
use crate::element::{Act, ElementKind, Kind, MadeAt, Node};
use crate::key::ElementKey;
use crate::layout::{Point, RoundedRect, Size};
use crate::modifiers::{LayoutData, Modifiers};
use crate::render::{Painter, StrokeStyle};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, UpdateCx,
};
use dukui_platform::{Key, Named};
use dukui_tokens::Token;

/// Which of the list's parts a child is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    /// The reader's menu of the scroll bar's marks.
    Menu,
    /// The strip of the sections' names.
    Strip,
    /// The label of the place the thumb is dragged to.
    Label,
    /// The word the person types to find an item.
    Word,
    /// Why the name being given to an item is refused, under its field.
    Refusal,
    /// How many items came at the end the list follows.
    News,
}

impl Part {
    /// Whether the part is drawn over the rows, as big as its words.
    pub(crate) fn floats(self) -> bool {
        matches!(self, Part::Label | Part::Word | Part::Refusal | Part::News)
    }
}

/// What a menu item or a link asks of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Jump {
    /// Scroll to the mark at this index of the marks the app gave.
    Mark(usize),
    /// Scroll to the header of this section.
    Section(usize),
    /// Scroll to the end where items came.
    News,
}

/// Where a menu item or a link leaves its [`Jump`] for the list's next
/// layout.
pub(crate) type Jumps = Rc<Cell<Option<Jump>>>;

/// How a group of parts arranges its children.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Arrangement {
    /// Each child fills the group, as the items of a menu that has no
    /// place of its own on screen do.
    Stacked,
    /// The children take equal parts of the group's height, first at the
    /// top.
    Slots,
}

/// A part's node, keyed by `key`, with `children`.
fn node(
    kind: impl ElementKind,
    part: Option<Part>,
    key: ElementKey,
    children: Vec<Rc<Node>>,
) -> Rc<Node> {
    let modifiers = Modifiers {
        layout_data: part.map(|part| LayoutData(Rc::new(part))),
        ..Modifiers::default()
    };
    Rc::new(Node {
        kind: Kind::Widget(Rc::new(kind)),
        key: Some(key),
        name: None,
        offers: Vec::new(),
        models: Vec::new(),
        modifiers: Rc::new(modifiers),
        made: children.first().map_or_else(MadeAt::here, |child| child.made),
        children,
        from_iterator: false,
    })
}

/// The part `part`, drawn by `kind` around `children`.
pub(crate) fn part_node(kind: impl ElementKind, part: Part, children: Vec<Rc<Node>>) -> Rc<Node> {
    node(kind, Some(part), ElementKey::new(part), children)
}

/// A group of `children`, read by the screen reader as a `role` named
/// `name`: the part `part` of the list.
pub(crate) fn group(
    part: Part,
    role: Role,
    name: Text,
    arrangement: Arrangement,
    children: Vec<Rc<Node>>,
) -> Rc<Node> {
    node(GroupKind { role, name, arrangement }, Some(part), ElementKey::new(part), children)
}

/// An item of the group `part`, keyed by `at`: what `jump` says when the
/// reader or the keyboard picks it, and the command `act` it sends.
/// `drawn` is what shows in it, if anything; a link takes a stop of Tab's.
pub(crate) fn pick(item: Pick, at: usize, drawn: Option<Rc<Node>>) -> Rc<Node> {
    node(item, None, ElementKey::new(("pick", at)), drawn.into_iter().collect())
}

/// The label of the place the thumb is dragged to, around its `text`.
pub(crate) fn label(part: Part, text: Rc<Node>) -> Rc<Node> {
    node(
        LabelKind { refuses: part == Part::Refusal },
        Some(part),
        ElementKey::new(part),
        vec![text],
    )
}

/// A group of parts.
#[derive(Clone)]
struct GroupKind {
    role: Role,
    name: Text,
    arrangement: Arrangement,
}

impl ElementKind for GroupKind {
    fn name(&self) -> &'static str {
        "list_part"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(GroupWidget { kind: self.clone() })
    }
}

struct GroupWidget {
    kind: GroupKind,
}

impl AnyWidget for GroupWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<GroupKind>() {
            self.kind = kind.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(room.max);
        let count = cx.len().max(1);
        let slot = match self.kind.arrangement {
            Arrangement::Stacked => size,
            Arrangement::Slots => Size::new(size.width, size.height / count as f64),
        };
        for child in 0..cx.len() {
            let y = match self.kind.arrangement {
                Arrangement::Stacked => 0.0,
                Arrangement::Slots => slot.height * child as f64,
            };
            cx.measure(child, Constraints::tight(slot));
            cx.place(child, Point::new(0.0, y), slot);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(self.kind.role);
        node.set_name(self.kind.name.clone());
    }
}

/// A menu item or a link that picks a place in the list.
#[derive(Clone)]
pub(crate) struct Pick {
    pub(crate) role: Role,
    pub(crate) name: Text,
    pub(crate) jump: Jump,
    pub(crate) jumps: Jumps,
    /// The command the pick sends, after the list scrolls: a mark's own.
    pub(crate) act: Option<Act>,
}

impl ElementKind for Pick {
    fn name(&self) -> &'static str {
        "list_pick"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PickWidget { kind: self.clone() })
    }
}

struct PickWidget {
    kind: Pick,
}

impl PickWidget {
    /// Asks the list to scroll where the pick says, and sends its command.
    fn pick(&self, cx: &mut EventCx<'_>) -> Handled {
        self.kind.jumps.set(Some(self.kind.jump));
        if let Some(act) = &self.kind.act {
            cx.send(act.clone());
        }
        cx.relayout();
        Handled::Yes
    }
}

impl AnyWidget for PickWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<Pick>() {
            self.kind = kind.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(room.max);
        if cx.len() > 0 {
            let drawn = cx.measure(0, Constraints::loose(size));
            let origin =
                Point::new((size.width - drawn.width) / 2.0, (size.height - drawn.height) / 2.0);
            cx.place(0, origin, drawn);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        if self.kind.role == Role::Link { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Key(key)
                if key.phase() == KeyPhase::Down
                    && matches!(key.key(), Key::Named(Named::Enter | Named::Space)) =>
            {
                self.pick(cx)
            }
            Event::Action(Action::Default) => self.pick(cx),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(self.kind.role);
        node.set_name(self.kind.name.clone());
        node.add_action(Action::Default);
    }
}

/// The label of the thumb's place.
#[derive(Clone, Copy)]
struct LabelKind {
    /// Whether it says why something is refused.
    refuses: bool,
}

impl ElementKind for LabelKind {
    fn name(&self) -> &'static str {
        "list_label"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(LabelWidget { kind: *self })
    }
}

/// The room around the label's text.
const LABEL_PADDING: (f64, f64) = (8.0, 4.0);

/// The radius of the corners of the reason a name is refused, whose words
/// may take several lines.
const REFUSAL_RADIUS: f64 = 4.0;

struct LabelWidget {
    kind: LabelKind,
}

impl AnyWidget for LabelWidget {
    fn update(&mut self, _element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let (across, down) = LABEL_PADDING;
        let inner = room.deflate(2.0 * across, 2.0 * down);
        let text = cx.measure(0, Constraints::loose(inner.max));
        cx.place(0, Point::new(across, down), text);
        room.fit(Size::new(text.width + 2.0 * across, text.height + 2.0 * down))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        // Its line stands inside its bounds, which a layer of it is cut to.
        let (radius, line) = if self.kind.refuses {
            (REFUSAL_RADIUS, Token::Bad)
        } else {
            (bounds.height() / 2.0, Token::Border)
        };
        let bubble = RoundedRect::new(bounds.inset(0.5), radius);
        painter.fill(&bubble, cx.color(Token::Pane));
        painter.stroke(&bubble, cx.color(line), &StrokeStyle::new(1.0));
        cx.paint_children(painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}
