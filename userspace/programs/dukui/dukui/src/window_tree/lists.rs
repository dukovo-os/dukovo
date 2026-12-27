// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window host asks of the window's lists and scrolls: a list's
//! widget by its path, to fill it with rows and take the commands it
//! sends, and scrolling a widget into sight for the focus and the screen
//! reader (sections 11.6 and 13.1).

use std::any::Any;

use dukui_render::geometry::{Point, Rect, Vector};

use crate::collection::ListWidget;
use crate::controls::RichWidget;
use crate::key::ElementKey;
use crate::reconcile::Retained;
use crate::rich::BlockId;
use crate::widget::{Dirty, InSight};

use super::access::bounds;
use super::{WindowTree, mark_path, node_at_mut};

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
        let Some(root) = self.root.as_mut() else { return };
        for path in &self.paths.lists {
            if let Some(list) = node_at_mut(root, path).and_then(as_list) {
                visit(path, list);
            }
        }
    }

    /// Whether a list wants rows it does not show, or goes on with a
    /// search.
    pub(crate) fn lists_ask(&mut self) -> bool {
        let mut asks = false;
        self.each_list(|_, list| asks |= list.asks());
        asks
    }

    /// Has each list with rows beside its view that are not described yet
    /// take in a part of them in this frame.
    pub(crate) fn step_lists(&mut self) {
        self.each_list(|_, list| list.take_step());
    }

    /// Whether a list goes on describing rows in the next frame.
    pub(crate) fn lists_go_on(&mut self) -> bool {
        let mut on = false;
        self.each_list(|_, list| on |= list.is_behind() || list.asks());
        on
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
    /// the screen reader's ask to scroll it into sight do: where it is
    /// drawn, so an `.offset(..)` of it or of what is around it counts.
    /// Returns whether any moved.
    pub(crate) fn reveal(&mut self, path: &[usize]) -> bool {
        self.reveal_part(path, None)
    }

    /// Scrolls as [`WindowTree::reveal`] does to what each widget wants to
    /// show of itself.
    pub(crate) fn reveal_parts(&mut self) {
        for (path, part) in self.take_in_sight() {
            self.reveal_part(&path, Some(part));
        }
    }

    /// Has the text to read at `path` bring the block that `key` names to
    /// the top at its next layout. Returns whether there is such a text.
    pub(crate) fn reveal_block(&mut self, path: &[usize], key: &ElementKey) -> bool {
        let node = self.root.as_mut().and_then(|root| node_at_mut(root, path));
        let widget = node.and_then(|node| {
            let widget: &mut dyn Any = node.state.as_mut()?.as_mut();
            widget.downcast_mut::<RichWidget>()
        });
        let block = key.downcast::<BlockId>();
        widget.zip(block).map(|(widget, block)| widget.reveal_block(*block)).is_some()
    }

    fn reveal_part(&mut self, path: &[usize], part: Option<InSight>) -> bool {
        let drawn = |node: &Retained, area| node.transform.map_or(area, |by| bounds(by, area));
        let place = |node: &Retained| {
            let own = node.place;
            part.map_or(own, |it| {
                Rect::new(own.origin + Vector::new(it.area.left(), it.area.top()), it.area.size)
            })
        };
        let Some(target) = self.node(path).map(|node| drawn(node, place(node))) else {
            return false;
        };
        let to_top = part.is_some_and(|part| part.to_top);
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
            let mut within = Rect::new(Point::new(from.x, from.y), area.size);
            if to_top && from.y > 0.0 {
                // As if it went on below for as long as anything can, so that
                // it moves up to the edge and not just into view.
                within.size.height = f64::from(f32::MAX);
            }
            if widget.reveal(within) {
                moved = true;
                mark_path(root, around, Dirty::ALL);
            }
            // An outer scroll brings into sight what of the area the inner
            // one shows.
            let Some(node) = self.node(around) else { continue };
            area = node.turn.map_or(area, |turn| bounds(turn, area));
            area = drawn(node, area.intersect(&node.place).unwrap_or(node.place));
        }
        moved
    }
}

/// `node`'s widget, if it is a list's.
pub(super) fn as_list(node: &mut Retained) -> Option<&mut ListWidget> {
    let widget: &mut dyn Any = node.state.as_mut()?.as_mut();
    widget.downcast_mut::<ListWidget>()
}
