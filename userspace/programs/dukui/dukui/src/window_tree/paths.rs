// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the view that shows has the widgets the window asks something of
//! many times a frame: the lists, the scrolls, those that may show a
//! surface or wait for the window, and those that tell the app their size.
//! Only another view moves them, so each is found once a view and not by a
//! walk through all of it each time.

use crate::element::Act;
use crate::reconcile::Retained;
#[cfg(test)]
use crate::widget::AnyWidget;

use super::lists::as_list;
use super::scrolls::as_scroll;
use super::{WindowTree, focus};

/// The paths of those widgets, each kind in view order.
#[derive(Debug, Default)]
pub(super) struct Paths {
    pub(super) lists: Vec<Vec<usize>>,
    pub(super) scrolls: Vec<Vec<usize>>,
    /// Those that say they want the window (`AnyWidget::wants_window`),
    /// and those that open a popover.
    pub(super) wanting: Vec<Vec<usize>>,
    /// Those that may tell the app their size (`AnyWidget::tells_size`).
    telling: Vec<Vec<usize>>,
}

impl Paths {
    /// Those of the view whose root is `root`, all of whose widgets are
    /// built.
    pub(super) fn of(root: &mut Retained) -> Paths {
        fn walk(node: &mut Retained, path: &mut Vec<usize>, found: &mut Paths) {
            if as_list(node).is_some() {
                found.lists.push(path.clone());
            } else if as_scroll(node).is_some() {
                found.scrolls.push(path.clone());
            }
            if wants_window(node) {
                found.wanting.push(path.clone());
            }
            if node.state.as_ref().is_some_and(|widget| widget.tells_size()) {
                found.telling.push(path.clone());
            }
            for (index, child) in node.children.iter_mut().enumerate() {
                path.push(index);
                walk(child, path, found);
                path.pop();
            }
        }
        let mut found = Paths::default();
        walk(root, &mut Vec::new(), &mut found);
        found
    }
}

impl WindowTree {
    /// Calls `visit` with each widget that may show a surface or wait for
    /// the window, at its path, in view order, but not with one the last
    /// layout left out.
    pub(super) fn each_wanting(&self, visit: &mut dyn FnMut(&Retained, &[usize])) {
        let Some(root) = self.root.as_ref() else { return };
        debug_assert!(self.wanting_are_all(), "a widget wants the window and does not say so");
        for path in &self.paths.wanting {
            if let Some(node) = placed_at(root, path) {
                visit(node, path);
            }
        }
    }

    /// Has `look` look at the first of those widgets, for a test of what it
    /// holds.
    #[cfg(test)]
    pub(crate) fn first_wanting<T>(&self, look: impl FnOnce(&dyn AnyWidget) -> T) -> T {
        let (mut look, mut found) = (Some(look), None);
        self.each_wanting(&mut |node, _| {
            if let (Some(widget), Some(look)) = (&node.state, look.take()) {
                found = Some(look(widget.as_ref()));
            }
        });
        found.expect("a widget that wants the window")
    }

    /// The commands of the widgets that tell the app the size the last
    /// layout gave them, each with its widget's path, in view order, but not
    /// of one it left out.
    pub(crate) fn sized(&mut self) -> Vec<(Vec<usize>, Act)> {
        let scale = self.env().device_scale();
        let mut sent = Vec::new();
        let Some(root) = self.root.as_mut() else { return sent };
        for path in &self.paths.telling {
            if let Some(node) = placed_at_mut(root, path)
                && let Some(widget) = &mut node.state
                && let Some(act) = widget.sized(node.content.size, scale)
            {
                sent.push((path.clone(), act));
            }
        }
        sent
    }

    /// Whether every widget that has a surface, or waits for the window or
    /// its clock, is among those the window asks.
    fn wanting_are_all(&self) -> bool {
        let Some(root) = self.root.as_ref() else { return true };
        let mut all = true;
        focus::walk(root, &mut Vec::new(), &mut |node, _| {
            let asks = node.state.as_ref().is_some_and(|widget| {
                widget.surface().is_some()
                    || widget.menu_ask().is_some()
                    || widget.suggestions_ask().is_some()
                    || widget.due().is_some()
            });
            all &= !asks || wants_window(node);
        });
        all
    }
}

/// Whether the window asks `node` after each layout.
fn wants_window(node: &Retained) -> bool {
    node.modifiers.popover.is_some()
        || node.live.is_some()
        || node.state.as_ref().is_some_and(|widget| widget.wants_window())
}

/// The node at `path` of `root`, if the last layout placed it and all it
/// is in.
fn placed_at<'a>(root: &'a Retained, path: &[usize]) -> Option<&'a Retained> {
    let placed = |node: &&Retained| node.laid.placed;
    path.iter().try_fold(Some(root).filter(placed)?, |node, &index| {
        node.children.get(index).filter(placed)
    })
}

/// The same, to change it.
fn placed_at_mut<'a>(root: &'a mut Retained, path: &[usize]) -> Option<&'a mut Retained> {
    let placed = |node: &&mut Retained| node.laid.placed;
    path.iter().try_fold(Some(root).filter(placed)?, |node, &index| {
        node.children.get_mut(index).filter(placed)
    })
}
