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
//!
//! A recording of the app (section 24.4) keeps what the elements without an
//! id have too, for it is played at once, most often by the next build of
//! the app: such a one is known by its way from the window's root, each step
//! the kind of the element and which of that kind among its siblings, as the
//! next view would match it.

use std::fmt::Write as _;

use super::WindowTree;
use super::focus::find_serial;
use crate::collection;
use crate::keep::{Kept, LONGEST_NAME, Place, name_of};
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

/// The first character of the name of an element without an id, which no
/// other name has.
const UNNAMED: char = '@';

/// How the elements are walked.
#[derive(Default)]
struct Walk {
    /// The keys around the element.
    keys: Vec<ElementKey>,
    /// The way to it, while those without an id are visited too.
    way: Option<String>,
}

impl Walk {
    /// A walk to each element with an id, and to `every` other.
    fn to(every: bool) -> Walk {
        Walk { keys: Vec::new(), way: every.then(|| UNNAMED.to_string()) }
    }

    /// The name of `node`, which the walk is at.
    fn name(&self, node: &Retained) -> Option<String> {
        match node.id() {
            Some(id) => name(id, &self.keys),
            None => self.way.clone().filter(|way| way.len() <= LONGEST_NAME),
        }
    }
}

/// Calls `visit` with each node in `node` that has an `.id(..)`, or with
/// every one, as `walk` says, which gives its name. The ones its page
/// stacks keep out of the view are among them.
fn each(node: &mut Retained, walk: &mut Walk, visit: &mut dyn FnMut(&mut Retained, &Walk)) {
    let key = node.key().cloned();
    let keyed = key.is_some();
    walk.keys.extend(key);
    if node.id().is_some() || walk.way.is_some() {
        visit(node, walk);
    }
    let mut kinds: Vec<(&str, usize)> = Vec::new();
    for child in &mut node.children {
        let long = walk.way.as_ref().map(String::len);
        if let Some(way) = &mut walk.way {
            let seen = match kinds.iter_mut().find(|(kind, _)| *kind == child.name) {
                Some((_, seen)) => seen,
                None => &mut kinds.push_mut((child.name, 0)).1,
            };
            let _ = write!(way, "/{}{seen}", child.name);
            *seen += 1;
        }
        each(child, walk, visit);
        if let (Some(way), Some(long)) = (&mut walk.way, long) {
            way.truncate(long);
        }
    }
    // What is out of the view has no way to it, and is known by its id alone.
    let way = walk.way.take();
    for stashed in &mut node.stash {
        each(&mut stashed.node, walk, visit);
    }
    walk.way = way;
    if keyed {
        walk.keys.pop();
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
        let every = self.returning.is_of_every_element();
        let waiting = &mut self.returning.elements;
        let Some(root) = self.root.as_mut().filter(|_| !waiting.is_empty()) else { return };
        let is_first_view = root.serial >= made_from;
        each(root, &mut Walk::to(every), &mut |node, walk| {
            if node.serial < made_from {
                return;
            }
            let Some(kept) = walk.name(node).and_then(|name| waiting.remove(&name)) else { return };
            if let Some(widget) = &mut node.state
                && (is_first_view || !widget.opens_anew())
            {
                widget.take_kept(&kept);
            }
            if let Some(list) = collection::table_list(node).and_then(|list| list.state.as_mut()) {
                list.take_kept(&kept);
            }
        });
    }

    /// What the window's elements with an id keep now, and which has the
    /// focus.
    pub(crate) fn place(&mut self) -> Place {
        self.kept_place(false)
    }

    /// What all the window's elements keep now, and which has the focus,
    /// for the app's recording.
    pub(crate) fn exact_place(&mut self) -> Place {
        self.kept_place(true)
    }

    fn kept_place(&mut self, every: bool) -> Place {
        let mut place = self.returning.clone();
        if !every {
            // The app's files are for a view that may be another by then.
            place.elements.retain(|name, _| !name.starts_with(UNNAMED));
        }
        let focused = self.focused_serials();
        let Some(root) = &mut self.root else { return place };
        let mut focus = None;
        each(root, &mut Walk::to(every), &mut |node, walk| {
            let holds_focus = focused.contains(&node.serial);
            let kept = kept_of(node);
            if kept.is_none() && !holds_focus {
                return;
            }
            let Some(name) = walk.name(node) else { return };
            if let Some(kept) = kept {
                place.keep(&name, &kept);
            }
            // The deepest element around the focus that has a name comes last.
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
    /// element that held it, as soon as that shows one.
    pub(super) fn returning_focus(&mut self) -> Option<Vec<usize>> {
        let wanted = self.returning.focus.clone()?;
        let mut serial = None;
        let mut walk = Walk::to(wanted.starts_with(UNNAMED));
        each(self.root.as_mut()?, &mut walk, &mut |node, walk| {
            if serial.is_none() && walk.name(node).as_ref() == Some(&wanted) {
                serial = Some(node.serial);
            }
        });
        let path = find_serial(self.root.as_ref()?, serial?)?;
        let stop = self.stop_within(&path)?;
        self.returning.focus = None;
        Some(stop)
    }
}

impl Place {
    /// Whether it has what elements without an id keep.
    fn is_of_every_element(&self) -> bool {
        self.elements.keys().any(|name| name.starts_with(UNNAMED))
    }
}
