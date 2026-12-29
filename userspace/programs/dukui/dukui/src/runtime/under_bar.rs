// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the messages about a document stand: under the menus and the command
//! bar of the app's view with no gap, over what the app shows below. An earlier
//! version shows as the same view without those bars.
//!
//! The bar is the app's and the message is DukUI's, which holds the app's
//! component as a part ([`crate::document`]). So the holder gives the message
//! to the element that shows the part, and it is put in its place as the
//! window's tree is made of its components' views.

use std::any::TypeId;
use std::rc::Rc;

use super::chooser::part_node;
use crate::element::{Element, IntoElement, Kind, Node};
use crate::ids::InstanceId;
use crate::layout::{Arrangement, Length, arrange};

/// `view` with `message`, of the view of `holder`, under its bars, or above it
/// all when it has none. The tree has the same shape whether the message is
/// empty or not, so that what the person types in stays as it is when one
/// comes. A document that opens has the focus in what the app shows, and in the
/// bar and the message only if nothing there takes it.
pub(super) fn under_bar(view: Rc<Node>, message: Rc<Node>, holder: InstanceId) -> Rc<Node> {
    let is_empty = matches!(message.kind, Kind::Empty) && message.children.is_empty();
    // An empty element takes no room in a column, and no gap beside it.
    let message = if is_empty {
        message
    } else {
        part_node(holder, "message", TypeId::of::<()>(), Element::from_rc(message)).node
    };
    let under = |above: Rc<Node>, below: Rc<Node>| {
        let both = [Element::<()>::from_rc(above), Element::from_rc(below)];
        arrange(Arrangement::Col, both).spacing(0.0)
    };
    let focused_last = |element: Element<()>| element.modified(|m| m.focused_last = true).node;
    // The two are one child of the app's column, whose gaps are the app's.
    let into = |children: &mut Vec<Rc<Node>>, bars: usize| {
        let last = &mut children[bars - 1];
        *last = focused_last(under(Rc::clone(last), Rc::clone(&message)).width(Length::Fill));
    };
    changed(&view, &into).unwrap_or_else(|| {
        let below = Element::<()>::new(Kind::Empty, vec![Element::from_rc(view)], false)
            .width(Length::Fill)
            .height(Length::Fill);
        under(focused_last(Element::from_rc(Rc::clone(&message))), below.node).node
    })
}

/// `view` without the bars at its top.
pub(super) fn without_bar(view: Rc<Node>) -> Rc<Node> {
    changed(&view, &|children, bars| drop(children.drain(..bars))).unwrap_or(view)
}

/// `node` with `change` made to the children of the column that begins with
/// the bars at its top, if it has any there. `change` hears how many.
fn changed(node: &Rc<Node>, change: &dyn Fn(&mut Vec<Rc<Node>>, usize)) -> Option<Rc<Node>> {
    let is_column = matches!(&node.kind, Kind::Widget(kind) if kind.name() == "col");
    let first = node.children.first()?;
    let bars = node.children.iter().take_while(|child| is_bar(child)).count();
    let children = if is_column && bars > 0 {
        let mut children = node.children.clone();
        change(&mut children, bars);
        children
    } else if is_column || node.children.len() == 1 {
        let mut children = node.children.clone();
        *children.first_mut()? = changed(first, change)?;
        children
    } else {
        return None;
    };
    Some(Rc::new(Node { children, ..Node::clone(node) }))
}

/// Whether `node` is a menu bar or a command bar, or a part whose view is one.
fn is_bar(node: &Node) -> bool {
    match &node.kind {
        Kind::Widget(kind) => matches!(kind.name(), "menu_bar" | "command_bar"),
        Kind::Part(_) => node.children.first().is_some_and(|view| is_bar(view)),
        Kind::Empty => false,
    }
}
