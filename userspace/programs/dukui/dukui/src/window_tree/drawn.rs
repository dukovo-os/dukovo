// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a check of a window's picture asks of its tree: whose element drew
//! something, what the clips around that element leave of it, and which of
//! them cut it off for good.
//!
//! A clip that scrolls hides what a person can bring back. Any other clip,
//! and the edge of the window, cuts off what is past it.

use std::collections::HashMap;
use std::panic::Location;

use dukui_render::geometry::Rect;

use super::paint::clip_of;
use super::{WindowTree, focus, window_place};
use crate::reconcile::Retained;

/// The kinds of element that scroll what they hold, by their names.
const SCROLLS: [&str; 3] = ["scroll", "list", "table"];

/// The kinds of element whose children are meant to cover each other.
const STACKS: [&str; 2] = ["stack", "overlay"];

/// Where DukUI's own files are, as the compiler names them.
const OWN: &str = file!().split_at(file!().len() - "window_tree/drawn.rs".len()).0;

/// What a person sees of something that is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Seen {
    /// This part: all of it, or what is not scrolled away.
    Part(Rect),
    /// Nothing: it is scrolled away, or what holds it is closed.
    Nothing,
    /// This part, as an element around it or the window ends before it does.
    Cut(Rect),
}

impl WindowTree {
    /// The path of each element that shows, by its serial.
    pub(crate) fn shown_paths(&self) -> HashMap<u64, Vec<usize>> {
        let mut paths = HashMap::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, path| {
                paths.insert(node.serial, path.to_vec());
            });
        }
        paths
    }

    /// The path of the element that the reader knows by each number: its
    /// own, or that of a part of it.
    pub(crate) fn numbered_paths(&self) -> HashMap<u32, Vec<usize>> {
        let mut paths = HashMap::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, path| {
                let parts = node.part_ids.iter().map(|(_, number)| *number);
                for number in parts.chain(node.access_id) {
                    paths.insert(number, path.to_vec());
                }
            });
        }
        paths
    }

    /// The path and the number of each element that the reader knows, but
    /// for the parts of one.
    pub(crate) fn numbered_elements(&self) -> Vec<(Vec<usize>, u32)> {
        let mut elements = Vec::new();
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, path| {
                elements.extend(node.access_id.map(|number| (path.to_vec(), number)));
            });
        }
        elements
    }

    /// Where the surface that shows the element at `path` ends, in the
    /// window: the window's own edge, or that of a popup or a dialog.
    pub(crate) fn end_of(&self, path: &[usize]) -> Rect {
        let surface = self.layer_of(path).and_then(|layer| self.window_place(&[layer, 0]));
        surface.unwrap_or_else(|| self.area())
    }

    /// Whether the element at `path` is behind a modal dialog.
    pub(crate) fn behind_modal(&self, path: &[usize]) -> bool {
        self.modal.is_some_and(|modal| path.first().is_none_or(|layer| *layer < modal))
    }

    /// What a person sees of `drawn`, a rectangle of the window that the
    /// element at `path` draws in, when a part of less than `hair` is not
    /// missed. `end` is where the surface it is on ends.
    pub(crate) fn seen_of(&self, path: &[usize], drawn: Rect, end: Rect, hair: f64) -> Seen {
        let mut seen = drawn;
        let mut cut = false;
        let around = (0..=path.len()).rev().filter_map(|depth| {
            let node = self.node(&path[..depth])?;
            clip_of(node)?;
            Some((SCROLLS.contains(&node.name), self.window_place(&path[..depth])?))
        });
        for (scrolls, place) in around.chain([(false, end)]) {
            let Some(left) = seen.intersect(&place) else { return Seen::Nothing };
            cut |= !scrolls
                && (left.width() < seen.width() - hair || left.height() < seen.height() - hair);
            seen = left;
        }
        if cut { Seen::Cut(seen) } else { Seen::Part(seen) }
    }

    /// Whether the elements at `one` and `other` are meant to be where the
    /// other is: one holds the other, or what holds both stacks them.
    pub(crate) fn may_cover(&self, one: &[usize], other: &[usize]) -> bool {
        let shared = one.iter().zip(other).take_while(|(one, other)| one == other).count();
        shared == one.len()
            || shared == other.len()
            || self.node(&one[..shared]).is_some_and(|node| STACKS.contains(&node.name))
    }

    /// Whether the tooltip of the element at `path`, or of one around it,
    /// has all of `words`.
    pub(crate) fn tooltip_says(&self, path: &[usize], words: &str) -> bool {
        (0..=path.len()).filter_map(|depth| self.node(&path[..depth])).any(|node| {
            let tooltip = node.modifiers.tooltip.as_ref();
            tooltip.is_some_and(|tooltip| self.env.text(tooltip).contains(words))
        })
    }

    /// Where the app's code made the element at `path`: DukUI makes the
    /// parts of its own elements, whose places say nothing to the app's
    /// developer, so the nearest around it that the app made. Only a debug
    /// build knows.
    pub(crate) fn made_by_app(&self, path: &[usize]) -> Option<&'static Location<'static>> {
        let made = |node: &Retained| node.made.place().filter(|made| !made.file().starts_with(OWN));
        (0..=path.len()).rev().find_map(|depth| self.node(&path[..depth]).and_then(made))
    }

    /// Where the element at `path` is in the window, in points.
    pub(crate) fn place_in_points(&self, path: &[usize]) -> Option<[i32; 4]> {
        let place = window_place(self.root.as_ref()?, path)?;
        Some(self.in_points(place))
    }

    /// `rect` of the window in points.
    pub(crate) fn in_points(&self, rect: Rect) -> [i32; 4] {
        // A cast of a float saturates, so a place past any screen's is the
        // farthest there is.
        #[expect(clippy::cast_possible_truncation, reason = "a place in a window")]
        let points = |logical: f64| (logical * self.env.text_size).round() as i32;
        [points(rect.left()), points(rect.top()), points(rect.width()), points(rect.height())]
    }
}
