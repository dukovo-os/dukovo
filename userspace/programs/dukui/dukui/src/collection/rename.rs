// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Renaming an item in place (`.edit_row`, section 13.1). F2, the standard
//! Rename, a click on the name of a selected item after a pause, and
//! `cx.edit_row` start it: the first text of the item's row, or of its cell
//! in a grid, becomes a text field that holds a draft of the item's name,
//! with the focus.
//!
//! The list keeps which item is being renamed. The window host describes
//! that item's row with the field in place of its first text
//! (`host/lists.rs`), so the field is a widget like any other, and keeps
//! its draft and its cursor across the views the app gives meanwhile. At
//! each change of the draft the field tells the host, which asks the app
//! what is wrong with it, and the list shows the reason under the field,
//! over the rows below. When the person ends the draft, the host asks the
//! app whether the rename can run: a refused one leaves the field open with
//! the app's reason, and any other end closes the field and gives the focus
//! back to the list, on the item, or goes on with the next one.

use std::any::Any;
use std::rc::Rc;

use crate::controls::WordsKind;
use crate::element::{Act, Kind, Node};
use crate::key::ElementKey;
use crate::modifiers::Modifiers;
use crate::text::Text;
use crate::widget::{EventCx, Handled};

use super::entries::Entry;
use super::source::Gesture;
use super::widget::ListWidget;

/// The item of a list being renamed.
pub(super) struct Renaming {
    /// The key of its item.
    key: ElementKey,
    /// The app's reason for refusing the draft, which shows under it.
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
    /// Starts renaming the keyboard's item, as F2 and the standard Rename
    /// ask.
    pub(super) fn rename_cursor(&mut self, cx: &mut EventCx<'_>) -> Handled {
        if !self.renames_cursor() {
            return Handled::No;
        }
        let (Some(item), Some(snapshot)) = (self.cursor_item(), &self.snapshot) else {
            return Handled::No;
        };
        self.open_rename(self.source.item_key(snapshot, item));
        cx.relayout();
        Handled::Yes
    }

    /// The item the keyboard is on.
    fn cursor_item(&self) -> Option<usize> {
        match self.keyboard_entry()? {
            Entry::Item(row) => Some(self.item_at(row)),
            Entry::Header(_) => None,
        }
    }

    /// Starts renaming the item of `key`, which the next layout scrolls
    /// into sight, as `cx.edit_row` asks. Returns whether the list renames
    /// its items and holds the key.
    pub(crate) fn rename_key(&mut self, key: ElementKey) -> bool {
        let Some(snapshot) = self.snapshot.as_ref().filter(|_| self.source.renames().is_some())
        else {
            return false;
        };
        let Some(item) = self.source.item_position(snapshot, &key) else { return false };
        self.put_cursor(item);
        self.reveal_key(key.clone(), false);
        self.open_rename(key);
        true
    }

    /// The item after the one being renamed, or with `back` the one before,
    /// among those that show.
    fn next_to_rename(&self, back: bool) -> Option<usize> {
        let snapshot = self.snapshot.as_ref()?;
        let at = self.source.item_position(snapshot, self.renamed_key()?)?;
        let shows = |item: &usize| {
            let row = self.source.row_of(snapshot, *item);
            row.is_some_and(|row| self.entries.index_of(Entry::Item(row)).is_some())
                && !self.busy.contains(item)
        };
        if back {
            (0..at).rev().find(shows)
        } else {
            (at + 1..self.source.items(snapshot)).find(shows)
        }
    }

    /// Ends the renaming and starts that of the next item, or with `back` of
    /// the one before, which it selects with the command it returns. At the
    /// last item it only ends.
    pub(crate) fn rename_next(&mut self, back: bool) -> Option<Act> {
        let next = self.next_to_rename(back);
        self.end_rename();
        let (item, snapshot) = (next?, self.snapshot.as_ref()?);
        let select = self.source.select(snapshot, Gesture::Only(item));
        let key = self.source.item_key(snapshot, item);
        self.rename_key(key);
        select
    }

    fn open_rename(&mut self, key: ElementKey) {
        self.slow_click = None;
        self.renaming = Some(Renaming { key, refusal: None, field: None, focuses: true });
        self.redescribe = true;
    }

    /// Whether the standard Rename renames the keyboard's item: the list
    /// renames its items, none is being renamed, and the window takes no
    /// rename of several.
    pub(super) fn renames_cursor(&self) -> bool {
        let Some(renames) = self.source.renames().filter(|_| self.renaming.is_none()) else {
            return false;
        };
        let several = renames.how().one_only && self.source.selects_several();
        !several && self.cursor_item().is_some_and(|item| !self.busy.contains(&item))
    }

    /// The key of the item being renamed, if one is.
    pub(crate) fn renamed_key(&self) -> Option<&ElementKey> {
        self.renaming.as_ref().map(|renaming| &renaming.key)
    }

    /// The item being renamed, if one is.
    pub(crate) fn renamed_item(&self) -> Option<usize> {
        self.source.item_position(self.snapshot.as_ref()?, self.renamed_key()?)
    }

    /// The row, and the cell in it, that shows the item being renamed.
    pub(crate) fn renamed_at(&self) -> Option<(Entry, usize)> {
        let (key, snapshot) = (self.renamed_key()?, self.snapshot.as_ref()?);
        self.source.item_position(snapshot, key).and_then(|item| self.place_of_item(item))
    }

    /// The row that shows `item`, and the cell in it.
    fn place_of_item(&self, item: usize) -> Option<(Entry, usize)> {
        let snapshot = self.snapshot.as_ref()?;
        let cell = self.source.grid().map_or(0, |grid| grid.cell_of(snapshot, item));
        Some((Entry::Item(self.source.row_of(snapshot, item)?), cell))
    }

    /// The app's reason for refusing the draft of the item being renamed.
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

    /// Shows `reason`, the app's for refusing the draft, or none, and keeps
    /// the field open. Returns whether that is another than showed.
    pub(crate) fn refuse_rename(&mut self, reason: Option<Text>) -> bool {
        let Some(renaming) = self.renaming.as_mut().filter(|now| now.refusal != reason) else {
            return false;
        };
        renaming.refusal = reason;
        self.redescribe = true;
        true
    }

    /// Ends the renaming, and the row shows its text again.
    pub(crate) fn end_rename(&mut self) {
        if self.renaming.take().is_some() {
            self.redescribe = true;
        }
    }

    /// The command that gives the item being renamed the name `name`.
    pub(crate) fn rename_command(&self, name: String) -> Option<Act> {
        self.source.renames()?.command(self.renamed_key()?, name)
    }

    /// The command for the draft of the item being renamed dropped.
    pub(crate) fn cancel_command(&self) -> Option<Act> {
        self.source.renames()?.canceled(self.renamed_key()?)
    }

    /// Whether the rows are described anew at the next fill rather than
    /// kept, as a row whose field opens, changes or closes needs: once.
    pub(crate) fn take_redescribe(&mut self) -> bool {
        std::mem::take(&mut self.redescribe)
    }

    /// Ends the renaming when the items lost the item being renamed, which
    /// drops its draft.
    pub(super) fn keep_renaming(&mut self) {
        if self.renaming.is_some() && self.renamed_at().is_none() {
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
        let slow = self.source.renames().is_some_and(|renames| renames.how().slow_press);
        let Some(snapshot) = self.snapshot.as_ref().filter(|_| slow) else { return };
        if !self.source.item_selected(snapshot, index) {
            return;
        }
        let Some((&child, within)) = via.split_first() else { return };
        let Some((entry, cell)) = self.place_of_item(index) else { return };
        let on_name = self.name_in(child, cell).is_some_and(|name| within.starts_with(name));
        if on_name && self.shown.get(child) == Some(&entry) {
            let key = self.source.item_key(snapshot, index);
            self.slow_click = Some(SlowClick { due, key });
        }
    }

    /// Where the first text of the cell `cell` of the row in `child` is,
    /// from that child down.
    pub(super) fn name_in(&self, child: usize, cell: usize) -> Option<&[usize]> {
        self.texts.get(child)?.get(cell)?.as_deref()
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

/// Where the first text of `row` is, from the row down, or that of each of
/// its cells where it is a grid's row of `cells`: none where one shows no
/// text.
pub(crate) fn first_texts(row: &Node, cells: bool) -> Vec<Option<Vec<usize>>> {
    if !cells {
        return vec![first_text(row)];
    }
    let of_cell = |(cell, node): (usize, &Rc<Node>)| {
        let mut path = first_text(node)?;
        path.insert(0, cell);
        Some(path)
    };
    row.children.iter().enumerate().map(of_cell).collect()
}

/// `node` with `field` at `path` below it. What was read as one thing on
/// the way there is not, so that the reader reaches the field.
pub(crate) fn with_field(node: &Rc<Node>, path: &[usize], field: Rc<Node>) -> Rc<Node> {
    let Some((&first, rest)) = path.split_first() else { return field };
    let mut children = node.children.clone();
    children[first] = with_field(&children[first], rest, field);
    let mut with = Node { children, ..Node::clone(node) };
    if with.modifiers.read_as_one {
        with.modifiers =
            Rc::new(Modifiers { read_as_one: false, ..Modifiers::clone(&with.modifiers) });
    }
    Rc::new(with)
}

/// Where the first text in `node` is, in reading order, from `node` down.
pub(super) fn first_text(node: &Node) -> Option<Vec<usize>> {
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
