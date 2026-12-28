// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window host asks of the window's plain scrolls: following a
//! coast the render thread runs, finding a scroll by its node, and moving
//! a scroll or a list to one of its edges (sections 11.6 and 35.4). A
//! list's counterparts are in `lists`.

use std::any::Any;

use dukui_render::geometry::Vector;

use crate::layout::{Edge, ScrollWidget};
use crate::reconcile::Retained;

use super::{WindowTree, node_at_mut};

impl WindowTree {
    /// Moves each scroll that follows the render thread's motion to where
    /// the motion is at `now`, laying it out again. Returns whether one
    /// moves.
    pub(crate) fn follow_scrolls(&mut self, now: u64) -> bool {
        let mut moving = Vec::new();
        self.each_scroll(|path, scroll| {
            if scroll.follow(now) {
                moving.push(path.to_vec());
            }
        });
        for path in &moving {
            self.relayout_at(path);
        }
        !moving.is_empty()
    }

    /// Has each list and scroll that moves on its own be where it was
    /// going, as the render thread that moved it is gone.
    pub(crate) fn stop_scrolls(&mut self) {
        // By the end of time every motion has arrived.
        self.follow_lists(u64::MAX);
        self.follow_scrolls(u64::MAX);
        self.each_list(|_, list| list.unmoved());
        self.each_scroll(|_, scroll| scroll.unmoved());
    }

    /// Calls `visit` with each scroll widget, at its path, in view order.
    pub(crate) fn each_scroll(&mut self, mut visit: impl FnMut(&[usize], &mut ScrollWidget)) {
        let Some(root) = self.root.as_mut() else { return };
        for path in &self.paths.scrolls {
            if let Some(scroll) = node_at_mut(root, path).and_then(as_scroll) {
                visit(path, scroll);
            }
        }
    }

    /// Where the scroll at `path` is, if the node there is one.
    pub(super) fn scroll_offset(&mut self, path: &[usize]) -> Option<Vector> {
        self.scroll_mut(path).map(|scroll| scroll.offset())
    }

    /// Has the scroll at `path` be at `offset` again.
    pub(super) fn put_scroll_back(&mut self, path: &[usize], offset: Vector) {
        if let Some(scroll) = self.scroll_mut(path) {
            scroll.put_back(offset);
            self.relayout_at(path);
        }
    }

    /// The scroll widget whose node has the serial `serial`, and its path.
    pub(crate) fn scroll_by_serial(
        &mut self,
        serial: u64,
    ) -> Option<(Vec<usize>, &mut ScrollWidget)> {
        let path = self.root.as_ref().and_then(|root| super::focus::find_serial(root, serial))?;
        let scroll = self.scroll_mut(&path)?;
        Some((path, scroll))
    }

    /// Has the scroll or the list at `path` move to `edge` in the next
    /// layout, as `cx.scroll_to` asks. None where no scroll or list is;
    /// else whether it scrolls along that edge.
    pub(crate) fn scroll_to(&mut self, path: &[usize], edge: Edge) -> Option<bool> {
        let along = match self.scroll_mut(path) {
            Some(scroll) => scroll.scroll_to(edge),
            None => self.list_mut(path)?.scroll_to(edge),
        };
        if along {
            self.relayout_at(path);
        }
        Some(along)
    }

    /// The scroll widget at `path`, if the node there is a scroll and its
    /// widget was built.
    fn scroll_mut(&mut self, path: &[usize]) -> Option<&mut ScrollWidget> {
        let mut node = self.root.as_mut()?;
        for &index in path {
            node = node.children.get_mut(index)?;
        }
        as_scroll(node)
    }
}

/// `node`'s widget, if it is a scroll's.
pub(super) fn as_scroll(node: &mut Retained) -> Option<&mut ScrollWidget> {
    let widget: &mut dyn Any = node.state.as_mut()?.as_mut();
    widget.downcast_mut::<ScrollWidget>()
}
