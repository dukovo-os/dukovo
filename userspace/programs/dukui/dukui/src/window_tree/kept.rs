// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window's widgets keep for its next run (section 21.2 of the
//! design): read from every named element as the window is saved, and given
//! back to each as it first shows.
//!
//! An element's name is the text of its `.id(..)`, after those of the keys
//! around it: two pages of one kind in a page stack, and two rows of a
//! list, hold elements of the same ids. What no element has taken yet,
//! such as that of a page not gone back to, is saved again as it was.

use super::WindowTree;
use super::focus::find_serial;
use crate::collection;
use crate::keep::{Kept, Place, name_of};
use crate::key::ElementKey;
use crate::reconcile::{Retained, coming_serial};

/// The name of the element with the id `id` within the elements keyed
/// `keys`, or none for one too long to keep.
fn name(id: &ElementKey, keys: &[ElementKey]) -> Option<String> {
    if keys.is_empty() {
        return name_of(id);
    }
    let names: Option<Vec<String>> = keys.iter().chain([id]).map(name_of).collect();
    Some(names?.join(" / "))
}

/// Calls `visit` with each node in `node` that has an `.id(..)`, the ones
/// its page stacks keep out of the view among them, its id, and the keys
/// around it.
fn each_named(
    node: &mut Retained,
    keys: &mut Vec<ElementKey>,
    visit: &mut dyn FnMut(&mut Retained, &ElementKey, &[ElementKey]),
) {
    let key = node.key().cloned();
    let keyed = key.is_some();
    keys.extend(key);
    if let Some(id) = node.id().cloned() {
        visit(node, &id, keys);
    }
    for child in &mut node.children {
        each_named(child, keys, visit);
    }
    for stashed in &mut node.stash {
        each_named(&mut stashed.node, keys, visit);
    }
    if keyed {
        keys.pop();
    }
}

/// What the widget of `node` keeps, with the rows of the list a table
/// holds, which has no name of its own.
fn kept_of(node: &mut Retained) -> Option<Kept> {
    let own = node.state.as_ref()?.kept();
    let rows = collection::table_list(node).and_then(|list| list.state.as_ref()?.kept()?.rows);
    match (own, rows) {
        (own, None) => own,
        (own, rows) => Some(Kept { rows, ..own.unwrap_or_default() }),
    }
}

impl WindowTree {
    /// Has the window's elements take up `place` as each first shows.
    pub(crate) fn return_to(&mut self, place: Place) {
        self.returning = place;
    }

    /// Gives the named elements made since the last call what waits for
    /// them, once.
    pub(super) fn give_kept(&mut self) {
        let made_from = std::mem::replace(&mut self.given_to, coming_serial());
        let waiting = &mut self.returning.elements;
        let Some(root) = self.root.as_mut().filter(|_| !waiting.is_empty()) else { return };
        each_named(root, &mut Vec::new(), &mut |node, id, keys| {
            if node.serial < made_from {
                return;
            }
            let Some(kept) = name(id, keys).and_then(|name| waiting.remove(&name)) else { return };
            if let Some(widget) = &mut node.state {
                widget.take_kept(&kept);
            }
            if let Some(list) = collection::table_list(node).and_then(|list| list.state.as_mut()) {
                list.take_kept(&kept);
            }
        });
    }

    /// What the window's elements keep now, and which has the focus.
    pub(crate) fn place(&mut self) -> Place {
        let mut place = self.returning.clone();
        let focused = self.focused_serials();
        let Some(root) = &mut self.root else { return place };
        let mut focus = None;
        each_named(root, &mut Vec::new(), &mut |node, id, keys| {
            let holds_focus = focused.contains(&node.serial);
            let kept = kept_of(node);
            if kept.is_none() && !holds_focus {
                return;
            }
            let Some(name) = name(id, keys) else { return };
            if let Some(kept) = kept {
                place.keep(&name, &kept);
            }
            // The deepest named element around the focus comes last.
            if holds_focus {
                focus = Some(name);
            }
        });
        if !focused.is_empty() {
            place.focus = focus;
        }
        place
    }

    /// The serials of the focused node and of those around it.
    fn focused_serials(&self) -> Vec<u64> {
        let (Some(root), Some(path)) = (&self.root, self.focus()) else { return Vec::new() };
        let mut node = root;
        let mut serials = vec![node.serial];
        for &index in path {
            let Some(child) = node.children.get(index) else { break };
            node = child;
            serials.push(node.serial);
        }
        serials
    }

    /// Where the focus was in the last run, once: the first stop in the
    /// element that held it, if that shows one.
    pub(super) fn returning_focus(&mut self) -> Option<Vec<usize>> {
        let wanted = self.returning.focus.take()?;
        let mut serial = None;
        each_named(self.root.as_mut()?, &mut Vec::new(), &mut |node, id, keys| {
            if serial.is_none() && name(id, keys).as_ref() == Some(&wanted) {
                serial = Some(node.serial);
            }
        });
        let path = find_serial(self.root.as_ref()?, serial?)?;
        self.stop_within(&path)
    }
}
