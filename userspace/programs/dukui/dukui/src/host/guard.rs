// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guard on what the person presses right after a client's command
//! changed the window (section 43.4 of the design): their Delete or Send
//! never lands on an item that a client put under it.
//!
//! Each such change is kept for [`GUARDED`] as what the window showed
//! before it and after it. Until then,
//!
//! - a press runs a command only where the same control stood before and
//!   held the same command;
//! - a press on a list, a table, a tree or a grid, or on the choices a
//!   control lists over the window, reaches them only where the same item
//!   stood before;
//! - after a client's `view` command, which may have opened or selected
//!   something else, nothing the person uses (a press, a key, what reads
//!   the window to them) runs a command that is neither a `view` command
//!   nor their edit of the control's own value, but for what a list does
//!   with the item they pressed;
//! - the button of the bar at the window's foot does nothing when a client's
//!   command put the bar there.
//!
//! What the person types into a control, every press on what the change left
//! as it was, and what the person has opened since go on.
//!
//! It is also the guard on what they do as a window comes up over another
//! program's ([`Arrival`]), as the desktop's chooser does over the app that
//! asks for a file.

use std::any::Any;
use std::time::Duration;

use dukui_platform::Platform;

use super::keys::{held_by, node_at};
use super::{Common, WindowHost, nanos};
use crate::collection::{EntryKey, ListKind, RowKind};
use crate::command::AnyCommand;
use crate::controls::ChoiceRow;
use crate::element::{Act, ElementKind, Kind, Node};
use crate::key::ElementKey;
use crate::layout::{Point, Rect};
use crate::log;
use crate::window_tree::{NodeRef, WindowTree};

/// How long the person has to see what a client changed: shorter than it
/// takes to read a change and press on purpose, longer than a press that was
/// already on its way.
const GUARDED: u64 = Duration::from_millis(500).as_nanos() as u64;

/// How many changes are kept apart. Of more within [`GUARDED`], as from a
/// client that calls on and on, the last one kept counts for the others too.
const CHANGES_MOST: usize = 8;

/// A window that came up over another program's. What the person types and
/// presses in the first moments was meant for that program, which could have
/// it save or replace a file. So until they had [`GUARDED`] to see the window,
/// no key and no press runs a command, but for their edit of a control's own
/// value and Escape, by which they get back. Each one that came too soon has
/// the time begin again, so that no run of them gets through. The first that
/// did not shows that they are in this window now, and ends the guard.
#[derive(Clone, Copy, Debug, Default)]
struct Arrival {
    /// Until when a key runs nothing, on the guard's clock.
    keys_until: u64,
    /// The same for a press.
    presses_until: u64,
    /// Whether it had the keyboard, for which it may wait long after that.
    had_keyboard: bool,
}

/// What the person used to have a command sent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum By {
    /// The pointer or a finger, which came down at this point of the
    /// window.
    Press(Point),
    Key,
    /// The Escape key.
    Escape,
    /// What reads the window to them, or acts on it for them.
    Reader,
    /// A choice of the list a control shows over the window, which what
    /// they pressed names.
    Choice,
}

/// What the window showed around each change that a client made.
#[derive(Default)]
pub(super) struct Guard {
    /// What the person uses now. The app itself sends too, as a list that
    /// scrolls does, which nothing holds back.
    by: Option<By>,
    changes: Vec<Change>,
    /// Until when the bar's button does nothing, on the guard's clock.
    bar_until: u64,
    /// For a window over another program's.
    arrival: Option<Arrival>,
}

/// One or more batches in which a client's command ran.
struct Change {
    /// When it is over, on the guard's clock.
    until: u64,
    /// A client's `view` command was among those that ran.
    views: bool,
    before: Shown,
    /// None until the window is laid out with what it changed.
    after: Option<Shown>,
}

/// What a window showed that a press may land on.
#[derive(Default)]
struct Shown {
    controls: Vec<Control>,
    items: Vec<Item>,
}

/// A control that held commands.
struct Control {
    node: NodeRef,
    place: Rect,
    acts: Vec<Act>,
}

/// An item, or a section's header, in a list.
struct Item {
    /// The element that showed it, and what it was.
    shown: (NodeRef, EntryKey),
    /// What was in sight of it, so none lies over what is beside the list.
    place: Rect,
}

impl Guard {
    /// The guard of a window that opens over another program's.
    pub(super) fn over_another() -> Guard {
        Guard { arrival: Some(Arrival::default()), ..Guard::default() }
    }

    /// The window drew its first frame.
    pub(super) fn first_drawn(&mut self, now: u64) {
        if let Some(arrival) = &mut self.arrival {
            let until = now.saturating_add(GUARDED);
            (arrival.keys_until, arrival.presses_until) = (until, until);
        }
    }

    /// The keyboard came to the window.
    pub(super) fn keyboard_came(&mut self, now: u64) {
        if let Some(arrival) = &mut self.arrival
            && !std::mem::replace(&mut arrival.had_keyboard, true)
        {
            arrival.keys_until = now.saturating_add(GUARDED);
        }
    }

    /// Whether what the person does now was meant for the program that the
    /// window came up over.
    pub(super) fn came_too_soon(&mut self, now: u64) -> bool {
        let Some(arrival) = &mut self.arrival else { return false };
        let until = match self.by {
            Some(By::Key) => &mut arrival.keys_until,
            Some(By::Press(_) | By::Choice) => &mut arrival.presses_until,
            None | Some(By::Escape | By::Reader) => return false,
        };
        if now < *until {
            *until = now.saturating_add(GUARDED);
            return true;
        }
        self.arrival = None;
        false
    }

    /// The person's input comes by `by` from here on, or theirs is over.
    pub(super) fn arrives(&mut self, by: Option<By>) {
        self.by = by;
    }

    /// `view`, which `tree` shows until now, is replaced after a client's
    /// command ran, a `view` command if `views`.
    pub(super) fn changed(&mut self, tree: &WindowTree, view: &Node, views: bool, now: u64) {
        self.changes.retain(|change| now < change.until);
        let until = now.saturating_add(GUARDED);
        let is_full = self.changes.len() == CHANGES_MOST;
        // What was not laid out yet the person has not seen either.
        if let Some(last) = self.changes.last_mut().filter(|last| is_full || last.after.is_none()) {
            (last.until, last.views, last.after) = (until, last.views || views, None);
            return;
        }
        let before = Shown::of(tree, view);
        self.changes.push(Change { until, views, before, after: None });
    }

    /// `tree` is laid out with `view`.
    pub(super) fn laid_out(&mut self, tree: &WindowTree, view: &Node) {
        if let Some(last) = self.changes.last_mut().filter(|last| last.after.is_none()) {
            last.after = Some(Shown::of(tree, view));
        }
    }

    /// A client's command put up the bar at the window's foot, or changed
    /// what it says.
    pub(super) fn bar_changed(&mut self, now: u64) {
        self.bar_until = now.saturating_add(GUARDED);
    }

    /// Whether the person's press of the bar's button is held back.
    pub(super) fn holds_back_bar(&self, now: u64) -> bool {
        now < self.bar_until
    }

    /// Whether `act`, which the control at `path` of `view` sends as the
    /// person used it, is held back.
    pub(super) fn holds_back(
        &self,
        tree: &WindowTree,
        view: &Node,
        path: &[usize],
        act: &Act,
        now: u64,
    ) -> bool {
        let Some(by) = self.by else { return false };
        // A list's command for a press is about the item pressed, which was
        // let through, and not about the one that is open.
        let names_item = match by {
            By::Key | By::Escape => false,
            By::Choice => true,
            By::Press(_) | By::Reader => {
                node_at(view, path).and_then(kind_of::<ListKind>).is_some()
            }
        };
        if !act.edit && !names_item && self.holds_back_command(&*act.command, now) {
            return true;
        }
        let Some(node) = tree.node_ref(path) else { return false };
        self.changed_in(now, |before, after| {
            // What came to show later is not of this change.
            let Some(is) = after.control(&node) else { return false };
            let Some(was) = before.control(&node) else { return true };
            let elsewhere = matches!(by, By::Press(at) if !was.place.contains(at));
            (elsewhere && was.place != is.place) || (is.holds(act) && !was.holds(act))
        })
    }

    /// Whether `command`, which the person has run by a control that holds
    /// it or without one, is held back because a client's `view` command may
    /// have changed what it acts on.
    pub(super) fn holds_back_command(&self, command: &dyn AnyCommand, now: u64) -> bool {
        self.by.is_some()
            && !command.attributes().view
            && self.changes.iter().any(|change| change.views && now < change.until)
    }

    /// Whether a press that comes down at `at`, on the elements at the paths
    /// of `chain` in `view`, the deepest first, lands in a list where a
    /// client's change put another item or none.
    pub(super) fn holds_back_press(
        &self,
        view: &Node,
        chain: &[Vec<usize>],
        at: Point,
        now: u64,
    ) -> bool {
        let is_list = |path: &Vec<usize>| node_at(view, path).is_some_and(lists_items);
        let Some(list) = chain.iter().position(is_list) else { return false };
        // The heading of a table's column lies over its rows.
        let below = list.checked_sub(1).and_then(|below| node_at(view, &chain[below]));
        if below.is_some_and(|below| !shows_item(below)) {
            return false;
        }
        let layer = chain[list].first();
        self.changed_in(now, |before, after| before.item(layer, at) != after.item(layer, at))
    }

    /// Whether `changed` says so of what the window showed before and after
    /// one of the changes that are not over.
    fn changed_in(&self, now: u64, changed: impl Fn(&Shown, &Shown) -> bool) -> bool {
        let mut changes = self.changes.iter().filter(|change| now < change.until);
        changes
            .any(|change| change.after.as_ref().is_some_and(|after| changed(&change.before, after)))
    }
}

/// The guard's clock, in nanoseconds: the one the app measures spans by,
/// which in a test only the test moves. So a press is held back there or is
/// not at every run alike, however long the machine takes.
pub(super) fn now<P: Platform>(app: &Common<P>) -> u64 {
    nanos(app.runtime.steady())
}

/// What a line about a press or a key that did nothing says besides to the
/// person who writes a test, who has no other way to learn of the guard.
const IN_A_TEST: &str = if cfg!(feature = "testing") {
    ". In a test, `app.advance(Duration::from_millis(500))` before it gives the person the \
     time to see the change"
} else {
    ""
};

/// Says in the app's log that `command` was held back.
pub(super) fn say_held_back(command: &dyn AnyCommand) {
    log::info(format_args!(
        "{} is not run: a client changed what it would act on under the person's hand{IN_A_TEST}",
        command.id()
    ));
}

/// Says in the app's log that `command` was not run since it
/// [came too soon](Guard::came_too_soon).
pub(super) fn say_too_soon(command: &dyn AnyCommand) {
    log::info(format_args!(
        "{} is not run: the window only just came over another program's{IN_A_TEST}",
        command.id()
    ));
}

/// Says in the app's log that a press on `what` was held back.
pub(super) fn say_press_held_back(what: &str) {
    log::info(format_args!(
        "a press on {what} does nothing: a client changed it under the person's hand{IN_A_TEST}"
    ));
}

impl WindowHost {
    /// Whether the press that comes down at `at`, on the widgets at the
    /// paths of `chain`, is held back from the list it lands in.
    pub(super) fn press_held_back<P: Platform>(
        &self,
        app: &Common<P>,
        chain: &[Vec<usize>],
        at: Point,
    ) -> bool {
        let held_back = self
            .view
            .as_ref()
            .is_some_and(|view| self.guard.holds_back_press(view, chain, at, now(app)));
        if held_back {
            say_press_held_back("a list");
        }
        held_back
    }
}

/// Whether `node` lists items: a list, a table, a tree or a grid, or the
/// choices a control shows over the window.
fn lists_items(node: &Node) -> bool {
    kind_of::<ListKind>(node).is_some() || node.children.iter().any(|child| shows_item(child))
}

/// Whether `node` is a list's own element for one of its items.
fn shows_item(node: &Node) -> bool {
    kind_of::<RowKind>(node).is_some() || kind_of::<ChoiceRow>(node).is_some()
}

fn kind_of<K: ElementKind>(node: &Node) -> Option<&K> {
    let Kind::Widget(kind) = &node.kind else { return None };
    let kind: &dyn Any = kind.as_ref();
    kind.downcast_ref()
}

impl Shown {
    fn of(tree: &WindowTree, view: &Node) -> Shown {
        let mut shown = Shown::default();
        shown.add(tree, view, &mut Vec::new());
        shown
    }

    /// Adds what shows in `node`, at `path`, those it holds after itself.
    fn add(&mut self, tree: &WindowTree, node: &Node, path: &mut Vec<usize>) {
        let mut held = Vec::new();
        held_by(node, path, &mut held);
        if !held.is_empty()
            && let (Some(node), Some(place)) = (tree.node_ref(path), tree.place_of(path))
        {
            let acts = held.into_iter().map(|(_, act)| act).collect();
            self.controls.push(Control { node, place, acts });
        }
        if let Some(list) = kind_of::<ListKind>(node) {
            self.add_items(tree, path, list.items_in(&node.children));
        } else {
            // A choice has no key: its words tell it from the others.
            let choices = node.children.iter().enumerate().filter_map(|(index, child)| {
                let words = kind_of::<ChoiceRow>(child)?.row.words.clone();
                Some((vec![index], EntryKey::Item(ElementKey::new(words))))
            });
            self.add_items(tree, path, choices);
        }
        for (index, child) in node.children.iter().enumerate() {
            path.push(index);
            self.add(tree, child, path);
            path.pop();
        }
    }

    /// Adds `items`, each with its path below that of its list, `list`.
    fn add_items(
        &mut self,
        tree: &WindowTree,
        list: &[usize],
        items: impl IntoIterator<Item = (Vec<usize>, EntryKey)>,
    ) {
        for (below, key) in items {
            let path = [list, below.as_slice()].concat();
            let place = tree.place_of(list).zip(tree.place_of(&path));
            if let Some(node) = tree.node_ref(&path)
                && let Some(place) = place.and_then(|(list, item)| list.intersect(&item))
            {
                self.items.push(Item { shown: (node, key), place });
            }
        }
    }

    fn control(&self, node: &NodeRef) -> Option<&Control> {
        self.controls.iter().find(|control| control.node == *node)
    }

    /// The item at `at` in the window's layer `layer`: of a list in another
    /// one's row, the inner one's.
    fn item(&self, layer: Option<&usize>, at: Point) -> Option<&(NodeRef, EntryKey)> {
        let is_there =
            |item: &&Item| item.shown.0.path().first() == layer && item.place.contains(at);
        self.items.iter().rfind(is_there).map(|item| &item.shown)
    }
}

impl Control {
    fn holds(&self, act: &Act) -> bool {
        self.acts.iter().any(|held| held.command.same(&*act.command))
    }
}
