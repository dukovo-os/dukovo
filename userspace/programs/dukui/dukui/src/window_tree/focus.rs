// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT
//! The keyboard's focus in a window (section 16.1 of the design): which
//! widget has it, where Tab, Shift+Tab and the arrows take it, and where it
//! goes when its widget leaves the view.
//!
//! A widget says whether it takes the focus ([`Focus`]). The window's stops
//! are its focusable widgets in reading order, which is the order of the
//! view: a row of a right-to-left window places its first child on the
//! right, and reading starts there too. A widget that is a group (a
//! toolbar, a list, tabs, a radio group) is one stop: Tab lands on the
//! item last focused in it, else its first, and the arrows move among its
//! items. What takes the focus inside that item, as the button on a card
//! that is a button itself, is a stop after it: the arrows go from item to
//! item, and Tab goes into one.
//!
//! The focus is held by path and by the serial of its node, which a node
//! keeps from view to view while it matches (`reconcile`). After each view
//! is shown, [`WindowTree::refocus`] finds the node again by its serial;
//! when it is gone, the focus moves to what took its place. What closes
//! and gives the focus back finds where it was the same way ([`NodeRef`]).
//! Of itself the focus never leaves a surface for the window or another
//! surface, and nothing gives it to what a modal dialog keeps the person
//! from. A cover, a plate over a scene that waits, does as much for the
//! scene: what it lies over is no stop while it shows, and it takes the
//! focus as it comes. When the focus lands somewhere wrong, compare the window's stops
//! (`stops`) with the view: an unplaced node or one whose widget is
//! disabled is no stop.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::reconcile::{Retained, coming_serial};
use crate::widget::AnyWidget;
use crate::window_tree::WindowTree;
use crate::window_tree::env::Direction;

/// How a widget takes the keyboard's focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Focus {
    /// It does not: text, pictures, layouts, a disabled control.
    #[default]
    None,
    /// It is one stop of Tab's: a control that can act now.
    Stop,
    /// Its focusable widgets are items of one stop, which the arrows move
    /// among.
    Group,
    /// A group whose arrows also choose the item they reach: a radio
    /// group.
    Chooser,
}

impl Focus {
    /// Whether the widget holds items that make one stop.
    fn is_group(self) -> bool {
        matches!(self, Focus::Group | Focus::Chooser)
    }
}

/// Where a key moves the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Tab: the next stop, after the last the first.
    Next,
    /// Shift+Tab: the stop before, before the first the last.
    Previous,
    /// An arrow toward the end of the reading order: Down, or the arrow
    /// that points the way the group's lines run.
    Forward,
    /// An arrow toward its start.
    Backward,
}

/// What a move of the focus did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Moved {
    /// The path the focus left, if it was anywhere.
    pub(crate) from: Option<Vec<usize>>,
    /// The path it is on now; none when no widget has it.
    pub(crate) to: Option<Vec<usize>>,
    /// An arrow took it to an item of a group that chooses, so the item
    /// is chosen too.
    pub(crate) chooses: bool,
}

/// A widget as what is outside the tree keeps it from view to view, such
/// as where a dialog gives the focus back to, or what a press went to:
/// where it was, and the serial that finds it where it is now
/// ([`WindowTree::find`]). Two are equal when they are of one widget,
/// wherever it was.
#[derive(Clone, Debug)]
pub(crate) struct NodeRef {
    path: Vec<usize>,
    serial: u64,
}

impl NodeRef {
    /// Where the widget was when it was noted.
    pub(crate) fn path(&self) -> &[usize] {
        &self.path
    }
}

impl PartialEq for NodeRef {
    fn eq(&self, other: &NodeRef) -> bool {
        self.serial == other.serial
    }
}

/// How many groups' items are remembered before those of the groups that
/// have gone are forgotten.
pub(super) const REMEMBERED: usize = 64;

/// The window's focus: where it is, the serial of its node, and the item
/// each group last had focused.
#[derive(Debug, Default)]
pub(crate) struct Held {
    pub(crate) path: Option<Vec<usize>>,
    serial: Option<u64>,
    /// The serials of the nodes on the way to it, from the window's root.
    above: Vec<u64>,
    /// The serial that the first node has which was made since the focus was
    /// last put or looked for. A window shows more than one view between
    /// two looks where a list is filled with the rows that came into sight.
    made_from: u64,
    /// For a group, by its node's serial: its focused item's path under it.
    pub(super) remembered: HashMap<u64, Vec<usize>>,
    /// How many `remembered` may hold before the groups that have gone
    /// are looked for: twice those there were when they last were.
    room: usize,
    /// Whether the ring shows: after the keyboard moved the focus or was
    /// typed with, until the pointer or a touch is used.
    pub(crate) ring: bool,
    /// Whether the person's keys brought the focus where it is, rather than
    /// the app, the window or a press.
    led: bool,
    /// Whether the keyboard left the window and its surfaces for another
    /// program's, where a ring would promise that keys go to it.
    away: bool,
}

impl WindowTree {
    /// The path of the widget with the focus.
    pub(crate) fn focus(&self) -> Option<&[usize]> {
        self.focus.path.as_deref()
    }

    /// Whether the focus ring shows.
    pub(crate) fn ring_shown(&self) -> bool {
        self.focus.ring && !self.focus.away && self.focus.path.is_some()
    }

    /// Whether the keyboard left the window and its surfaces for another
    /// program's, and did not come back.
    pub(crate) fn keyboard_is_away(&self) -> bool {
        self.focus.away
    }

    /// Hides the ring while the keyboard is `away`, in another program's
    /// window, and shows it again as it was once it is back.
    pub(crate) fn keyboard_away(&mut self, away: bool) {
        if self.focus.away != away {
            self.focus.away = away;
            self.repaint_focus();
        }
    }

    /// Shows the ring after the keyboard was used, and hides it after the
    /// pointer or a touch was (section 16.1).
    pub(crate) fn show_ring(&mut self, shown: bool) {
        if self.focus.ring != shown {
            self.focus.ring = shown;
            self.repaint_focus();
        }
    }

    /// Whether the person's keys brought the focus where it is, so that they
    /// may want to know what is there.
    pub(crate) fn is_led(&self) -> bool {
        self.focus.led
    }

    /// Notes that a key of the person's brought the focus where it is, which
    /// the ring shows.
    pub(crate) fn note_led(&mut self) {
        self.focus.led = true;
        self.show_ring(true);
    }

    /// Gives the focus to the widget at `path`, or takes it from every
    /// widget. Returns the move when the focus is somewhere else now.
    pub(crate) fn set_focus(&mut self, path: Option<Vec<usize>>) -> Option<Moved> {
        self.give_focus(path, true)
    }

    /// Gives the focus as [`WindowTree::set_focus`] does, scrolling what
    /// takes it into sight only if `reveals`. A widget that a modal dialog
    /// or a cover keeps the person from is not given it.
    fn give_focus(&mut self, path: Option<Vec<usize>>, reveals: bool) -> Option<Moved> {
        let kept_from = |path: &[usize]| self.is_behind(path) || self.is_covered(path);
        if path == self.focus.path || path.as_deref().is_some_and(kept_from) {
            return None;
        }
        self.repaint_focus();
        let from = self.focus.path.take();
        self.focus.led = false;
        self.note_focus(path.clone());
        if let Some(path) = &path {
            self.remember(path);
            // What takes the focus scrolls into sight (section 11.6).
            if reveals {
                self.reveal(path);
            }
        }
        self.repaint_focus();
        Some(Moved { from, to: path, chooses: false })
    }

    /// Whether the widget at `path` is behind a modal dialog.
    fn is_behind(&self, path: &[usize]) -> bool {
        self.modal.is_some_and(|modal| path.first().is_none_or(|root| *root < modal))
    }

    /// Whether the widget at `path` is in what a cover lies over.
    pub(crate) fn is_covered(&self, path: &[usize]) -> bool {
        let mut node = self.root.as_ref();
        path.iter().any(|&child| {
            let covered = node.is_some_and(|node| child < covered_to(node));
            node = node.and_then(|node| node.children.get(child));
            covered
        })
    }

    /// The widget at `path`, to be found again in later views.
    pub(crate) fn node_ref(&self, path: &[usize]) -> Option<NodeRef> {
        Some(NodeRef { path: path.to_vec(), serial: self.retained(path)?.serial })
    }

    /// The widgets at `paths`, to be found again in later views.
    pub(crate) fn node_refs(&self, paths: &[Vec<usize>]) -> Vec<NodeRef> {
        paths.iter().filter_map(|path| self.node_ref(path)).collect()
    }

    /// The widget with the focus, to be found again in later views. It is
    /// the one that was given the focus, wherever a view that has come since
    /// has moved it.
    pub(crate) fn focused_ref(&self) -> Option<NodeRef> {
        Some(NodeRef { path: self.focus()?.to_vec(), serial: self.focus.serial? })
    }

    /// Where the widget `node` is now, if it still shows.
    pub(crate) fn find(&self, node: &NodeRef) -> Option<Vec<usize>> {
        let root = self.root.as_ref()?;
        let there = placed_at(root, &node.path).is_some_and(|there| there.serial == node.serial);
        if there { Some(node.path.clone()) } else { find_serial(root, node.serial) }
    }

    /// Where the widget `node` is now if the view covers it, as a loading
    /// placeholder does: it is still there, but shows no longer.
    pub(crate) fn find_covered(&self, node: &NodeRef) -> Option<Vec<usize>> {
        let root = self.root.as_ref()?;
        if self.find(node).is_some() {
            return None;
        }
        serial_in(root, node.serial, &|_| true)
    }

    /// Where those of `nodes` that still show are now.
    pub(crate) fn find_all(&self, nodes: &[NodeRef]) -> Vec<Vec<usize>> {
        nodes.iter().filter_map(|node| self.find(node)).collect()
    }

    /// Gives the focus back to the widget `node`, where it was before
    /// something that has closed took it, or to what took the widget's
    /// place, where it has gone or takes no focus now.
    pub(crate) fn return_focus(&mut self, node: &NodeRef) -> Option<Moved> {
        let found = self.find(node);
        let at = found.as_deref().unwrap_or(&node.path);
        let takes = found.as_deref().and_then(|path| self.retained(path)).map(focusable);
        // What had the focus stays where the person left it, in sight or
        // not.
        match takes {
            Some(Focus::None) | None => self.set_focus(self.taking_place(at).or(found)),
            Some(_) => self.give_focus(found, false),
        }
    }

    /// Where the focus goes when the node it was on at `old` has left the
    /// view: within the surface it was in, or the window.
    fn taking_place(&self, old: &[usize]) -> Option<Vec<usize>> {
        let first = self.surfaces_from.unwrap_or(usize::MAX);
        let was = old.first().copied().unwrap_or(0);
        let within = |root: usize| if was >= first { root == was } else { root < first };
        taking_place(self.root.as_ref()?, old, &self.focus.remembered, &within)
    }

    /// The window's regions that F6 goes round, in view order, each with
    /// the stop the focus lands on: the widgets that answer `region()`
    /// and hold a stop. Of the surfaces, a teaching tip is one. A region that
    /// begins with another, as a pane whose content has panes of its own, is one
    /// stop with it: F6 would seem to do nothing between the two.
    pub(crate) fn regions(&self) -> Vec<(Vec<usize>, Vec<usize>)> {
        fn walk(node: &Retained, path: &mut Vec<usize>, found: &mut Vec<Vec<usize>>) {
            if !node.laid.placed {
                return;
            }
            if node.state.as_ref().is_some_and(|widget| widget.region()) {
                found.push(path.clone());
            }
            for (index, child) in node.children.iter().enumerate() {
                path.push(index);
                walk(child, path, found);
                path.pop();
            }
        }
        // F6 does not leave a modal dialog.
        let Some(root) = self.root.as_ref().filter(|_| self.modal.is_none()) else {
            return Vec::new();
        };
        let mut wholes = Vec::new();
        walk(root, &mut Vec::new(), &mut wholes);
        let stops = self.stops();
        let mut found: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
        let landed = wholes
            .into_iter()
            .filter(|whole| {
                whole.first().is_none_or(|first| {
                    self.surfaces_from.is_none_or(|from| *first < from)
                        || self.beside.iter().any(|(beside, _)| beside == first)
                })
            })
            .filter_map(|whole| {
                let landing = stops.iter().find(|stop| stop.whole.starts_with(&whole))?;
                Some((whole, landing.landing.clone()))
            });
        for (whole, landing) in landed {
            let around =
                |(outer, to): &(Vec<usize>, Vec<usize>)| whole.starts_with(outer) && *to == landing;
            if !found.iter().any(around) {
                found.push((whole, landing));
            }
        }
        found
    }

    /// Whether the window's first stop is in one of `regions`.
    pub(crate) fn begins_in(&self, regions: &[(Vec<usize>, Vec<usize>)]) -> bool {
        let stops = self.stops();
        let within = |stop: &Stop| regions.iter().any(|(whole, _)| stop.whole.starts_with(whole));
        stops.first().is_some_and(within)
    }

    /// Moves the focus one `step`. Tab and Shift+Tab go round the window's
    /// stops; an arrow moves among the items of the group the focus is in,
    /// and stops at either end. None when the focus did not move.
    pub(crate) fn move_focus(&mut self, step: Step) -> Option<Moved> {
        let root = self.root.as_ref()?;
        let mut chooses = false;
        let backward = match step {
            Step::Next => Some(false),
            Step::Previous => Some(true),
            Step::Forward | Step::Backward => None,
        };
        let target = match step {
            Step::Next | Step::Previous => {
                let stops = self.stops();
                // The innermost stop that holds the focus: a list's links
                // are stops inside the list's own.
                let at =
                    self.focus.path.as_deref().and_then(|path| {
                        stops.iter().rposition(|stop| path.starts_with(&stop.whole))
                    });
                let count = stops.len();
                // What has the focus may be no stop, such as a list without
                // rows: on from where it stands.
                let place = self.focus.path.as_deref();
                let after = |path: &[usize]| stops.iter().position(|stop| *stop.whole > *path);
                let before = |path: &[usize]| stops.iter().rposition(|stop| *stop.whole < *path);
                let next = match (at, step) {
                    (_, _) if count == 0 => return None,
                    (None, Step::Next) => place.and_then(after).unwrap_or(0),
                    (None, _) => place.and_then(before).unwrap_or(count - 1),
                    (Some(at), Step::Next) => (at + 1) % count,
                    (Some(at), _) => (at + count - 1) % count,
                };
                stops[next].landing.clone()
            }
            Step::Forward | Step::Backward => {
                let focused = self.focus.path.clone()?;
                let group = group_above(root, &focused)?;
                chooses =
                    node_at(root, &group).is_some_and(|node| focusable(node) == Focus::Chooser);
                let items = items_of(root, &group);
                // From what an item holds, the arrows go on from the item.
                let at = items.iter().position(|item| focused.starts_with(item))?;
                let forward = step == Step::Forward;
                let next = if forward { at.checked_add(1) } else { at.checked_sub(1) }?;
                items.get(next)?.clone()
            }
        };
        if let Some(backward) = backward
            && let Some(node) =
                self.root.as_mut().and_then(|root| super::node_at_mut(root, &target))
            && let Some(widget) = &mut node.state
        {
            widget.tab_comes(backward);
        }
        let moved = self.set_focus(Some(target));
        self.note_led();
        moved.map(|moved| Moved { chooses, ..moved })
    }

    /// The arrow `step` a key in the group around the focus stands for:
    /// Left and Right follow the group's reading direction, so Right goes
    /// back in a right-to-left one. None for an arrow outside a group.
    pub(crate) fn arrow_step(&self, toward_end_on_screen: bool, across: bool) -> Option<Step> {
        let root = self.root.as_ref()?;
        let focused = self.focus.path.as_deref()?;
        let group = group_above(root, focused)?;
        let mirrored = across
            && node_at(root, &group)
                .is_some_and(|node| node.laid.direction == Direction::RightToLeft);
        let forward = toward_end_on_screen != mirrored;
        Some(if forward { Step::Forward } else { Step::Backward })
    }

    /// Gives the focus its place when the window first shows: where it was
    /// in the window's last run, else the widget marked
    /// `.initial_focus()`, else the first stop, where one in what is focused
    /// last comes after all others.
    pub(crate) fn focus_first(&mut self) -> Option<Moved> {
        // The window's scrolls are where the last run left them, which the
        // focus may have been scrolled out of.
        if let Some(target) = self.returning_focus() {
            return self.give_focus(Some(target), false);
        }
        let target = self.marked_within(&[]).or_else(|| {
            let mut stops = self.stops();
            let first = stops.iter().position(|stop| !self.is_focused_last(&stop.landing));
            (!stops.is_empty()).then(|| stops.swap_remove(first.unwrap_or(0)).landing)
        })?;
        self.set_focus(Some(target))
    }

    fn is_focused_last(&self, path: &[usize]) -> bool {
        let mut around = (0..=path.len()).filter_map(|depth| self.retained(&path[..depth]));
        around.any(|node| node.modifiers.focused_last)
    }

    /// What the first element within the one at `path` that is marked
    /// `.initial_focus()` gives the focus to, as a page a stack shows does:
    /// itself, or else the first stop in it, as `cx.focus` does.
    pub(crate) fn marked_within(&self, path: &[usize]) -> Option<Vec<usize>> {
        let node = node_at(self.root.as_ref()?, path)?;
        let mut marked = None;
        walk(node, &mut path.to_vec(), &mut |node, at| {
            if marked.is_none() && node.modifiers.initial_focus && !self.is_covered(at) {
                let takes = focusable(node) != Focus::None;
                marked = if takes { Some(at.to_vec()) } else { first_of(node, at, takes_asked) };
            }
        });
        marked
    }

    /// The page of Help that a part of the window names: the innermost one
    /// around the focus, else the first that shows.
    pub(crate) fn help_page(&self) -> Option<Rc<str>> {
        let focused = self.focus().unwrap_or_default();
        let around = (0..=focused.len()).rev().filter_map(|depth| self.retained(&focused[..depth]));
        around.filter_map(|node| node.modifiers.help.clone()).next().or_else(|| {
            let mut first = None;
            walk(self.root.as_ref()?, &mut Vec::new(), &mut |node, _| {
                first = first.take().or_else(|| node.modifiers.help.clone());
            });
            first
        })
    }

    /// Notes that the focus is at `path`, and which nodes are on the way.
    fn note_focus(&mut self, path: Option<Vec<usize>>) {
        self.focus.made_from = coming_serial();
        let serial_of = |node: &Retained| node.serial;
        self.focus.serial = path.as_deref().and_then(|path| self.retained(path)).map(serial_of);
        let above = path.iter().flat_map(|path| (0..path.len()).map(|depth| &path[..depth]));
        self.focus.above = above.map_while(|path| self.retained(path)).map(serial_of).collect();
        self.focus.path = path;
    }

    /// Where the focus goes when it was at `old`, in something that another
    /// widget replaced as a whole, as a table does a list: to what `cx.focus`
    /// goes to in the new one, which is not always its first stop. None
    /// where only an item of a group has left the view, or a surface closed.
    fn replacing(&self, old: &[usize]) -> Option<Vec<usize>> {
        let root = self.root.as_ref()?;
        let stays = |depth: &usize| {
            placed_at(root, &old[..*depth]).map(|node| node.serial)
                == self.focus.above.get(*depth).copied()
        };
        let depth = (1..old.len()).rev().find(stays)?;
        let new = &old[..=depth];
        let put = placed_at(root, new)?;
        // One that showed before only moved up, as the next card does when
        // the one above it is removed.
        if put.serial < self.focus.made_from || group_above(root, new).is_some() {
            return None;
        }
        first_of(put, new, takes_asked)
    }

    /// Finds the focused node again after a view was shown. Where it has
    /// gone, the focus moves to what took its place (section 16.1): in a
    /// new widget at the place of the one it was in, what that gives it to;
    /// in a group, the item now at its place or the one before; elsewhere the
    /// next stop among its siblings, else the one before, else the first
    /// stop inside the nearest node around it that holds one. A cover that
    /// has come since takes the focus from wherever it is in the window.
    /// Returns the move when the focus is somewhere else now.
    pub(crate) fn refocus(&mut self) -> Option<Moved> {
        let entered = self.stop_of_new_cover();
        let moved = self.find_focus_again();
        self.focus.made_from = coming_serial();
        entered.and_then(|stop| self.set_focus(Some(stop))).or(moved)
    }

    /// Where the focus goes in a cover, or in what takes it as it comes, that
    /// was made since the focus was last put or looked for: what is marked `.initial_focus()` in it, or its
    /// first stop. None while a surface over the window has the focus.
    fn stop_of_new_cover(&self) -> Option<Vec<usize>> {
        let layer = self.focus.path.as_deref().and_then(|path| path.first());
        if self.surfaces_from.zip(layer).is_some_and(|(surfaces, layer)| *layer >= surfaces) {
            return None;
        }
        let mut cover = None;
        walk(self.root.as_ref()?, &mut Vec::new(), &mut |node, at| {
            let takes = covers(node) || node.modifiers.takes_focus;
            if node.serial >= self.focus.made_from && takes {
                cover = Some(at.to_vec());
            }
        });
        let cover = cover?;
        self.marked_within(&cover).or_else(|| self.stop_within(&cover))
    }

    fn find_focus_again(&mut self) -> Option<Moved> {
        let (Some(root), Some(serial), Some(old)) =
            (self.root.as_ref(), self.focus.serial, self.focus.path.clone())
        else {
            return None;
        };
        // A list that scrolls asks at every frame, mostly for what stayed.
        if placed_at(root, &old).is_some_and(|node| node.serial == serial) {
            return None;
        }
        if let Some(path) = find_serial(root, serial) {
            if path != old {
                self.note_focus(Some(path));
                self.repaint_focus();
            }
            return None;
        }
        let target = self.replacing(&old).or_else(|| self.taking_place(&old));
        self.repaint_focus();
        self.note_focus(target.clone());
        if let Some(path) = &target {
            self.remember(path);
        }
        self.repaint_focus();
        Some(Moved { from: Some(old), to: target, chooses: false })
    }

    /// The window's stops in reading order: each focusable widget outside
    /// a group, and each group once, landing on its remembered item.
    fn stops(&self) -> Vec<Stop> {
        let mut stops = Vec::new();
        let Some(root) = &self.root else { return stops };
        gather(root, &mut Vec::new(), &self.focus.remembered, &mut stops);
        // A surface's stops are its own: Tab goes round the surface that
        // has the focus, and the window's round passes its surfaces by, but
        // for those that leave the keyboard alone. Each of these comes after
        // the widget it is about.
        if let Some(first) = self.surfaces_from {
            for (layer, about) in &self.beside {
                let Some(about) = find_serial(root, *about) else { continue };
                let own: Vec<Stop> =
                    stops.extract_if(.., |stop| stop.whole.first() == Some(layer)).collect();
                let of = |stop: &Stop| stop.whole.starts_with(&about);
                let at = stops.iter().rposition(of).map_or(stops.len(), |at| at + 1);
                stops.splice(at..at, own);
            }
            // With a modal dialog open, the round is never the window's.
            let surface_of = |path: &[usize]| self.round_of(path.first().copied()?, first);
            let within = self.focus.path.as_deref().filter(|path| !self.is_behind(path));
            let within = within.and_then(surface_of).or(self.modal);
            stops.retain(|stop| surface_of(&stop.whole) == within);
        }
        stops
    }

    /// The surface whose round of stops the root's child `layer` is in,
    /// where those from `first` on are surfaces; none for the window's.
    fn round_of(&self, layer: usize, first: usize) -> Option<usize> {
        let mut layer = layer;
        // What leaves the keyboard alone may be about a widget in another
        // that does, each opened before the next.
        while let Some((_, about)) = self.beside.iter().find(|(beside, _)| *beside == layer) {
            let about = find_serial(self.root.as_ref()?, *about)?;
            layer = about.first().copied().filter(|of| *of < layer)?;
        }
        (layer >= first).then_some(layer)
    }

    /// Notes `path` as the focused item of every group above it.
    fn remember(&mut self, path: &[usize]) {
        let Some(root) = &self.root else { return };
        let mut node = root;
        for (depth, &index) in path.iter().enumerate() {
            let remembers = node.state.as_ref().is_some_and(|widget| widget.remembers_focus());
            if focusable(node).is_group() {
                // The item, also where the focus is on something inside it.
                let item = items_of(root, &path[..depth]).into_iter().find(|i| path.starts_with(i));
                let end = item.map_or(path.len(), |item| item.len());
                self.focus.remembered.insert(node.serial, path[depth..end].to_vec());
            } else if remembers {
                self.focus.remembered.insert(node.serial, path[depth..].to_vec());
            }
            let Some(child) = node.children.get(index) else { break };
            node = child;
        }
        self.forget_gone();
    }

    /// Forgets the items of the groups that have gone, once more are
    /// remembered than there is room for: each opening of a dialog has
    /// groups of its own.
    fn forget_gone(&mut self) {
        if self.focus.remembered.len() <= self.focus.room.max(REMEMBERED) {
            return;
        }
        let mut shown = HashSet::new();
        if let Some(root) = &self.root {
            serials(root, &mut shown);
        }
        self.focus.remembered.retain(|serial, _| shown.contains(serial));
        self.stashed_focus.retain(|(stack, _), _| shown.contains(stack));
        self.focus.room = self.focus.remembered.len() * 2;
    }

    /// Marks the focused widget's place for repainting, where its ring is.
    fn repaint_focus(&mut self) {
        if let Some(path) = self.focus.path.clone() {
            self.damage_path(&path);
        }
    }

    /// Gives the focus to the deepest widget of `chain`, the widgets under
    /// a press with the deepest first, that takes it, as a press does: a
    /// press on what takes no focus leaves the focus where it was. One that
    /// passes it on leaves it anywhere in the widget it is part of, and
    /// else has that widget's entry take it, as a press on a table's header
    /// does the rows. Nothing scrolls, as what was pressed is in sight and
    /// stays under the pointer.
    pub(crate) fn focus_pressed(&mut self, chain: &[Vec<usize>]) -> Option<Moved> {
        let is =
            |path: &[usize], what: fn(&Retained) -> bool| self.retained(path).is_some_and(what);
        let pressed = chain.iter().find(|path| is(path, passes_on) || is(path, is_stop))?;
        let taking =
            if is(pressed, passes_on) { self.passed_on(pressed)? } else { pressed.clone() };
        self.give_focus(Some(taking), false)
    }

    /// The first widget of `chain` that passes a press's focus on.
    pub(crate) fn passing_on(&self, chain: &[NodeRef]) -> Option<Vec<usize>> {
        let mut shown = chain.iter().filter_map(|node| self.find(node));
        shown.find(|path| self.retained(path).is_some_and(passes_on))
    }

    /// Where the focus goes that a press on the widget at `pressed` passes
    /// on; none when it stays where it is.
    fn passed_on(&self, pressed: &[usize]) -> Option<Vec<usize>> {
        let (whole, entry) = (0..pressed.len()).rev().find_map(|end| {
            let widget = self.retained(&pressed[..end])?.state.as_ref()?;
            Some((&pressed[..end], widget.entry()?))
        })?;
        if self.focus().is_some_and(|focus| focus.starts_with(whole)) {
            return None;
        }
        self.asked_within(&[whole, &[entry]].concat())
    }

    /// Gives the focus to the element at `path` if it takes it, or else to
    /// the first stop within it, as `cx.focus` does: an element that holds
    /// none leaves the focus where it was.
    pub(crate) fn focus_within(&mut self, path: &[usize]) -> Option<Moved> {
        let found = self.stop_within(path)?;
        self.set_focus(Some(found))
    }

    /// Gives the focus to the first stop within the element at `path`, or
    /// else to the nearest widget around it that takes the focus, as the
    /// screen reader's focus on a list's row gives it to the list. The row
    /// is then what scrolls into sight, and not the list's start.
    pub(crate) fn focus_at_or_around(&mut self, path: &[usize]) -> Option<Moved> {
        if let Some(found) = self.stop_within(path) {
            return self.set_focus(Some(found));
        }
        let around = (0..path.len())
            .rev()
            .map(|end| &path[..end])
            .find(|around| self.retained(around).is_some_and(is_stop))?;
        let moved = self.give_focus(Some(around.to_vec()), false)?;
        self.reveal(path);
        Some(moved)
    }

    /// The first stop within the element at `path`, itself first.
    pub(crate) fn stop_within(&self, path: &[usize]) -> Option<Vec<usize>> {
        first_of(node_at(self.root.as_ref()?, path)?, path, is_stop)
    }

    /// Where `cx.focus` puts the focus that it gives to the element at
    /// `path`: the first stop within it, or a list whose rows are still to
    /// come.
    pub(crate) fn asked_within(&self, path: &[usize]) -> Option<Vec<usize>> {
        first_of(node_at(self.root.as_ref()?, path)?, path, takes_asked)
    }

    /// Which way the widget at `path` reads.
    pub(crate) fn direction_at(&self, path: &[usize]) -> Direction {
        self.retained(path).map_or_default(|node| node.laid.direction)
    }

    pub(super) fn retained(&self, path: &[usize]) -> Option<&Retained> {
        node_at(self.root.as_ref()?, path)
    }
}

/// One stop of Tab's: the path that holds it (a group's, or the widget's),
/// and where the focus lands on it.
struct Stop {
    whole: Vec<usize>,
    landing: Vec<usize>,
}

/// How `node` takes the focus: its widget's answer, if the layout placed it.
pub(crate) fn focusable(node: &Retained) -> Focus {
    if !node.laid.placed {
        return Focus::None;
    }
    let Some(widget) = &node.state else { return Focus::None };
    match widget.focus() {
        Focus::Stop if widget.yields_focus() && !items_of(node, &[]).is_empty() => Focus::None,
        focus => focus,
    }
}

fn is_stop(node: &Retained) -> bool {
    focusable(node) == Focus::Stop
}

/// Whether a press on `node` leaves the focus to what it is part of.
fn passes_on(node: &Retained) -> bool {
    node.state.as_ref().is_some_and(|widget| widget.passes_focus_on())
}

/// Whether `node` takes the focus that it is given by name.
fn takes_asked(node: &Retained) -> bool {
    is_stop(node) || node.state.as_ref().is_some_and(|widget| widget.awaits_focus())
}

/// The first of `node`, which is at `path`, and of what is within it that
/// `takes` the focus: of a widget with an
/// [entry](crate::widget::AnyWidget::entry) the first in that. What is focused
/// last comes after what stands beside it.
fn first_of(node: &Retained, path: &[usize], takes: fn(&Retained) -> bool) -> Option<Vec<usize>> {
    if !node.laid.placed {
        return None;
    }
    if takes(node) {
        return Some(path.to_vec());
    }
    if node.modifiers.still {
        return None;
    }
    let entry = node.state.as_ref().and_then(|widget| widget.entry());
    let waits = |index: &usize| node.children[*index].modifiers.focused_last;
    let others = (0..node.children.len()).filter(|index| Some(*index) != entry);
    let (last, first): (Vec<usize>, Vec<usize>) = others.partition(waits);
    entry
        .into_iter()
        .chain(first)
        .chain(last)
        .find_map(|index| first_of(node.children.get(index)?, &[path, &[index]].concat(), takes))
}

fn gather(
    node: &Retained,
    path: &mut Vec<usize>,
    remembered: &HashMap<u64, Vec<usize>>,
    stops: &mut Vec<Stop>,
) {
    if !node.laid.placed {
        return;
    }
    match focusable(node) {
        Focus::Stop => stops.push(Stop { whole: path.clone(), landing: path.clone() }),
        group @ (Focus::Group | Focus::Chooser) => {
            let items = items_of(node, &[]);
            let kept =
                remembered.get(&node.serial).filter(|relative| items.contains(relative)).cloned();
            let chosen = items.iter().find(|item| node_at(node, item).is_some_and(selected));
            // Choosing by arrow keeps the chosen item the one last
            // focused; elsewhere the chosen item is only where a group
            // never focused begins.
            let landing = match group {
                Focus::Chooser => chosen.cloned().or(kept),
                _ => kept.or_else(|| chosen.cloned()),
            };
            let Some(item) = landing.or_else(|| items.first().cloned()) else { return };
            let landing: Vec<usize> = path.iter().chain(&item).copied().collect();
            stops.push(Stop { whole: path.clone(), landing: landing.clone() });
            if let Some(held) = node_at(node, &item) {
                gather_in(held, &mut landing.clone(), remembered, stops);
            }
            return;
        }
        Focus::None if node.modifiers.still => return,
        Focus::None => {}
    }
    gather_in(node, path, remembered, stops);
}

/// Adds the stops inside `node`, which is at `path`, to `stops`.
fn gather_in(
    node: &Retained,
    path: &mut Vec<usize>,
    remembered: &HashMap<u64, Vec<usize>>,
    stops: &mut Vec<Stop>,
) {
    for (index, child) in node.children.iter().enumerate().skip(covered_to(node)) {
        path.push(index);
        gather(child, path, remembered, stops);
        path.pop();
    }
}

/// Whether `node` shows and is a cover.
fn covers(node: &Retained) -> bool {
    node.laid.placed && node.state.as_ref().is_some_and(|widget| widget.covers())
}

/// How many of the children of `node` its last cover lies over: those before
/// it.
pub(super) fn covered_to(node: &Retained) -> usize {
    node.children.iter().rposition(covers).unwrap_or(0)
}

/// The children of `node` that show and that no cover lies over, each with
/// its place among them all.
pub(super) fn in_reach(node: &Retained) -> impl Iterator<Item = (usize, &Retained)> {
    let children = node.children.iter().enumerate().skip(covered_to(node));
    children.filter(|(_, child)| child.laid.placed)
}

/// Whether the widget of `node` says it is the chosen one of its group's
/// items.
fn selected(node: &Retained) -> bool {
    node.state.as_ref().is_some_and(|widget| widget.selected())
}

/// The paths, from `root`, of the focusable items inside the group at
/// `group`, in reading order. An item inside an item is not one of the
/// group's.
fn items_of(root: &Retained, group: &[usize]) -> Vec<Vec<usize>> {
    let mut items = Vec::new();
    let Some(node) = placed_at(root, group) else { return items };
    let mut path = group.to_vec();
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        item_paths(child, &mut path, &mut items);
        path.pop();
    }
    items
}

fn item_paths(node: &Retained, path: &mut Vec<usize>, items: &mut Vec<Vec<usize>>) {
    if !node.laid.placed {
        return;
    }
    if focusable(node) != Focus::None {
        items.push(path.clone());
        return;
    }
    if node.modifiers.still {
        return;
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        item_paths(child, path, items);
        path.pop();
    }
}

/// The path of the nearest group above the node at `path`.
fn group_above(root: &Retained, path: &[usize]) -> Option<Vec<usize>> {
    let mut found = None;
    let mut node = root;
    for depth in 0..path.len() {
        if focusable(node).is_group() {
            found = Some(path[..depth].to_vec());
        }
        node = node.children.get(path[depth])?;
    }
    found
}

/// The node at `path`, if something in it may take the focus: the last layout
/// placed it and every node above it, as what a loading placeholder unplaces
/// keeps its own marks, and none of them is a picture of itself.
fn placed_at<'a>(root: &'a Retained, path: &[usize]) -> Option<&'a Retained> {
    let mut node = root;
    for &index in path {
        let open = |child: &&Retained| child.laid.placed && !child.modifiers.still;
        node = node.children.get(index).filter(open)?;
    }
    Some(node)
}

pub(crate) fn node_at<'a>(root: &'a Retained, path: &[usize]) -> Option<&'a Retained> {
    let mut node = root;
    for &index in path {
        node = node.children.get(index)?;
    }
    Some(node)
}

/// The path under `node` of the node whose serial is `serial`, if the last
/// layout placed it and every node above it. A node keeps its own mark
/// when its parent unplaces it after laying it out, as a loading
/// placeholder does, so an unplaced node ends the search for its whole
/// subtree.
pub(super) fn find_serial(node: &Retained, serial: u64) -> Option<Vec<usize>> {
    serial_in(node, serial, &|node| node.laid.placed)
}

/// The path under `node` of the node whose serial is `serial`, looked for
/// only within the nodes that `within` lets in.
fn serial_in(
    node: &Retained,
    serial: u64,
    within: &dyn Fn(&Retained) -> bool,
) -> Option<Vec<usize>> {
    if !within(node) {
        return None;
    }
    if node.serial == serial {
        return Some(Vec::new());
    }
    for (index, child) in node.children.iter().enumerate() {
        if let Some(mut path) = serial_in(child, serial, within) {
            path.insert(0, index);
            return Some(path);
        }
    }
    None
}

pub(super) fn walk(
    node: &Retained,
    path: &mut Vec<usize>,
    visit: &mut dyn FnMut(&Retained, &[usize]),
) {
    if !node.laid.placed {
        return;
    }
    visit(node, path);
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        walk(child, path, visit);
        path.pop();
    }
}

impl WindowTree {
    /// Calls `each` with every widget that has a place in the window, and
    /// its path, in view order.
    pub(crate) fn each_widget(&self, each: &mut dyn FnMut(&dyn AnyWidget, &[usize])) {
        let Some(root) = &self.root else { return };
        walk(root, &mut Vec::new(), &mut |node, path| {
            if let Some(widget) = &node.state {
                each(widget.as_ref(), path);
            }
        });
    }
}

/// Adds the serial of `node`, and of each node in it or in the pages it
/// keeps, to `into`.
fn serials(node: &Retained, into: &mut HashSet<u64>) {
    into.insert(node.serial);
    let kept = node.stash.iter().map(|stashed| &stashed.node);
    node.children.iter().chain(kept).for_each(|node| serials(node, into));
}

/// Where the focus goes when the node it was on at `old` has left the
/// view, in the children of `root` that `within` takes: to a group, where
/// Tab lands on it.
fn taking_place(
    root: &Retained,
    old: &[usize],
    remembered: &HashMap<u64, Vec<usize>>,
    within: &dyn Fn(usize) -> bool,
) -> Option<Vec<usize>> {
    if let Some(group) = group_above(root, old) {
        let items = items_of(root, &group);
        let index = old[group.len()];
        let in_place = items.iter().find(|item| item[group.len()] >= index);
        let before = items.iter().rev().find(|item| item[group.len()] < index);
        if let Some(found) = in_place.or(before) {
            return Some(found.clone());
        }
    }
    // Climb from the old place: at each level, the stops among the
    // siblings after it, then those before it, then the level above.
    for depth in (1..=old.len()).rev() {
        let parent = &old[..depth - 1];
        let Some(holder) = placed_at(root, parent) else { continue };
        let index = old[depth - 1];
        let mut after = Vec::new();
        let mut before = Vec::new();
        for (at, child) in holder.children.iter().enumerate() {
            if parent.is_empty() && !within(at) {
                continue;
            }
            let mut path = parent.to_vec();
            path.push(at);
            let mut found = Vec::new();
            gather(child, &mut path, remembered, &mut found);
            if at >= index { after.extend(found) } else { before.extend(found) }
        }
        if let Some(found) = after.into_iter().next().or_else(|| before.pop()) {
            return Some(found.landing);
        }
    }
    None
}
