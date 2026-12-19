// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window's accessibility nodes (section 17.1 of the design): each
//! widget's [`Node`], with what its element's modifiers add, its bounds on
//! the screen after every transform, and its children.
//!
//! A node with no role is not read by itself: its children take its place
//! in its parent, so the columns and rows that only arrange things are not
//! read. A group read as one keeps its parts' names, joined, as its own,
//! and drops its parts; the commands its parts offer, and the controls in
//! it, are offered as its own named commands (section 17.2), which the
//! window tree runs on the part. Children the last layout did not place
//! are not in the tree. The AccessKit adapter (`adapter`) reads what this gives, and
//! joins a group's parts' names once it has formatted them in the
//! person's language.
//!
//! A widget's node takes a number the first time it is described, which
//! it keeps while it lives (`Retained::access_id`): the reader names a
//! node by it.

use dukui_render::geometry::{self, Point, Rect};

use crate::Text;
use crate::access::{Action, Node, Role};
use crate::command::label_message;
use crate::element::Act;
use crate::reconcile::Retained;
use crate::widget::AccessCx;

/// One node of the tree, with its place in the window's tree.
#[derive(Clone)]
pub(crate) struct AccessNode {
    /// The number the reader knows it by.
    pub(crate) id: u32,
    /// The child indexes from the root to the node.
    pub(crate) path: Vec<usize>,
    pub(crate) node: Node,
    /// Its bounds in the window's points, after every transform.
    pub(crate) bounds: Rect,
    /// The commands its element offers, which the reader runs by name.
    pub(crate) offers: Vec<Act>,
    /// The command its widget sends when it is pressed.
    pub(crate) sends: Option<Act>,
    pub(crate) children: Vec<AccessNode>,
}

/// The numbers a window gives its widgets' nodes, in turn.
#[derive(Debug)]
pub(crate) struct Numbers {
    next: u32,
}

impl Numbers {
    /// The number of the window's own node, which no widget's takes.
    pub(crate) const WINDOW: u32 = 1;

    /// Past this many, a window numbers its widgets anew from the start:
    /// one pass numbers no more widgets than a window holds, far fewer
    /// than the half of the numbers left.
    const MOST: u32 = u32::MAX / 2;

    /// The numbers of a window none of whose widgets has one yet.
    pub(crate) fn new() -> Numbers {
        Numbers { next: Numbers::WINDOW + 1 }
    }

    /// Whether the numbers are spent, and the window's widgets are to be
    /// numbered anew.
    pub(crate) fn spent(&self) -> bool {
        self.next > Numbers::MOST
    }

    /// Numbers that are spent, so the next pass numbers the widgets anew.
    #[cfg(test)]
    pub(crate) fn spent_for_tests() -> Numbers {
        Numbers { next: Numbers::MOST + 1 }
    }

    fn take(&mut self) -> u32 {
        let number = self.next;
        self.next += 1;
        number
    }
}

/// The nodes `node` gives its parent: its own, or its children's in its
/// place. `to_window` takes logical pixels in `node`'s parent's space to
/// the window's points; a node described for the first time takes a
/// number of `numbers`.
pub(crate) fn describe(
    node: &mut Retained,
    to_window: geometry::Transform,
    path: &mut Vec<usize>,
    numbers: &mut Numbers,
    out: &mut Vec<AccessNode>,
) {
    let own = node.transform.map_or(to_window, |transform| transform.then(&to_window));
    let inner = node.turn.map_or(own, |turn| turn.then(&own));
    let mut children = Vec::new();
    for (index, child) in node.children.iter_mut().enumerate() {
        if child.laid.placed {
            path.push(index);
            describe(child, inner, path, numbers, &mut children);
            path.pop();
        }
    }
    let mut written = Node::default();
    if let Some(widget) = &node.state {
        widget.accessibility(&AccessCx { bounds: node.content }, &mut written);
    }
    for run in written.text_runs_mut() {
        run.rect = bounds(inner, run.rect);
    }
    let modifiers = &node.modifiers;
    if let Some(name) = &modifiers.accessible_name {
        written.set_name(name.clone());
    }
    if let Some(description) = &modifiers.description {
        written.set_description(description.clone());
    }
    if let Some(level) = modifiers.heading_level {
        written.set_heading_level(level);
    }
    if modifiers.read_as_one {
        if written.role().is_none() {
            written.set_role(Role::Group);
        }
        if written.name().is_none() {
            written.set_parts(names(&children));
        }
        offer_parts(&children, &mut written);
        children.clear();
    }
    if written.reads_content() {
        written.set_value_parts(names(&children));
        children.clear();
    }
    if written.role().is_none() {
        out.append(&mut children);
        return;
    }
    out.push(AccessNode {
        id: *node.access_id.get_or_insert_with(|| numbers.take()),
        path: path.clone(),
        node: written,
        bounds: bounds(own, node.place),
        offers: node.offers.clone(),
        sends: node.sends.clone(),
        children,
    });
}

/// Offers on `group` what `parts` and the nodes below them offer: their
/// elements' commands and their own named ones, and each control that
/// takes a press, named as the part is.
fn offer_parts(parts: &[AccessNode], group: &mut Node) {
    for part in parts {
        for offer in &part.offers {
            group.add_command(offer.command.id(), label_message(&*offer.command));
        }
        for (id, label) in part.node.commands() {
            group.add_command(id.clone(), label.clone());
        }
        if let Some(act) =
            part.sends.as_ref().filter(|_| part.node.actions().contains(&Action::Default))
        {
            let name = part.node.name().cloned();
            group.add_command(
                act.command.id(),
                name.unwrap_or_else(|| label_message(&*act.command)),
            );
        }
        offer_parts(&part.children, group);
    }
}

/// Takes the numbers of the nodes of `node`'s subtree, so the next pass
/// numbers them anew.
pub(crate) fn forget_numbers(node: &mut Retained) {
    node.access_id = None;
    node.children.iter_mut().for_each(forget_numbers);
}

/// The names of `nodes` and the nodes below them, in reading order.
fn names(nodes: &[AccessNode]) -> Vec<Text> {
    let mut names = Vec::new();
    for node in nodes {
        names.extend(node.node.name().cloned());
        names.extend(self::names(&node.children));
    }
    names
}

/// The smallest rectangle in the window holding `place` moved by
/// `to_window`.
pub(crate) fn bounds(to_window: geometry::Transform, place: Rect) -> Rect {
    let corners = [
        Point::new(place.left(), place.top()),
        Point::new(place.right(), place.top()),
        Point::new(place.right(), place.bottom()),
        Point::new(place.left(), place.bottom()),
    ]
    .map(|corner| to_window.apply(corner));
    let [first, rest @ ..] = corners;
    rest.iter().fold(Rect::new(first, geometry::Size::default()), |rect, corner| {
        rect.union(&Rect::new(*corner, geometry::Size::default()))
    })
}
