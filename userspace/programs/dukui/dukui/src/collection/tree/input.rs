// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a tree's list widget does with the keys and presses that expand
//! and collapse (section 13.3).
//!
//! Right expands a collapsed item and, on an expanded one, goes to its
//! first child; Left collapses an expanded item and, on any other, goes to
//! its parent. A right-to-left region swaps the two. `*` expands the item
//! and every branch below it, a press on an item's arrow toggles it, and
//! the screen reader's Expand and Collapse do as Right and Left do.

use dukui_platform::{Key, Named};

use crate::widget::{EventCx, Handled, KeyEvent, PointerEvent};
use crate::window_tree::env::Direction;

use super::super::entries::Entry;
use super::super::source::Gesture;
use super::super::widget::ListWidget;
use super::branches::Expansion;

impl ListWidget {
    /// Expands, collapses or moves along the tree as Left or Right says.
    pub(in crate::collection) fn branch_key(
        &mut self,
        cx: &mut EventCx<'_>,
        key: &KeyEvent,
    ) -> Handled {
        let Some(Entry::Item(index)) = self.cursor else { return Handled::No };
        let (Some(snapshot), Some(tree)) = (&self.snapshot, self.source.tree()) else {
            return Handled::No;
        };
        let Some(place) = tree.place(snapshot, index) else { return Handled::No };
        let right = matches!(key.key(), Key::Named(Named::Right));
        // Toward the end of a line is Right where text reads left to right.
        let onward = right == (cx.direction() == Direction::LeftToRight);
        match (onward, place.expanded) {
            (true, Some(false)) => self.expand_item(cx, index, true),
            (true, Some(true)) => match tree.first_child(snapshot, index) {
                Some(child) => self.go_to(cx, child),
                None => Handled::No,
            },
            (false, Some(true)) => self.expand_item(cx, index, false),
            (false, _) => match tree.parent(snapshot, index) {
                Some(parent) => self.go_to(cx, parent),
                None => Handled::No,
            },
            (true, None) => Handled::No,
        }
    }

    /// Expands the keyboard's item and every branch below it.
    pub(in crate::collection) fn expand_all_key(&mut self, cx: &mut EventCx<'_>) -> Handled {
        let Some(Entry::Item(index)) = self.cursor else { return Handled::No };
        let (Some(snapshot), Some(tree)) = (&self.snapshot, self.source.tree()) else {
            return Handled::No;
        };
        let expansion = tree.expand_all(snapshot, index);
        self.send_expansion(cx, expansion);
        Handled::Yes
    }

    /// Expands the item `index`, or collapses it, as the person asked by a
    /// key, a press on its arrow or the screen reader.
    pub(in crate::collection) fn expand_item(
        &mut self,
        cx: &mut EventCx<'_>,
        index: usize,
        open: bool,
    ) -> Handled {
        let (Some(snapshot), Some(tree)) = (&self.snapshot, self.source.tree()) else {
            return Handled::No;
        };
        let expansion = tree.expand(snapshot, index, open);
        if !open {
            // The keyboard's row stays with the item that folds away what
            // it was on.
            self.cursor = Some(Entry::Item(index));
        }
        self.send_expansion(cx, expansion);
        Handled::Yes
    }

    /// Toggles the item `index` when `pointer` pressed its arrow.
    pub(in crate::collection) fn press_arrow(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
        index: usize,
    ) -> Handled {
        let (Some(snapshot), Some(tree)) = (&self.snapshot, self.source.tree()) else {
            return Handled::No;
        };
        let across = pointer.position().x;
        let from_start = match cx.direction() {
            Direction::LeftToRight => across,
            Direction::RightToLeft => cx.size().width - across,
        } - self.inset
            - self.check_room();
        let Some(expanded) = tree.place(snapshot, index).and_then(|place| place.expanded) else {
            return Handled::No;
        };
        if !tree.on_arrow(snapshot, index, from_start) {
            return Handled::No;
        }
        self.expand_item(cx, index, !expanded)
    }

    /// Moves the keyboard to the item `index` and selects it alone, as an
    /// arrow key does.
    fn go_to(&mut self, cx: &mut EventCx<'_>, index: usize) -> Handled {
        let entry = Entry::Item(index);
        self.cursor = Some(entry);
        self.reveal(entry);
        self.select(cx, Gesture::Only(index));
        cx.relayout();
        Handled::Yes
    }

    /// Sends what an expansion asks, and has the list read its items again
    /// where the tree's own state changed.
    fn send_expansion(&mut self, cx: &mut EventCx<'_>, expansion: Expansion) {
        for act in expansion.acts {
            cx.send(act);
        }
        self.reread |= expansion.reread;
        cx.relayout();
    }
}
