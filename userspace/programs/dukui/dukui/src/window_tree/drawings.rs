// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an item of a list drew, kept and drawn again as long as nothing in
//! it changes.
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

use dukui_render::painter::Drawn;

use super::env::Inherited;
use super::paint::{PaintWalk, paint_node};
use crate::layout::Size;
use crate::reconcile::Retained;
use crate::render::Painter;

/// What a node's last paint drew, if it keeps that.
#[derive(Default)]
pub(crate) struct Drawing(RefCell<Option<Box<Last>>>);

struct Last {
    drawn: Drawn,
    size: Size,
    /// Whether it was on the ground of a selected item. What else a node
    /// inherits marks it when it changes.
    on_selected: bool,
}

impl Drawing {
    pub(super) fn forget(&mut self) {
        *self.0.get_mut() = None;
    }
}

/// Paints `node` as [`paint_node`] does, or draws again what that drew
/// before, where nothing in it changed since.
pub(crate) fn paint_or_repeat(
    walk: &PaintWalk<'_>,
    node: &Retained,
    painter: &mut Painter<'_>,
    around: Inherited<'_>,
) {
    if !walk.repeats {
        paint_node(walk, node, painter, around);
        return;
    }
    let corner = node.place.origin;
    let as_it_was = |last: &Last| {
        last.size == node.place.size && last.on_selected == around.on_selected && !node.dirty.paint
    };
    let mut last = node.drawing.0.borrow_mut();
    if let Some(last) = last.as_deref().filter(|last| as_it_was(last))
        && painter.draw_again(&last.drawn, corner)
    {
        walk.passed(node.place);
        return;
    }
    // A layer that the node made is not in what it drew.
    let layers = walk.layers_made();
    let drawn = painter.keep(node.place, |painter| paint_node(walk, node, painter, around));
    *last = (walk.layers_made() == layers)
        .then(|| Box::new(Last { drawn, size: node.place.size, on_selected: around.on_selected }));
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
