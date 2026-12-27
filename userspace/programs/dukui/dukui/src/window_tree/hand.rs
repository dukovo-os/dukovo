// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person's hand holds: the elements with `.lifted(..)`, which go
//! with a pan (`host/pan.rs`), and those still on their way to their places,
//! all drawn above everything else in the window.
//!
//! The paint walk passes such a node by and notes it
//! ([`PaintWalk::raised`]). Once all others are drawn, each is recorded at
//! rest into a layer of its own over all that the window has, in the order
//! of the view, those in the hand last. The clips around a node do not cut
//! it then. A move of the hand changes only where those layers are: the view
//! is not built again, nothing is laid out, and the window's scene and the
//! layers' stay as they are ([`WindowTree::take_hand_moves`]). In a window
//! that draws its motions flat, as a `TestApp`'s, each move paints again, and
//! so it does for what stays among its neighbors: in a scroll, or in what is
//! itself turned, moved or faded.
//!
//! How the nodes get from the hand to their places is the motion book's
//! (`motion.rs`). When a held element does not follow the pointer, look
//! whether the view the pan's start left says `.lifted(true)` for it.

use std::cell::RefCell;
use std::collections::HashSet;

use dukui_render::geometry::{Point, Rect, Size, Vector};

use super::env::{Direction, Env, Inherited};
use super::paint::{self, PaintWalk};
use super::{WindowTree, above, hit, mark_path};
use crate::key::ModelKey;
use crate::reconcile::Retained;
use crate::render::{ElementLayer, Painter};
use crate::widget::Dirty;

/// The serial of the layer that the raised nodes of a window are drawn into
/// which draws its motions flat.
const RAISED: u64 = (1 << 62) | 1;

/// Adds each node of `serials` in `node`'s subtree to `into`, in the order
/// of the view, with what it inherits where `node` inherits `around`.
fn find_raised<'t>(
    env: &'t Env,
    (node, around): (&'t Retained, Inherited<'t>),
    serials: &HashSet<u64>,
    into: &mut Vec<(&'t Retained, Inherited<'t>)>,
) {
    if serials.contains(&node.serial) {
        into.push((node, around));
        return;
    }
    let inside = around.inside(env, &node.modifiers);
    for child in &node.children {
        find_raised(env, (child, inside), serials, into);
    }
}

/// Adds the path of each node in `node`'s subtree that `wanted` takes to
/// `into`; `node` is at `path`.
fn paths_where(
    node: &Retained,
    wanted: &impl Fn(&Retained) -> bool,
    path: &mut Vec<usize>,
    into: &mut Vec<Vec<usize>>,
) {
    if wanted(node) {
        into.push(path.clone());
    }
    for (index, child) in node.children.iter().enumerate() {
        path.push(index);
        paths_where(child, wanted, path, into);
        path.pop();
    }
}

impl WindowTree {
    /// The hand that holds the `.lifted(..)` nodes is `by` from where it
    /// took them.
    pub(crate) fn hold(&mut self, by: Vector) {
        match self.motion.hand.replace(by) {
            Some(before) if before == by => {}
            Some(_) if self.motion.lifting && !self.holds_drawn_in => self.hand_moved = true,
            Some(_) => self.repaint_held(),
            None => self.settle_lifted(),
        }
    }

    /// Has the next paint draw what is in the hand where that is now.
    fn repaint_held(&mut self) {
        if !self.layered {
            self.damaged.anew = true;
        }
        self.mark_held(Dirty { paint: true, ..Dirty::default() });
    }

    /// The hand let go, moving at `velocity` logical pixels a second: what
    /// it held flies to where the next layout has it.
    pub(crate) fn let_go(&mut self, velocity: Vector) {
        let Some(by) = self.motion.hand.take() else { return };
        self.motion.thrown = Some((by, velocity));
        self.hand_moved = false;
        self.settle_lifted();
    }

    /// Has the next layout see that the hand took the `.lifted(..)` nodes, or
    /// let them go.
    fn settle_lifted(&mut self) {
        self.mark_held(Dirty { layout: true, paint: true, access: false });
    }

    /// Marks the `.lifted(..)` nodes, and those that still are in the hand,
    /// with `dirty`.
    fn mark_held(&mut self, dirty: Dirty) {
        let mut paths = Vec::new();
        let lifted = |node: &Retained| {
            node.modifiers.lifted || node.motion.as_deref().is_some_and(|motion| motion.in_hand)
        };
        let Some(root) = &mut self.root else { return };
        paths_where(root, &lifted, &mut Vec::new(), &mut paths);
        for path in &paths {
            mark_path(root, path, dirty);
            self.damaged.mark(path);
        }
    }

    /// Whether the hand moved since the last frame.
    pub(crate) fn hand_moved(&self) -> bool {
        self.hand_moved
    }

    /// Where the layers in the hand are, in the window's device pixels, if
    /// nothing else of the window changed since its last paint: what the next
    /// frame shows is in the last one but for that.
    pub(crate) fn take_hand_moves(&mut self) -> Option<Vec<(u64, [f64; 2])>> {
        let moved = std::mem::take(&mut self.hand_moved);
        if !moved || self.needs_layout() || self.needs_paint() || self.damaged.window() {
            return None;
        }
        let hand = self.motion.hand?;
        let scale = self.env.device_scale();
        let place = |[x, y]: [f64; 2]| [x + scale * hand.x, y + scale * hand.y];
        Some(self.held.iter().map(|(serial, at)| (*serial, place(*at))).collect())
    }

    /// The size of the element at `path` in the window, and which way its text
    /// runs.
    pub(crate) fn element_at(&self, path: &[usize]) -> Option<(Size, Direction)> {
        Some((self.window_place(path)?.size, self.node(path)?.laid.direction))
    }

    /// Where what a pan of the element at `path` took with the press at `from`
    /// is while it rests: that element, or, where it isn't in the hand itself,
    /// as a table whose cards are taken, the last one in the hand under the
    /// press.
    pub(crate) fn taken_place(&self, path: &[usize], from: Point) -> Option<Rect> {
        let own = self.window_place(path);
        if self.node(path).is_some_and(|node| self.motion.in_hand(node).is_some()) {
            return own;
        }
        let mut held = Vec::new();
        let is_held = |node: &Retained| self.motion.in_hand(node).is_some();
        paths_where(self.root.as_ref()?, &is_held, &mut Vec::new(), &mut held);
        let places = held.iter().rev().filter_map(|path| self.window_place(path));
        places.into_iter().find(|place| place.contains(from)).or(own)
    }

    /// The landing that an element at `held` in the window covers most of,
    /// of two it covers alike the one drawn later. Only what shows of a
    /// landing counts, and not what a scroll or another clip around it hides.
    /// What the hand holds is none.
    pub(crate) fn landing_under(&self, held: Rect) -> Option<ModelKey> {
        fn walk(
            tree: &WindowTree,
            node: &Retained,
            held: Rect,
            path: &mut Vec<usize>,
            most: &mut (f64, Option<ModelKey>),
        ) {
            if tree.motion.in_hand(node).is_some() || !node.laid.placed {
                return;
            }
            let (is_landing, clips) =
                (node.modifiers.landing.is_some(), paint::clip_of(node).is_some());
            let covers =
                (is_landing || clips).then(|| tree.window_place(path)?.intersect(&held)).flatten();
            // What is left of it within the clips is all that the landings
            // inside can be covered by.
            let held = match covers {
                Some(covers) if clips => covers,
                None if clips => return,
                _ => held,
            };
            if let (Some(landing), Some(covers)) = (&node.modifiers.landing, covers) {
                let area = covers.width() * covers.height();
                if area > 0.0 && area >= most.0 {
                    *most = (area, Some(landing.clone()));
                }
            }
            for (index, child) in node.children.iter().enumerate() {
                path.push(index);
                walk(tree, child, held, path, most);
                path.pop();
            }
        }
        let mut most = (0.0, None);
        walk(self, self.root.as_ref()?, held, &mut Vec::new(), &mut most);
        most.1
    }

    /// The paths of the nodes under `point` of the window from the one
    /// `.lifted(..)` that is drawn there on up, the deepest first. While the
    /// hand has them its pan takes the pointer.
    pub(super) fn hit_raised(&self, point: Point) -> Option<Vec<Vec<usize>>> {
        let root = self.root.as_ref()?;
        self.raised.iter().rev().find_map(|serial| {
            let path = self.path_of_serial(*serial)?;
            let (_, parents) = path.split_last()?;
            let mut around = root;
            let mut at = hit::untransformed(root, point)?;
            for &index in parents {
                at = hit::unturned(around, at);
                around = around.children.get(index)?;
                at = hit::untransformed(around, at)?;
            }
            at = hit::unturned(around, at);
            let node = self.node(&path).filter(|node| node.modifiers.lifted)?;
            let mut found = Vec::new();
            hit::hit(&self.env, node, at, &mut path.clone(), &mut found).then(|| {
                found.extend(above(parents));
                found
            })
        })
    }

    /// The layers of the nodes `raised`, each over all that the window has,
    /// or one layer that has them all where the window draws its motions
    /// flat.
    pub(super) fn raised_layers(
        &self,
        walk: &PaintWalk<'_>,
        raised: &HashSet<u64>,
    ) -> Vec<ElementLayer> {
        let nodes = self.raised_nodes(raised);
        if self.motion.lifting {
            let layer = |(node, around): &(&Retained, Inherited<'_>)| {
                let motion = node.motion.as_deref()?;
                Some(paint::layer_of(walk, (*node, motion), *around, usize::MAX))
            };
            return nodes.iter().filter_map(layer).collect();
        }
        if nodes.is_empty() {
            return Vec::new();
        }
        let window = Rect::new(Point::default(), self.size);
        let scale = self.env.device_scale();
        vec![paint::still_layer(scale, RAISED, usize::MAX, window, |painter| {
            paint_each(walk, &nodes, painter);
        })]
    }

    /// Paints the nodes `raised` over all that `painter` drew.
    pub(super) fn paint_raised(
        &self,
        walk: &PaintWalk<'_>,
        raised: &HashSet<u64>,
        painter: &mut Painter<'_>,
    ) {
        paint_each(walk, &self.raised_nodes(raised), painter);
    }

    /// The nodes `raised` in the order they are drawn: that of the view, but
    /// for those in the hand, which are over all others.
    fn raised_nodes(&self, raised: &HashSet<u64>) -> Vec<(&Retained, Inherited<'_>)> {
        let mut nodes = Vec::with_capacity(raised.len());
        if let Some(root) = self.root.as_ref().filter(|_| !raised.is_empty()) {
            find_raised(&self.env, (root, Inherited::root(&self.env)), raised, &mut nodes);
        }
        nodes.sort_by_key(|(node, _)| self.motion.in_hand(node).is_some());
        nodes
    }

    /// Notes what the paint raised, whose layers are `layers`: what a move
    /// of the hand moves, and where from.
    pub(super) fn note_raised(&mut self, raised: &HashSet<u64>, layers: &[ElementLayer]) {
        self.hand_moved = false;
        self.raised = self.raised_nodes(raised).iter().map(|(node, _)| node.serial).collect();
        let hand = self.motion.hand.unwrap_or_default();
        let scale = self.env.device_scale();
        let taken = |layer: &ElementLayer| {
            let [x, y, ..] = layer.lifts;
            (layer.serial, [x.rest - scale * hand.x, y.rest - scale * hand.y])
        };
        self.held = layers.iter().filter(|layer| layer.held).map(taken).collect();
        self.holds_drawn_in = self.holds_other_than(&self.held);
    }

    /// Whether something in the hand has none of the layers `held`: it is
    /// drawn among its neighbors, as what a scroll or something turned holds
    /// is, so a move of the hand paints it again.
    fn holds_other_than(&self, held: &[(u64, [f64; 2])]) -> bool {
        let Some(root) = self.root.as_ref().filter(|_| self.motion.hand.is_some()) else {
            return false;
        };
        let is_drawn_in = |node: &Retained| {
            self.motion.in_hand(node).is_some()
                && !held.iter().any(|(serial, _)| *serial == node.serial)
        };
        let mut drawn_in = Vec::new();
        paths_where(root, &is_drawn_in, &mut Vec::new(), &mut drawn_in);
        !drawn_in.is_empty()
    }
}

/// Paints each of `nodes` with what it inherits.
fn paint_each(
    walk: &PaintWalk<'_>,
    nodes: &[(&Retained, Inherited<'_>)],
    painter: &mut Painter<'_>,
) {
    for (node, around) in nodes {
        paint::paint_node(walk, node, painter, *around);
    }
}

/// Where a paint notes the nodes it raises.
pub(super) type Raised = RefCell<HashSet<u64>>;

#[cfg(test)]
mod tests;
