// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a check of a window's picture asks of its tree: whose element drew
//! something, what the clips around that element leave of it, and which of
//! them cut it off for good.
//!
//! A clip that scrolls hides what a person can bring back. Any other clip,
//! and the edge of the window, cuts off what is past it.

use std::any::Any;
use std::collections::HashMap;
use std::panic::Location;

use dukui_render::geometry::{self, Point, Rect};

use super::paint::{clip_of, reach};
use super::{WindowTree, access, focus, placed, window_place};
use crate::collection::ListWidget;
use crate::layout::PageTurn;
use crate::reconcile::Retained;

/// The kinds of element that scroll what they hold, by their names.
const SCROLLS: [&str; 3] = ["scroll", "list", "table"];

/// The kinds of element whose children are meant to cover each other. The
/// root of a window stacks the bar at its foot and its notices on the app's
/// view.
const STACKS: [&str; 3] = ["stack", "overlay", "root"];

/// The kinds of element that show something and may have no words for it.
const DRAWINGS: [&str; 7] = ["avatar", "canvas", "icon", "image", "meter", "progress", "swatch"];

/// How far a side may lean and still be upright, in logical pixels.
const SLACK: f64 = 1e-6;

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

    /// How much of what scrolls down its height leaves out, at most, in
    /// logical pixels.
    pub(crate) fn left_out(&mut self) -> f64 {
        let mut left_out = 0.0_f64;
        self.each_scroll(|_, scroll| left_out = left_out.max(scroll.left_out()));
        self.each_list(|_, list| left_out = left_out.max(list.left_out()));
        left_out
    }

    /// Has each thing that scrolls show another part of what it holds.
    /// Returns whether one does.
    pub(crate) fn turn_pages(&mut self, turn: PageTurn) -> bool {
        let mut turned = Vec::new();
        self.each_scroll(|path, scroll| {
            if scroll.turn_page(turn) {
                turned.push(path.to_vec());
            }
        });
        self.each_list(|path, list| {
            if list.turn_page(turn) {
                turned.push(path.to_vec());
            }
        });
        for path in &turned {
            self.relayout_at(path);
        }
        !turned.is_empty()
    }

    /// Whether something that scrolls holds the element at `path`.
    pub(crate) fn is_scrolled(&self, path: &[usize]) -> bool {
        let mut around = (0..path.len()).filter_map(|depth| self.node(&path[..depth]));
        around.any(|node| SCROLLS.contains(&node.name))
    }

    /// Whether an element shows that draws something with no words.
    pub(crate) fn has_drawing(&self) -> bool {
        let mut has = false;
        if let Some(root) = &self.root {
            focus::walk(root, &mut Vec::new(), &mut |node, _| has |= DRAWINGS.contains(&node.name));
        }
        has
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
    /// other is: one holds the other, what holds both stacks them, or one
    /// is the header at the top of a list, under which its rows scroll.
    pub(crate) fn may_cover(&self, one: &[usize], other: &[usize]) -> bool {
        let shared = one.iter().zip(other).take_while(|(one, other)| one == other).count();
        if shared == one.len() || shared == other.len() {
            return true;
        }
        self.node(&one[..shared]).is_some_and(|node| {
            let widget: Option<&dyn Any> = node.state.as_deref().map(|widget| widget as _);
            let header = widget
                .and_then(|widget| widget.downcast_ref::<ListWidget>())
                .and_then(ListWidget::header_at_top);
            STACKS.contains(&node.name)
                || header.is_some_and(|at| one[shared] == at || other[shared] == at)
        })
    }

    /// Whether the shadow of something that stands over the element at `path`,
    /// as a note over the page does, falls on `part` of the window.
    pub(crate) fn is_in_a_shadow(&self, path: &[usize], part: &Rect) -> bool {
        let Some(root) = &self.root else { return false };
        let mut falls = false;
        focus::walk(root, &mut Vec::new(), &mut |node, above| {
            let above: &[usize] = above;
            let stands_over =
                above > path && !above.starts_with(path) && self.may_cover(above, path);
            if node.modifiers.shadow.is_none() || !stands_over {
                return;
            }
            let reach = reach(node.modifiers.shadow, self.env().tokens());
            let place = self.window_place(above).map(|place| place.outset(reach));
            falls |= place.is_some_and(|place| place.intersect(part).is_some());
        });
        falls
    }

    /// Whether `one` and `other`, what shows of two elements, each with its
    /// element's path, are beside each other or meet by no more than `hair`.
    /// They are upright rectangles, and what shows of a turned element is in
    /// a part of its own.
    pub(crate) fn apart(
        &self,
        one: (&[usize], &Rect),
        other: (&[usize], &Rect),
        hair: f64,
    ) -> bool {
        let shape = |(path, part): (&[usize], &Rect)| {
            let upright =
                |[a, b, ..]: &[Point; 4]| (a.x - b.x).abs().min((a.y - b.y).abs()) < SLACK;
            let element = self.root.as_ref().and_then(|root| placed(root, path));
            element
                .map(|(to_window, node)| access::corners(to_window, node.place))
                .filter(|corners| !upright(corners))
                .unwrap_or_else(|| access::corners(geometry::Transform::identity(), *part))
        };
        let (one, other) = (shape(one), shape(other));
        between(&one, &other, hair) || between(&other, &one, hair)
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

/// Whether a line along a side of `shape` runs between it and `other`, but
/// for less than `hair` of them. Two shapes with straight sides are apart
/// when one has such a side.
fn between(shape: &[Point; 4], other: &[Point; 4], hair: f64) -> bool {
    let [a, b, _, d] = shape;
    [(a, b), (a, d)].into_iter().any(|(from, to)| {
        let (x, y) = (from.y - to.y, to.x - from.x);
        let length = x.hypot(y).max(SLACK);
        let span = |corners: &[Point; 4]| {
            let far = corners.map(|corner| (corner.x * x + corner.y * y) / length);
            (far.into_iter().fold(f64::MAX, f64::min), far.into_iter().fold(f64::MIN, f64::max))
        };
        let ((low, high), (other_low, other_high)) = (span(shape), span(other));
        high.min(other_high) - low.max(other_low) <= hair
    })
}
