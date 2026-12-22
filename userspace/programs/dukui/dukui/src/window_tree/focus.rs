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
//! items.
//!
//! The focus is held by path and by the serial of its node, which a node
//! keeps from view to view while it matches (`reconcile`). After each view
//! is shown, [`WindowTree::refocus`] finds the node again by its serial;
//! when it is gone, the focus moves to what took its place. When the focus
//! lands somewhere wrong, compare the window's stops (`stops`) with the
//! view: an unplaced node or one whose widget is disabled is no stop.

use std::collections::HashMap;

use crate::reconcile::Retained;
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

/// The window's focus: where it is, the serial of its node, and the item
/// each group last had focused.
#[derive(Debug, Default)]
pub(crate) struct Held {
    pub(crate) path: Option<Vec<usize>>,
    serial: Option<u64>,
    /// For a group, by its node's serial: its focused item's path under it.
    remembered: HashMap<u64, Vec<usize>>,
    /// Whether the ring shows: after the keyboard moved the focus or was
    /// typed with, until the pointer or a touch is used.
    pub(crate) ring: bool,
}

impl WindowTree {
    /// The path of the widget with the focus.
    pub(crate) fn focus(&self) -> Option<&[usize]> {
        self.focus.path.as_deref()
    }

    /// Whether the focus ring shows.
    pub(crate) fn ring_shown(&self) -> bool {
        self.focus.ring && self.focus.path.is_some()
    }

    /// Shows the ring after the keyboard was used, and hides it after the
    /// pointer or a touch was (section 16.1).
    pub(crate) fn show_ring(&mut self, shown: bool) {
        if self.focus.ring != shown {
            self.focus.ring = shown;
            self.repaint_focus();
        }
    }

    /// Gives the focus to the widget at `path`, or takes it from every
    /// widget. Returns the move when the focus is somewhere else now.
    pub(crate) fn set_focus(&mut self, path: Option<Vec<usize>>) -> Option<Moved> {
        self.give_focus(path, true)
    }

    /// Gives the focus as [`WindowTree::set_focus`] does, scrolling what
    /// takes it into sight only if `reveals`.
    fn give_focus(&mut self, path: Option<Vec<usize>>, reveals: bool) -> Option<Moved> {
        if path == self.focus.path {
            return None;
        }
        self.repaint_focus();
        let from = self.focus.path.take();
        let serial = path.as_deref().and_then(|path| self.retained(path)).map(|node| node.serial);
        self.focus.serial = serial;
        self.focus.path.clone_from(&path);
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

    /// The window's regions that F6 goes round, in view order, each with
    /// the stop the focus lands on: the widgets that answer `region()`
    /// and hold a stop. Surfaces have none.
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
        let Some(root) = &self.root else { return Vec::new() };
        let mut wholes = Vec::new();
        walk(root, &mut Vec::new(), &mut wholes);
        let stops = self.stops();
        wholes
            .into_iter()
            .filter(|whole| {
                whole
                    .first()
                    .is_none_or(|first| self.surfaces_from.is_none_or(|from| *first < from))
            })
            .filter_map(|whole| {
                let landing = stops.iter().find(|stop| stop.whole.starts_with(&whole))?;
                Some((whole, landing.landing.clone()))
            })
            .collect()
    }

    /// Moves the focus one `step`. Tab and Shift+Tab go round the window's
    /// stops; an arrow moves among the items of the group the focus is in,
    /// and stops at either end. None when the focus did not move.
    pub(crate) fn move_focus(&mut self, step: Step) -> Option<Moved> {
        let root = self.root.as_ref()?;
        let mut chooses = false;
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
                let next = match (at, step) {
                    (_, _) if count == 0 => return None,
                    (None, Step::Next) => 0,
                    (None, _) => count - 1,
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
                let at = items.iter().position(|item| *item == focused)?;
                let forward = step == Step::Forward;
                let next = if forward { at.checked_add(1) } else { at.checked_sub(1) }?;
                items.get(next)?.clone()
            }
        };
        self.set_focus(Some(target)).map(|moved| Moved { chooses, ..moved })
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
    /// `.initial_focus()`, else the first stop.
    pub(crate) fn focus_first(&mut self) -> Option<Moved> {
        // The window's scrolls are where the last run left them, which the
        // focus may have been scrolled out of.
        if let Some(target) = self.returning_focus() {
            return self.give_focus(Some(target), false);
        }
        let target =
            self.marked_within(&[]).or_else(|| self.stops().first().map(|s| s.landing.clone()))?;
        self.set_focus(Some(target))
    }

    /// The first widget within the element at `path` marked
    /// `.initial_focus()` that takes the focus, as a page a stack shows
    /// gives it the focus.
    pub(crate) fn marked_within(&self, path: &[usize]) -> Option<Vec<usize>> {
        let node = node_at(self.root.as_ref()?, path)?;
        let mut marked = None;
        walk(node, &mut path.to_vec(), &mut |node, at| {
            if marked.is_none() && node.modifiers.initial_focus && focusable(node) != Focus::None {
                marked = Some(at.to_vec());
            }
        });
        marked
    }

    /// Finds the focused node again after a view was shown. Where it has
    /// gone, the focus moves to what took its place (section 16.1): in a
    /// group, the item now at its place or the one before; elsewhere the
    /// next stop among its siblings, else the one before, else the first
    /// stop inside the nearest node around it that holds one. Returns the
    /// move when the focus is somewhere else now.
    pub(crate) fn refocus(&mut self) -> Option<Moved> {
        let (Some(root), Some(serial), Some(old)) =
            (self.root.as_ref(), self.focus.serial, self.focus.path.clone())
        else {
            return None;
        };
        if let Some(path) = find_serial(root, serial) {
            let moved = path != old;
            self.focus.path = Some(path);
            if moved {
                self.repaint_focus();
            }
            return None;
        }
        let target = taking_place(root, &old);
        self.repaint_focus();
        self.focus.serial =
            target.as_deref().and_then(|path| self.retained(path)).map(|node| node.serial);
        self.focus.path.clone_from(&target);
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
        // has the focus, and the window's round passes its surfaces by.
        if let Some(first) = self.surfaces_from {
            let surface_of = |path: &[usize]| path.first().copied().filter(|index| *index >= first);
            let within = self.focus.path.as_deref().and_then(surface_of);
            stops.retain(|stop| surface_of(&stop.whole) == within);
        }
        stops
    }

    /// Notes `path` as the focused item of every group above it.
    fn remember(&mut self, path: &[usize]) {
        let Some(root) = &self.root else { return };
        let mut node = root;
        for (depth, &index) in path.iter().enumerate() {
            if focusable(node).is_group() {
                self.focus.remembered.insert(node.serial, path[depth..].to_vec());
            }
            let Some(child) = node.children.get(index) else { return };
            node = child;
        }
    }

    /// Marks the focused widget's place for repainting, where its ring is.
    fn repaint_focus(&mut self) {
        if let Some(path) = self.focus.path.clone() {
            self.damage_path(path);
        }
    }

    /// Gives the focus to the deepest widget of `chain`, the widgets under
    /// a press with the deepest first, that takes it, as a press does: a
    /// press on what takes no focus leaves the focus where it was.
    pub(crate) fn focus_pressed(&mut self, chain: &[Vec<usize>]) -> Option<Moved> {
        let path = chain
            .iter()
            .find(|path| self.retained(path).is_some_and(|node| focusable(node) == Focus::Stop))?;
        self.set_focus(Some(path.clone()))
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
    /// screen reader's focus on a list's row gives it to the list.
    pub(crate) fn focus_at_or_around(&mut self, path: &[usize]) -> Option<Moved> {
        let found = self.stop_within(path).or_else(|| {
            (0..path.len()).rev().map(|end| &path[..end]).find_map(|around| {
                let node = self.retained(around)?;
                (focusable(node) == Focus::Stop).then(|| around.to_vec())
            })
        })?;
        self.set_focus(Some(found))
    }

    /// The first stop within the element at `path`, itself first.
    pub(crate) fn stop_within(&self, path: &[usize]) -> Option<Vec<usize>> {
        let node = node_at(self.root.as_ref()?, path)?;
        let mut found = None;
        walk(node, &mut path.to_vec(), &mut |node, at| {
            if found.is_none() && focusable(node) == Focus::Stop {
                found = Some(at.to_vec());
            }
        });
        found
    }

    fn retained(&self, path: &[usize]) -> Option<&Retained> {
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
    node.state.as_ref().map_or(Focus::None, |widget| widget.focus())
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
            if let Some(first) = landing.or_else(|| items.first().cloned()) {
                let landing = path.iter().chain(&first).copied().collect();
                stops.push(Stop { whole: path.clone(), landing });
            }
            return;
        }
        Focus::None => {}
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        gather(child, path, remembered, stops);
        path.pop();
    }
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

/// The node at `path`, if the last layout placed it and every node above
/// it: what a loading placeholder unplaces keeps its own marks.
fn placed_at<'a>(root: &'a Retained, path: &[usize]) -> Option<&'a Retained> {
    let mut node = root;
    for &index in path {
        node = node.children.get(index).filter(|child| child.laid.placed)?;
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
    if !node.laid.placed {
        return None;
    }
    if node.serial == serial {
        return Some(Vec::new());
    }
    for (index, child) in node.children.iter().enumerate() {
        if let Some(mut path) = find_serial(child, serial) {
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

/// Where the focus goes when the node it was on at `old` has left the
/// view.
fn taking_place(root: &Retained, old: &[usize]) -> Option<Vec<usize>> {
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
            let mut path = parent.to_vec();
            path.push(at);
            let mut found = Vec::new();
            item_paths(child, &mut path, &mut found);
            if at >= index { after.extend(found) } else { before.extend(found) }
        }
        if let Some(found) = after.into_iter().next().or_else(|| before.pop()) {
            return Some(found);
        }
    }
    None
}
