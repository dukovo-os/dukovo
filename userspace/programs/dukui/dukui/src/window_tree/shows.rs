// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How much of an element shows, for what the window server draws in its
//! place (`host/terminal_pane.rs`).

use dukui_render::geometry::Rect;

use super::paint::clip_of;
use super::{WindowTree, window_place};

impl WindowTree {
    /// Whether the element at `path` is behind a modal dialog.
    pub(crate) fn behind_modal(&self, path: &[usize]) -> bool {
        self.modal.is_some_and(|modal| path.first().is_none_or(|layer| *layer < modal))
    }

    /// What the window and the clips around the element at `path` leave of
    /// `place`, a rectangle of the window that it draws in.
    pub(crate) fn part_that_shows(&self, path: &[usize], place: Rect) -> Option<Rect> {
        let root = self.root.as_ref()?;
        let mut node = root;
        let mut shows = place.intersect(&self.area())?;
        for depth in 0..=path.len() {
            if clip_of(node).is_some() {
                shows = shows.intersect(&window_place(root, &path[..depth])?)?;
            }
            if let Some(index) = path.get(depth) {
                node = node.children.get(*index)?;
            }
        }
        Some(shows)
    }
}
