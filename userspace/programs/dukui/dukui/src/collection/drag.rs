// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drag and drop in lists, tables, trees and grid lists (sections 16.4 and
//! 13.1 of the design).
//!
//! A collection takes `.drag`, `.drop` and `.accepts` like any element,
//! with the rows as their subject: `.drag`'s method is given the keys of
//! the rows dragged (the selection when the pressed row is in it, else
//! that row alone), and a drop's place is a [`Place`] the pointer's spot
//! gives. Between two rows the place is `Before` the lower one, or the end
//! of its section or the list below the last; where a collection drops on
//! rows (a tree's, a grid's, and a list's that asks `.accepts`) the
//! middle half of a row is `On` it, and an `.accepts` that refuses a drop
//! onto that row is asked again about the place between rows the same
//! point is nearest, as a file list takes a drop onto a folder row but
//! not onto a file. A collection of `.unordered_drops` has no places
//! between its rows: what no row takes goes to the whole of it. The
//! insertion line, 2 logical pixels tall, or the outline around a row or a
//! cell is what the window draws for the place's highlight.
//!
//! The options are kept as the builder is written, with their types
//! hidden, and become the element's drag modifiers when the builder is
//! made an element. When a drop lands on the wrong row, compare the
//! offered `Place` in the `.accepts` method with the row the pointer is
//! over; the geometry is [`ListWidget::drop_spot`].

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use crate::Keys;
use crate::Uses;
use crate::drag::{
    AcceptSource, DragData, DragSource, DropData, DropOffer, DropOperation, DropPlace, DropSpec,
    PlaceAny, PreviewSource, Secondary, WordsSource, accept_source, words_source,
};
use crate::element::{Act, Element, Node};
use crate::key::ElementKey;
use crate::layout::{Point, Rect, Size};
use crate::window_tree::DROP_LINE;
use crate::{Commands, Component, Text};

use super::entries::Entry;
use super::widget::ListWidget;

/// Where a drop at a point goes, by the items' indices (rows' indices in a
/// grid, whose cells are items).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Spot {
    /// Before the item.
    Before(usize),
    /// Onto the item.
    On(usize),
    /// At the end of the section.
    EndOf(usize),
    /// At the end of the list.
    End,
}

/// What a drag opened of a collection as it rested on its items.
#[derive(Default)]
pub(super) struct Sprung {
    /// The branches of a tree that it expanded.
    branches: Vec<ElementKey>,
    /// Whether the app was sent a command that opens an item.
    app: bool,
}

/// A collection's drag and drop options, as its builder was given them.
#[derive(Clone, Default)]
pub(crate) struct Dragger {
    source: Option<Rc<dyn DragSource>>,
    /// What a drag that only puts the rows in another order carries, where
    /// the person may do that.
    reorder: Option<Rc<dyn DragSource>>,
    /// Whether the secondary button drags as well.
    secondary: bool,
    drop: Option<DropSpec>,
    accepts: Option<Rc<dyn AcceptSource>>,
    /// Whether a drop goes onto a row or to the whole collection, never
    /// between two rows.
    unordered: bool,
    /// The operations the collection supports as a target; all three
    /// when not given.
    operations: Option<Vec<DropOperation>>,
    /// What is drawn at the pointer in place of the row a drag began on.
    preview: Option<Rc<dyn PreviewSource>>,
    /// What is said under the preview of a drop here.
    words: Option<Rc<dyn WordsSource>>,
}

impl Dragger {
    /// Drags the rows of the keys `method` is given.
    pub(crate) fn drag<T, K>(&mut self, method: impl Fn(&T, &Keys<K>) -> DragData + 'static)
    where
        T: Component,
        K: Clone + 'static,
    {
        self.source = Some(Rc::new(Rows { method, owner: PhantomData::<fn(&T, &K)> }));
    }

    /// Lets the rows be dragged to another place in their list, with
    /// nothing for any other target.
    pub(crate) fn reorder<T, K>(&mut self)
    where
        T: Component,
        K: Clone + 'static,
    {
        let nothing = |_: &T, _: &Keys<K>| DragData::in_order();
        self.reorder = Some(Rc::new(Rows { method: nothing, owner: PhantomData::<fn(&T, &K)> }));
    }

    /// Takes back what [`Dragger::reorder`] gave.
    pub(crate) fn keep_order(&mut self) {
        self.reorder = None;
    }

    /// Lets the secondary button drag the rows as well.
    pub(crate) fn with_secondary(&mut self) {
        self.secondary = true;
    }

    /// Takes drops of `kinds`, which `make` turns into the command.
    pub(crate) fn drop<T, G>(
        &mut self,
        kinds: &[crate::drag::DataKind],
        make: impl Fn(DropData) -> G + 'static,
    ) where
        T: Component,
        G: Commands,
        T::Command: Uses<G>,
    {
        self.drop = Some(crate::drag::drop_spec::<T::Command, G>(kinds, make));
    }

    /// Asks `method` which operation a drop at a place performs, if any.
    pub(crate) fn accepts<T: Component>(
        &mut self,
        method: impl Fn(&T, &DropOffer) -> Option<DropOperation> + 'static,
    ) {
        self.accepts = Some(accept_source(method));
    }

    /// Takes drops onto a row or onto the whole, not between two rows.
    pub(crate) fn unordered(&mut self) {
        self.unordered = true;
    }

    /// Whether a drop may go between two rows.
    pub(crate) fn drops_in_order(&self) -> bool {
        !self.unordered
    }

    /// The operations the collection supports as a target.
    pub(crate) fn operations(&mut self, operations: &[DropOperation]) {
        self.operations = Some(operations.to_vec());
    }

    /// Draws `picture`'s element for the keys of the rows dragged.
    pub(crate) fn preview<T, K>(
        &mut self,
        picture: impl Fn(&T, &Keys<K>) -> Element<T::Command> + 'static,
    ) where
        T: Component,
        K: Clone + 'static,
    {
        self.preview = Some(Rc::new(Rows { method: picture, owner: PhantomData::<fn(&T, &K)> }));
    }

    /// Says `words` of a drop at the place an offer names.
    pub(crate) fn words<T: Component>(&mut self, words: impl Fn(&T, &DropOffer) -> Text + 'static) {
        self.words = Some(words_source(words));
    }

    /// Whether the rows are dragged.
    pub(crate) fn drags(&self) -> bool {
        self.source.is_some() || self.reorder.is_some()
    }

    /// Whether `.accepts` decides where a drop goes, so a list offers it
    /// the rows as well as the places between them.
    pub(crate) fn asks(&self) -> bool {
        self.accepts.is_some()
    }

    /// `element` with the options as its drag modifiers.
    pub(crate) fn apply<C>(self, element: Element<C>) -> Element<C> {
        let drags = self.source.is_some() || self.reorder.is_some();
        if !drags && self.drop.is_none() && self.accepts.is_none() {
            return element;
        }
        crate::drag::dragging(element, |dragging| {
            if self.secondary && self.source.is_some() {
                dragging.secondary = Secondary::Row;
            }
            dragging.source = self.source;
            dragging.reorder = self.reorder;
            dragging.drop = self.drop;
            dragging.accepts = self.accepts;
            dragging.operations = self.operations;
            dragging.preview = self.preview;
            dragging.words = self.words;
        })
    }
}

/// A method of the component `T` that is given the keys of type `K` of the
/// rows dragged: `.drag`'s, or `.drag_preview`'s.
struct Rows<T, K, F> {
    method: F,
    owner: PhantomData<fn(&T, &K)>,
}

impl<T, K, F> DragSource for Rows<T, K, F>
where
    T: Component,
    K: Clone + 'static,
    F: Fn(&T, &Keys<K>) -> DragData,
{
    fn owner_type(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn build(&self, owner: &dyn Any, keys: Option<&dyn Any>) -> Option<Option<DragData>> {
        let owner = owner.downcast_ref::<T>()?;
        // A press on no row, as on a section's header or a scroll bar,
        // carries nothing.
        let Some(keys) = keys.and_then(|keys| keys.downcast_ref::<Keys<K>>()) else {
            return Some(None);
        };
        let data = (self.method)(owner, keys);
        Some(Some(data.counted_unless_given(keys.len())))
    }
}

impl<T, K, F> PreviewSource for Rows<T, K, F>
where
    T: Component,
    K: Clone + 'static,
    F: Fn(&T, &Keys<K>) -> Element<T::Command>,
{
    fn build(&self, owner: &dyn Any, keys: Option<&dyn Any>) -> Option<Rc<Node>> {
        let (owner, keys) = (owner.downcast_ref::<T>()?, keys?.downcast_ref::<Keys<K>>()?);
        Some(Rc::clone(&(self.method)(owner, keys).node))
    }
}

/// Where in a row a drop's pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Band {
    Above,
    Middle,
    Below,
}

/// Which band of a row `y`, down the row of `height`, is in: halves where
/// a drop lands only between rows, and quarters around the middle half
/// where it lands on rows too.
fn band(y: f64, height: f64, on_rows: bool) -> Band {
    let edge = if on_rows { height / 4.0 } else { height / 2.0 };
    if y < edge {
        Band::Above
    } else if y >= height - edge {
        Band::Below
    } else {
        Band::Middle
    }
}

impl ListWidget {
    /// The width the rows take, which the scroll bar, the index and the
    /// room around them leave.
    pub(super) fn rows_width(&self) -> f64 {
        self.rows_in(self.viewport.width, self.track)
    }

    /// The item under `point`, if one is there rather than a header, the
    /// scroll bar or the index.
    pub(super) fn item_under(&self, point: Point) -> Option<usize> {
        let snapshot = self.snapshot.as_ref()?;
        let (Entry::Item(row), cell) = self.under(point)? else { return None };
        Some(self.source.item_of(snapshot, row, cell))
    }

    /// The keys of the rows a drag of `part`, a row's or a cell's path as
    /// [`ListWidget::dragged_part`] gives it, takes: the selection when
    /// its item is in it, else that item alone, without those that are
    /// busy; none for a busy one. Asked once, when the drag
    /// starts, by which time the row may have moved from where it was
    /// pressed.
    pub(super) fn dragged_keys(&self, part: &[usize]) -> Option<Rc<dyn Any>> {
        let snapshot = self.snapshot.as_ref()?;
        let Entry::Item(row) = *self.shown.get(*part.first()?)? else { return None };
        let cell = if self.source.grid().is_some() { *part.get(2)? } else { 0 };
        let item = self.source.item_of(snapshot, row, cell);
        let mut indices = self.source.selected_indices(snapshot);
        if indices.binary_search(&item).is_err() {
            indices = vec![item];
        }
        if self.busy.contains(&item) {
            return None;
        }
        indices.retain(|item| !self.busy.contains(item));
        self.source.keys_of(snapshot, &indices)
    }

    /// The path, from the widget, of the node a drag from `point` shows
    /// under the pointer: the row's, or in a grid the cell's within its
    /// row.
    pub(super) fn dragged_part(&self, point: Point) -> Option<Vec<usize>> {
        if self.framing() || self.under(point).is_some_and(|(at, _)| self.on_tick(point, at)) {
            return None;
        }
        self.part_of(self.item_under(point)?)
    }

    /// The path, from the widget, of the row of the item `item`, or in a
    /// grid of its cell, while it is among the rows described.
    fn part_of(&self, item: usize) -> Option<Vec<usize>> {
        let snapshot = self.snapshot.as_ref()?;
        let row = self.source.row_of(snapshot, item)?;
        let child = self.child_of(Entry::Item(row))?;
        // A row's wrapper holds the row the source described, which holds
        // a grid's cells.
        Some(match self.source.grid() {
            Some(grid) => vec![child, 0, grid.cell_of(snapshot, item)],
            None => vec![child],
        })
    }

    /// Where a drop at `point` goes, and the spot of the row it is on.
    pub(super) fn drop_place_at(&self, point: Point) -> Option<DropPlace> {
        let snapshot = self.snapshot.as_ref()?;
        let on_rows = self.source.drops_on_rows();
        let in_order = self.source.drops_in_order();
        // With no place found the drop goes to the whole of the widget.
        let (spot, highlight) = if in_order {
            self.drop_spot(point, on_rows)?
        } else {
            self.row_spot(point).filter(|_| on_rows)?
        };
        let place = self.source.place_of(snapshot, spot)?;
        let Spot::On(item) = spot else {
            return Some(DropPlace { place, highlight, spring: None, onto: None, between: None });
        };
        let between = if in_order {
            (self.source.grid().is_none())
                .then(|| self.drop_spot(point, false))
                .flatten()
                .filter(|(between, _)| *between != spot)
                .and_then(|(spot, line)| Some((self.source.place_of(snapshot, spot)?, line)))
        } else {
            Some((PlaceAny::default(), Rect::new(Point::default(), self.outer())))
        };
        let springs = self.source.springs() || self.opens(item);
        let spring = springs.then(|| self.source.item_key(snapshot, item));
        let onto = self.part_of(item);
        Some(DropPlace { place, highlight, spring, onto, between })
    }

    /// Whether a rest on the item `item` opens it: a tree's collapsed
    /// branch.
    fn opens(&self, item: usize) -> bool {
        let (Some(snapshot), Some(tree)) = (&self.snapshot, self.source.tree()) else {
            return false;
        };
        tree.place(snapshot, item).and_then(|place| place.expanded) == Some(false)
    }

    /// The command of the app's that opens the item of the key `item` for
    /// a drag that rests on it, as `owner`, whose list it is, gives it.
    pub(crate) fn spring_act(&self, owner: &dyn Any, item: &ElementKey) -> Option<Act> {
        let snapshot = self.snapshot.as_ref()?;
        self.source.spring(owner, snapshot, self.source.item_position(snapshot, item)?)
    }

    /// Whether a rest on the item of the key `item` opens it with no
    /// command.
    pub(crate) fn opens_itself(&self, item: &ElementKey) -> bool {
        let found = self.snapshot.as_ref().and_then(|held| self.source.item_position(held, item));
        found.is_some_and(|item| self.opens(item))
    }

    /// A drag rested on the item of the key `item`: opens it, or notes
    /// that the app was `sent` the command that does. Returns whether it is
    /// to be closed again.
    pub(super) fn open_rested(&mut self, item: &ElementKey, sent: bool) -> bool {
        if sent {
            self.sprung.app = true;
            return true;
        }
        let (Some(snapshot), Some(tree)) = (&self.snapshot, self.source.tree()) else {
            return false;
        };
        let Some(at) = self.source.item_position(snapshot, item) else { return false };
        if !self.opens(at) {
            return false;
        }
        let expansion = tree.expand(snapshot, at, true);
        self.outbox.extend(expansion.acts);
        self.reread |= expansion.reread;
        self.sprung.branches.push(item.clone());
        true
    }

    /// The drag that opened items as it rested on them is over: they close
    /// again, unless something was `dropped` here. Returns whether that
    /// changed anything.
    pub(super) fn close_rested(&mut self, dropped: bool) -> bool {
        let Sprung { branches, app } = std::mem::take(&mut self.sprung);
        if dropped {
            return false;
        }
        if app {
            self.outbox.extend(self.source.spring_back());
        }
        if let (Some(snapshot), Some(tree)) = (&self.snapshot, self.source.tree()) {
            let open: Vec<usize> = branches
                .iter()
                .filter_map(|item| self.source.item_position(snapshot, item))
                .collect();
            let expansion = tree.collapse(snapshot, &open);
            self.outbox.extend(expansion.acts);
            self.reread |= expansion.reread;
        }
        app || !branches.is_empty()
    }

    /// The spot a drop at `point` goes to and the rectangle drawn for it,
    /// from the widget's corner: on the row in its middle half where
    /// `on_rows`, else between rows.
    pub(super) fn drop_spot(&self, point: Point, on_rows: bool) -> Option<(Spot, Rect)> {
        let snapshot = self.snapshot.as_ref()?;
        let line = |y: f64| {
            let y = (y - DROP_LINE / 2.0).clamp(0.0, (self.viewport.height - DROP_LINE).max(0.0));
            let size = Size::new(self.rows_width(), DROP_LINE);
            self.placed(Rect::new(Point::new(self.inset, y), size))
        };
        let down = self.read_from_start(point).y;
        let Some(entry) = self.entry_at(down) else {
            let end = self.entries.bottom() - self.offset;
            return Some((self.end_spot(), line(end.min(self.viewport.height))));
        };
        let at = self.entries.index_of(entry)?;
        let top = self.entries.top(at) - self.offset;
        let height = self.entries.height(at);
        let Entry::Item(row) = entry else {
            let Entry::Header(section) = entry else { return None };
            let rows = self.entries.section_items(section);
            let spot = if rows.is_empty() {
                Spot::EndOf(section)
            } else {
                Spot::Before(self.source.item_of(snapshot, rows.start, 0))
            };
            return Some((spot, line(top + height)));
        };
        if self.source.grid().is_some() {
            let (_, cell) = self.under(point)?;
            let item = self.source.item_of(snapshot, row, cell);
            return Some((Spot::On(item), self.item_place(row, cell)?));
        }
        match band(down - top, height, on_rows) {
            Band::Above => Some((Spot::Before(row), line(top))),
            Band::Below => Some((self.after(row), line(top + height))),
            Band::Middle => Some((Spot::On(row), self.placed(self.entry_area(at)))),
        }
    }

    /// The spot on the row, or the grid's cell, at `point`, however near
    /// its edge, and the rectangle drawn for it.
    fn row_spot(&self, point: Point) -> Option<(Spot, Rect)> {
        let snapshot = self.snapshot.as_ref()?;
        let (Entry::Item(row), cell) = self.under(point)? else { return None };
        let item = self.source.item_of(snapshot, row, cell);
        Some((Spot::On(item), self.item_place(row, cell)?))
    }

    /// The spot just after the item `row`: before the next one in its
    /// section, or the end of the section or of the list. In a tree, past
    /// the last row of a folder it is on the folder, since before the next
    /// row would be beside that one, outside the folder.
    fn after(&self, row: usize) -> Spot {
        if let (Some(snapshot), Some(tree)) = (&self.snapshot, self.source.tree())
            && let Some(folder) = tree.folder_ended_by(snapshot, row)
        {
            return Spot::On(folder);
        }
        self.after_item(row)
    }

    /// The spot past the last row: the end of the last section, or of the
    /// list.
    fn end_spot(&self) -> Spot {
        match self.entries.sections() {
            0 => Spot::End,
            sections => Spot::EndOf(sections - 1),
        }
    }
}
