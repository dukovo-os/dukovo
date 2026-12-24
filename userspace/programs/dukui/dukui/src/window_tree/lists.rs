// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window host asks of the window's lists and scrolls: a list's
//! widget by its path, to fill it with rows and take the commands it
//! sends, and scrolling a widget into sight for the focus and the screen
//! reader (sections 11.6 and 13.1).

use std::any::Any;

use dukui_render::geometry::{Point, Rect};

use crate::collection::ListWidget;
use crate::element::Act;
use crate::reconcile::Retained;
use crate::widget::Dirty;

use super::{WindowTree, mark_path};

impl WindowTree {
    /// The list widget at `path`, if the node there shows a list and its
    /// widget was built.
    pub(crate) fn list_mut(&mut self, path: &[usize]) -> Option<&mut ListWidget> {
        let mut node = self.root.as_mut()?;
        for &index in path {
            node = node.children.get_mut(index)?;
        }
        if let Some(list) = crate::collection::table_list(node) {
            return as_list(list);
        }
        as_list(node)
    }

    /// Calls `visit` with each list widget of the window and its path, in
    /// view order.
    pub(crate) fn each_list(&mut self, mut visit: impl FnMut(&[usize], &mut ListWidget)) {
        fn walk(
            node: &mut Retained,
            path: &mut Vec<usize>,
            visit: &mut dyn FnMut(&[usize], &mut ListWidget),
        ) {
            if let Some(list) = as_list(node) {
                visit(path, list);
            }
            for (index, child) in node.children.iter_mut().enumerate() {
                path.push(index);
                walk(child, path, visit);
                path.pop();
            }
        }
        if let Some(root) = self.root.as_mut() {
            walk(root, &mut Vec::new(), &mut visit);
        }
    }

    /// The commands of the widgets that tell the app the size the last
    /// layout gave them, each with its widget's path, in view order.
    pub(crate) fn sized(&mut self) -> Vec<(Vec<usize>, Act)> {
        fn walk(
            node: &mut Retained,
            scale: f64,
            path: &mut Vec<usize>,
            sent: &mut Vec<(Vec<usize>, Act)>,
        ) {
            let size = node.content.size;
            if let Some(act) = node.state.as_mut().and_then(|widget| widget.sized(size, scale)) {
                sent.push((path.clone(), act));
            }
            for (index, child) in node.children.iter_mut().enumerate() {
                path.push(index);
                walk(child, scale, path, sent);
                path.pop();
            }
        }
        let scale = self.env().device_scale();
        let mut sent = Vec::new();
        if let Some(root) = self.root.as_mut() {
            walk(root, scale, &mut Vec::new(), &mut sent);
        }
        sent
    }

    /// Whether a list wants rows it does not show, or goes on with a
    /// search.
    pub(crate) fn lists_ask(&mut self) -> bool {
        let mut asks = false;
        self.each_list(|_, list| asks |= list.asks());
        asks
    }

    /// Moves each list that follows the render thread's motion to where
    /// the motion is at `now`, laying it out again. Returns whether one
    /// moves.
    pub(crate) fn follow_lists(&mut self, now: u64) -> bool {
        let mut moving = Vec::new();
        self.each_list(|path, list| {
            if list.follow(now) {
                moving.push(path.to_vec());
            }
        });
        for path in &moving {
            self.relayout_at(path);
        }
        !moving.is_empty()
    }

    /// The list widget whose node has the serial `serial`, and its path.
    pub(crate) fn list_by_serial(&mut self, serial: u64) -> Option<(Vec<usize>, &mut ListWidget)> {
        let path = self.root.as_ref().and_then(|root| super::focus::find_serial(root, serial))?;
        let list = self.list_mut(&path)?;
        Some((path, list))
    }

    /// Has the node at `path` laid out again in the next layout, and the
    /// list of a table there, which holds its rows: a table laid out again
    /// lays out its list only when its columns change.
    pub(crate) fn relayout_at(&mut self, path: &[usize]) {
        let Some(root) = self.root.as_mut() else { return };
        let Some(node) =
            path.iter().try_fold(&mut *root, |node, index| node.children.get_mut(*index))
        else {
            return;
        };
        if let Some(list) = crate::collection::table_list(node) {
            list.dirty.merge(Dirty::ALL);
        }
        mark_path(root, path, Dirty::ALL);
    }

    /// Scrolls each scroll and list around the widget at `path` so the
    /// widget shows, the nearest first, as the focus moving onto it and
    /// the screen reader's ask to scroll it into sight do. Returns whether
    /// any moved.
    pub(crate) fn reveal(&mut self, path: &[usize]) -> bool {
        let Some(target) = self.node(path).map(|node| node.place) else { return false };
        let mut area = target;
        let mut moved = false;
        for depth in (0..path.len()).rev() {
            let around = &path[..depth];
            let Some(root) = self.root.as_mut() else { break };
            let mut node = &mut *root;
            for &index in around {
                node = &mut node.children[index];
            }
            let content = node.content;
            let Some(widget) = node.state.as_mut() else { continue };
            let from = area.origin - content.origin;
            let within = Rect::new(Point::new(from.x, from.y), area.size);
            if widget.reveal(within) {
                moved = true;
                mark_path(root, around, Dirty::ALL);
            }
            // An outer scroll brings into sight what of the area the inner
            // one shows.
            let place = self.node(around).map_or(area, |node| node.place);
            area = area.intersect(&place).unwrap_or(place);
        }
        moved
    }
}

/// `node`'s widget, if it is a list's.
fn as_list(node: &mut Retained) -> Option<&mut ListWidget> {
    let widget: &mut dyn Any = node.state.as_mut()?.as_mut();
    widget.downcast_mut::<ListWidget>()
}
