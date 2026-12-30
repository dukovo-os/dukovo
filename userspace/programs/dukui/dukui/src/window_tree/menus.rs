// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window host asks of the widgets that show menus: which menus
//! wait for the window's answer, and the answer (section 20.1 of the
//! design). See `host/menus.rs` for what the answer is made of.

use super::{WindowTree, focus, mark_path};
use crate::controls::menu::{Ask, Spec};
use crate::widget::Dirty;

impl WindowTree {
    /// The menus that wait for the window, each with the path of the
    /// widget that shows it, in tree order.
    pub(crate) fn menu_asks(&self) -> Vec<(Vec<usize>, Ask)> {
        let mut asks = Vec::new();
        self.each_wanting(&mut |node, path| {
            if let Some(ask) = node.state.as_ref().and_then(|widget| widget.menu_ask()) {
                asks.push((path.to_vec(), ask));
            }
        });
        asks
    }

    /// Whether one of the widgets of `chain` has a context menu.
    pub(crate) fn opens_menu(&self, chain: &[Vec<usize>]) -> bool {
        chain.iter().any(|path| {
            self.retained(path)
                .and_then(|node| node.state.as_ref())
                .is_some_and(|widget| widget.opens_menu())
        })
    }

    /// Gives the widget at `path` the entries it asked for.
    pub(crate) fn menu_give(&mut self, path: &[usize], entries: Vec<Spec>) {
        let Some(root) = self.root.as_mut() else { return };
        let mut node = &mut *root;
        for &index in path {
            let Some(child) = node.children.get_mut(index) else { return };
            node = child;
        }
        if let Some(widget) = node.state.as_mut() {
            widget.menu_give(entries);
            mark_path(root, path, Dirty::ALL);
        }
    }

    /// The path of the window's menu bar, if it has one.
    pub(crate) fn menu_bar_path(&self) -> Option<Vec<usize>> {
        let root = self.root.as_ref()?;
        let mut found = None;
        focus::walk(root, &mut Vec::new(), &mut |node, path| {
            if found.is_none()
                && node.name == "menu_bar"
                && path.first().is_some_and(|first| *first == 0)
            {
                found = Some(path.to_vec());
            }
        });
        found
    }

    /// The standard commands the widgets at `path` and around it handle,
    /// each with whether it can run now: the nearest offer of each, as a
    /// list inside a page takes Back before the page stack (section 9.8).
    pub(crate) fn standards_at(
        &self,
        path: &[usize],
    ) -> Vec<(crate::Standard, crate::CommandState)> {
        let mut offered: Vec<(crate::Standard, crate::CommandState)> = Vec::new();
        for depth in (0..=path.len()).rev() {
            let Some(widget) = self.node(&path[..depth]).and_then(|node| node.state.as_ref())
            else {
                continue;
            };
            for (standard, state) in widget.standards() {
                if !offered.iter().any(|(nearer, _)| *nearer == standard) {
                    offered.push((standard, state));
                }
            }
        }
        offered
    }

    /// The number of the widget at `path`, if the edits of its text go to the
    /// app ([`AnyWidget::sends_edits`](crate::widget::AnyWidget::sends_edits)),
    /// and whether the person changed that text.
    pub(crate) fn sends_edits(&self, path: &[usize]) -> Option<(u64, bool)> {
        let node = self.node(path)?;
        let widget = node.state.as_ref()?;
        widget.sends_edits().then(|| (node.serial, widget.is_changed()))
    }

    /// The path of the nearest widget at `path` or around it that handles
    /// `standard`, which a key, a menu or the palette that reaches it
    /// sends it to.
    pub(crate) fn standard_offer(
        &self,
        path: &[usize],
        standard: crate::Standard,
    ) -> Option<Vec<usize>> {
        (0..=path.len()).rev().map(|depth| &path[..depth]).find_map(|around| {
            let widget = self.node(around)?.state.as_ref()?;
            widget
                .standards()
                .iter()
                .any(|(offered, _)| *offered == standard)
                .then(|| around.to_vec())
        })
    }
}
