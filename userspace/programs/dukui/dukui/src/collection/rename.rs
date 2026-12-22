// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Renaming a row in place (`.edit_row`, section 13.1). F2, the standard
//! Rename, a click on the text of a selected row after a pause, and
//! `cx.edit_row` start it: the row's first text becomes a text field
//! holding a draft of the item's name, all of it selected, with the focus.
//!
//! The list keeps which item is being renamed. The window host describes
//! that item's row with the field in place of its first text
//! (`host/lists.rs`), so the field is a widget like any other, and keeps
//! its draft and its cursor across the views the app gives meanwhile. When
//! the person ends the draft, the field tells the host, which asks the app
//! whether the rename can run: a refused one leaves the field open with
//! the app's reason under it, and any other end closes the field and gives
//! the focus back to the list, on the row.

use std::any::Any;
use std::rc::Rc;

use crate::controls::WordsKind;
use crate::element::{Act, Kind, Node};
use crate::key::ElementKey;
use crate::text::Text;
use crate::widget::{EventCx, Handled};

use super::entries::Entry;
use super::widget::{EntryKey, ListWidget};

/// The row of a list being renamed.
pub(super) struct Renaming {
    /// The key of its item.
    key: ElementKey,
    /// The app's reason for refusing the last text given, which the field
    /// shows.
    refusal: Option<Text>,
    /// Where the field is, from the list down, once a fill put it in the
    /// row.
    field: Option<Vec<usize>>,
    /// Whether the field takes the focus once it shows.
    focuses: bool,
}

/// A press on the text of a selected row, which renames the row once the
/// time of a double-click passes with no other press or key.
pub(super) struct SlowClick {
    /// When it renames, in the host's clock's nanoseconds.
    due: u64,
    key: ElementKey,
}

impl ListWidget {
    /// Starts renaming the keyboard's row, as F2 and the standard Rename
    /// ask.
    pub(super) fn rename_cursor(&mut self, cx: &mut EventCx<'_>) -> Handled {
        if !self.renames_cursor() {
            return Handled::No;
        }
        let Some(EntryKey::Item(key)) =
            self.keyboard_entry().and_then(|entry| self.entry_key(entry))
        else {
            return Handled::No;
        };
        self.open_rename(key);
        cx.relayout();
        Handled::Yes
    }

    /// Starts renaming the row of `key`, which the next layout scrolls
    /// into sight, as `cx.edit_row` asks. Returns whether the list renames
    /// its rows and holds the key.
    pub(crate) fn rename_key(&mut self, key: ElementKey) -> bool {
        let entry = self.find_key(&EntryKey::Item(key.clone()));
        if !self.source.renames() || entry.is_none() {
            return false;
        }
        self.cursor = entry;
        self.reveal_key(key.clone());
        self.open_rename(key);
        true
    }

    fn open_rename(&mut self, key: ElementKey) {
        self.slow_click = None;
        self.renaming = Some(Renaming { key, refusal: None, field: None, focuses: true });
        self.redescribe = true;
    }

    /// Whether the standard Rename renames the keyboard's row: the list
    /// renames its rows, the keyboard is on an item, and no row is being
    /// renamed.
    pub(super) fn renames_cursor(&self) -> bool {
        let on_item = matches!(self.keyboard_entry(), Some(Entry::Item(_)));
        on_item && self.renaming.is_none() && self.source.renames()
    }

    /// The key of the item being renamed, if one is.
    pub(crate) fn renamed_key(&self) -> Option<&ElementKey> {
        self.renaming.as_ref().map(|renaming| &renaming.key)
    }

    /// The app's reason for refusing the last text given for the row
    /// being renamed.
    pub(crate) fn rename_refusal(&self) -> Option<&Text> {
        self.renaming.as_ref()?.refusal.as_ref()
    }

    /// Notes where the field of the row being renamed is, from the list
    /// down, as the host's fill put it.
    pub(crate) fn place_field(&mut self, field: Vec<usize>) {
        if let Some(renaming) = &mut self.renaming {
            renaming.field = Some(field);
        }
    }

    /// Where the field of the row being renamed is, from the list down.
    pub(crate) fn rename_field(&self) -> Option<&[usize]> {
        self.renaming.as_ref()?.field.as_deref()
    }

    /// Where the field that is to take the focus is, from the list down,
    /// once it shows: it takes the focus once.
    pub(crate) fn take_field_focus(&mut self) -> Option<Vec<usize>> {
        let renaming = self.renaming.as_mut()?;
        let field = renaming.field.clone().filter(|_| renaming.focuses)?;
        renaming.focuses = false;
        Some(field)
    }

    /// Keeps the field open, showing `reason`, the app's for refusing the
    /// text given.
    pub(crate) fn refuse_rename(&mut self, reason: Text) {
        if let Some(renaming) = &mut self.renaming {
            renaming.refusal = Some(reason);
            self.redescribe = true;
        }
    }

    /// Ends the renaming, and the row shows its text again.
    pub(crate) fn end_rename(&mut self) {
        if self.renaming.take().is_some() {
            self.redescribe = true;
        }
    }

    /// The command that renames the item being renamed to `text`.
    pub(crate) fn rename_command(&self, text: String) -> Option<Act> {
        self.source.rename(&self.renaming.as_ref()?.key, text)
    }

    /// Whether the rows are described anew at the next fill rather than
    /// kept, as a row whose field opens, changes or closes needs: once.
    pub(crate) fn take_redescribe(&mut self) -> bool {
        std::mem::take(&mut self.redescribe)
    }

    /// Ends the renaming when the items lost the item being renamed, which
    /// drops its draft.
    pub(super) fn keep_renaming(&mut self) {
        let Some(renaming) = &self.renaming else { return };
        if self.find_key(&EntryKey::Item(renaming.key.clone())).is_none() {
            self.end_rename();
        }
    }

    /// Whether a key that came up through the child `child` comes from the
    /// row being renamed: its field's keys are the field's and the
    /// window's, never the list's.
    pub(super) fn comes_from_field(&self, child: Option<usize>) -> bool {
        child.is_some_and(|child| self.rename_field().and_then(<[usize]>::first) == Some(&child))
    }

    /// Notes a primary press on the item `index`, with no modifier, which
    /// came to the list through `via` and is no double-click: a press on
    /// the first text of an item already selected renames it at `due`, in
    /// the host's clock's nanoseconds, when no second press comes first.
    pub(super) fn slow_click(&mut self, index: usize, due: u64, via: &[usize]) {
        self.slow_click = None;
        let Some(snapshot) = &self.snapshot else { return };
        if !self.source.renames() || !self.source.selected(snapshot, index) {
            return;
        }
        let Some((&child, within)) = via.split_first() else { return };
        let on_text = self
            .texts
            .get(child)
            .and_then(Option::as_ref)
            .is_some_and(|text| within.starts_with(text));
        if on_text && self.shown.get(child) == Some(&Entry::Item(index)) {
            let key = self.source.key(snapshot, index);
            self.slow_click = Some(SlowClick { due, key });
        }
    }

    /// When the slow click the list waits on renames its row, in the
    /// host's clock's nanoseconds.
    pub(crate) fn slow_click_due(&self) -> Option<u64> {
        self.slow_click.as_ref().map(|click| click.due)
    }

    /// Renames no row for the slow click the list waits on, if it waits
    /// on one.
    pub(crate) fn forget_slow_click(&mut self) {
        self.slow_click = None;
    }

    /// Starts renaming the row a slow click pressed, if it is due at `now`.
    /// Returns whether it started.
    pub(crate) fn rename_slow_click(&mut self, now: u64) -> bool {
        if self.slow_click.as_ref().is_none_or(|click| click.due > now) {
            return false;
        }
        let Some(click) = self.slow_click.take() else { return false };
        self.rename_key(click.key)
    }
}

/// `row` with `field` in place of its first text, and where the field is
/// from the row down: none when the row shows no text.
pub(crate) fn with_field(row: &Rc<Node>, field: Rc<Node>) -> Option<(Rc<Node>, Vec<usize>)> {
    let path = first_text(row)?;
    Some((replaced(row, &path, field), path))
}

/// `node` with `field` at `path` below it.
fn replaced(node: &Rc<Node>, path: &[usize], field: Rc<Node>) -> Rc<Node> {
    let Some((&first, rest)) = path.split_first() else { return field };
    let mut children = node.children.clone();
    children[first] = replaced(&children[first], rest, field);
    Rc::new(Node { children, ..Node::clone(node) })
}

/// Where the first text in `node` is, in reading order, from `node` down.
pub(crate) fn first_text(node: &Node) -> Option<Vec<usize>> {
    if let Kind::Widget(kind) = &node.kind {
        let kind: &dyn Any = kind.as_ref();
        if kind.is::<WordsKind>() {
            return Some(Vec::new());
        }
    }
    node.children.iter().enumerate().find_map(|(index, child)| {
        let mut path = first_text(child)?;
        path.insert(0, index);
        Some(path)
    })
}
