// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an item of a list drew, kept and drawn again as long as nothing in
//! it changes; and what many elements draw alike ([`Stamps`]), made once in
//! a frame.
//!
//! A list paints all the rows it describes at each change of one: the
//! pointer going over them, a selection, a scroll that brings the next row.
//! A window full of small icons has several hundred, and to make the paths
//! and the words of all of them anew takes longer than a frame lasts.
//!
//! What a node drew is forgotten when the node or one below it is marked to
//! be painted again ([`forget_changed`]) or is laid out anew
//! ([`super::pass`]). So an item that shows an old state is one that changed
//! with no mark: look for what should have asked for a paint.

use std::cell::RefCell;
use std::collections::HashMap;

use dukui_render::geometry::Rect;
use dukui_render::icon::Icon;
use dukui_render::painter::Drawn;
use dukui_tokens::Resolved;

use super::env::{Inherited, Under};
use super::paint::{PaintWalk, paint_node};
use crate::layout::{Size, Vector};
use crate::reconcile::Retained;
use crate::render::Painter;

/// What a node's last paint drew, if it keeps that.
#[derive(Default)]
pub(crate) struct Drawing(RefCell<Option<Box<Last>>>);

struct Last {
    drawn: Drawn,
    size: Size,
    /// Where the node was from the corner of the part of it that was drawn.
    from: Vector,
    /// What it lay on. What else a node inherits marks it when it changes.
    under: Under,
}

impl Drawing {
    pub(super) fn forget(&mut self) {
        *self.0.get_mut() = None;
    }
}

/// What elements of one size draw alike wherever they are.
///
/// It names what it is drawn from by its address, which stays the same for
/// the one frame that [`Stamps`] are for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Stamp {
    /// The ground of an item under the pointer, or a selected one, in the
    /// colors of its region.
    Ground { selected: bool, tokens: *const Resolved },
    /// An icon.
    Icon { icon: *const Icon, mirrored: bool },
}

/// What was drawn so far in a frame that others draw alike: the grounds of
/// hundreds of selected items and the icons of as many files take longer to
/// make than all else in them.
#[derive(Default)]
pub(crate) struct Stamps(RefCell<HashMap<(Stamp, [u64; 2]), Drawn>>);

impl Stamps {
    /// Calls `draw` to draw `stamp` at `place`, or draws again what that
    /// drew before.
    pub(crate) fn draw(
        &self,
        stamp: Stamp,
        place: Rect,
        painter: &mut Painter<'_>,
        draw: impl FnOnce(&mut Painter<'_>),
    ) {
        let key = (stamp, [place.width().to_bits(), place.height().to_bits()]);
        let is_there = |drawn: &Drawn| painter.draw_again(drawn, place.origin);
        if !self.0.borrow().get(&key).is_some_and(is_there) {
            let drawn = painter.keep(place, draw);
            self.0.borrow_mut().insert(key, drawn);
        }
    }
}

/// Paints what lies in `part` of the window of `node` as [`paint_node`] does,
/// or draws again what that drew before, where nothing in it changed since.
pub(crate) fn paint_or_repeat(
    walk: &PaintWalk<'_>,
    (node, part): (&Retained, Rect),
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
) {
    if walk.stamps.is_none() {
        paint_node(walk, node, painter, around);
        return;
    }
    let from = node.place.origin - part.origin;
    let as_it_was = |last: &Last| {
        let same = last.size == node.place.size && last.from == from;
        same && last.under == around.under && !node.dirty.paint
    };
    let mut last = node.drawing.0.borrow_mut();
    if let Some(last) = last.as_deref().filter(|last| as_it_was(last))
        && painter.draw_again(&last.drawn, part.origin)
    {
        node.has_cast.set(false);
        walk.passed(node.place);
        return;
    }
    // A layer that the node made is not in what it drew.
    let layers = walk.layers_made();
    let drawn = painter.keep(part, |painter| paint_node(walk, node, painter, around));
    *last = (walk.layers_made() == layers)
        .then(|| Box::new(Last { drawn, size: node.place.size, from, under: around.under }));
}

/// Forgets what `node` and those below it drew where something in it is
/// marked to be painted again. Returns whether something is.
pub(super) fn forget_changed(node: &mut Retained) -> bool {
    let mut changed = node.dirty.paint;
    for child in &mut node.children {
        changed |= forget_changed(child);
    }
    if changed {
        node.drawing.forget();
    }
    changed
}
