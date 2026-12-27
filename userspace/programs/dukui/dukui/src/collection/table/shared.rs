// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one view of a table shares among its parts: the columns it
//! declared, the layout they have, and the commands a click on a header
//! sends.
//!
//! The header's cells, the rows and the table's own widget each hold the
//! same [`Shared`], so a column dragged wider is wider in every row at the
//! next layout. A view makes a new one, and the table's widget carries
//! what is not the view's from one to the next (`widget.rs`): the person's
//! widths, and a header being dragged.
//!
//! Where the columns keep their widths in a view too narrow for them
//! (`.wide()`, `../wide.rs`), it also has how far the rows are moved
//! sideways, by which the header's row and every other place the cell that
//! names a row: that stays where the others pass under it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dukui_tokens::Token;

use crate::element::Act;
use crate::key::ElementKey;
use crate::layout::{Gap, Point, Rect, Size};
use crate::render::Painter;
use crate::widget::{Length, PaintCx};

use super::columns::{ColumnLayout, LEAST_SHARED, LEAST_WIDTH, MOST_WIDTH, Meta};
use super::fit::{Wish, all_of, fit, landing};

/// How thick the line is after a cell that others pass under.
const LINE: f64 = 1.0;

/// How a header shows that its column is a sort key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    pub(super) descending: bool,
    /// Which key of several it is, from 1, when there are several.
    pub(super) place: Option<(usize, usize)>,
}

/// The command a click on the header of a key sends, with Shift held when
/// the second argument is true.
type Click = Rc<dyn Fn(&ElementKey, bool) -> Option<Act>>;

/// The sort a table shows and the command a click on a header sends.
pub(super) struct Sorting {
    /// The keys it is sorted by, in order, and whether each descends.
    pub(super) keys: Vec<(ElementKey, bool)>,
    /// The command that sorts as a click on the header of a key asks.
    pub(super) click: Click,
}

/// The maker of the command that tells the app its columns' new layout.
pub(super) type MakeLayout = Rc<dyn Fn(ColumnLayout) -> Act>;

/// A header the person drags to move its column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Dragged {
    /// The column, as its place among those declared.
    pub(super) column: usize,
    /// How far from its place the header is, toward the end of the row, in
    /// logical pixels.
    pub(super) by: f64,
}

/// The cell of a row that stays in view as the rows move sideways, once it
/// is over those that pass under it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Still(Option<Over>);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Over {
    /// The cell, as its place in the row.
    cell: usize,
    /// Where it ends, from the row's start.
    end: f64,
    /// How wide the row is, in which that is counted from the right where the
    /// row is mirrored.
    row: f64,
    mirrored: bool,
}

impl Still {
    /// The cell `cell` of a row `row` wide, `width` wide itself, whose place
    /// among the others is `left` and which is at `at`.
    pub(super) fn new(
        cell: usize,
        row: f64,
        (left, at, width): (f64, f64, f64),
        mirrored: bool,
    ) -> Still {
        Still((at > left).then_some(Over { cell, end: at + width, row, mirrored }))
    }

    /// Whether the cell `cell` shows at `at` of the row.
    pub(super) fn shows_at(&self, cell: usize, at: Point) -> bool {
        self.0.is_none_or(|over| {
            let from_start = if over.mirrored { over.row - at.x } else { at.x };
            cell == over.cell || from_start >= over.end
        })
    }

    /// Draws the cells in view: those that move only where the one that stays
    /// is not, and a line where it ends.
    pub(super) fn paint_cells(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let seen = painter.visible();
        let in_view = |cell: usize| {
            let place = cx.child_place(cell);
            place.is_some_and(|place| place.left() < seen.right() && place.right() > seen.left())
        };
        let shown = (0..cx.len()).filter(|cell| in_view(*cell));
        let Some(over) = self.0 else {
            return shown.for_each(|cell| cx.paint_child(cell, painter));
        };
        let bounds = cx.bounds();
        // On whole device pixels, or the clip would be drawn apart.
        let whole = |x: f64| (x * cx.scale()).round() / cx.scale();
        let (from, to, line) = if over.mirrored {
            let edge = whole(bounds.right() - over.end);
            (seen.left(), edge, edge - LINE)
        } else {
            let edge = whole(bounds.left() + over.end);
            (edge, seen.right(), edge)
        };
        let rest = Size::new((to - from).max(0.0), seen.height());
        painter.only(Rect::new(Point::new(from, seen.top()), rest), |painter| {
            for cell in shown.filter(|cell| *cell != over.cell) {
                cx.paint_child(cell, painter);
            }
        });
        cx.paint_child(over.cell, painter);
        let line = Rect::new(Point::new(line, bounds.top()), Size::new(LINE, bounds.height()));
        painter.fill(&line, cx.color(Token::Border));
    }
}

/// What the table's widget found at its last layout.
#[derive(Clone, Debug, Default)]
pub(super) struct Measured {
    /// The room the columns have.
    pub(super) room: f64,
    /// The widths of the header's cells, by the columns that show; none
    /// for one that left as the table is too narrow.
    pub(super) widths: Vec<Option<f64>>,
    /// How wide each declared column would have to be to show all of what
    /// it holds in the rows in view and its header; 0 for one not in view.
    pub(super) natural: Vec<f64>,
}

/// What a view of a table shares.
pub(in crate::collection) struct Shared {
    pub(super) columns: Vec<Meta>,
    layout: RefCell<ColumnLayout>,
    /// The app keeps the layout, and this makes the command a change of it
    /// sends.
    app: RefCell<Option<MakeLayout>>,
    sorting: RefCell<Option<Sorting>>,
    /// Whether a click sorts by one key at a time, whatever keys are held.
    single_sort: Cell<bool>,
    /// Whether the headers open the menu of columns.
    menu: Cell<bool>,
    /// Whether the header is small and muted.
    quiet: Cell<bool>,
    /// The room around the rows, which the header leaves at its ends too.
    inset: Cell<Option<Gap>>,
    /// What the table's widget measured, which the header's row lays its
    /// cells out by.
    measured: RefCell<Measured>,
    dragged: Cell<Option<Dragged>>,
    /// How far from the start of a row the cell that names it begins.
    pub(super) names_from: Cell<f64>,
    /// Whether the columns keep their widths in a view too narrow for them.
    wide: Cell<bool>,
    /// How far the rows are moved sideways, and the room of their view.
    across: Cell<(f64, f64)>,
    /// Whether the table is one of a tree, whose naming cell begins at its
    /// start: the arrow is there.
    pub(super) branches: Cell<bool>,
}

impl Shared {
    pub(super) fn new(columns: Vec<Meta>) -> Rc<Shared> {
        Rc::new(Shared {
            columns,
            layout: RefCell::default(),
            app: RefCell::default(),
            sorting: RefCell::default(),
            single_sort: Cell::new(false),
            menu: Cell::new(false),
            quiet: Cell::new(false),
            inset: Cell::new(None),
            measured: RefCell::default(),
            dragged: Cell::new(None),
            names_from: Cell::new(0.0),
            wide: Cell::new(false),
            across: Cell::new((0.0, 0.0)),
            branches: Cell::new(false),
        })
    }

    pub(super) fn keep_layout(&self, layout: ColumnLayout, make: MakeLayout) {
        *self.layout.borrow_mut() = layout;
        *self.app.borrow_mut() = Some(make);
    }

    pub(super) fn sort_by(&self, sorting: Sorting) {
        *self.sorting.borrow_mut() = Some(sorting);
    }

    pub(super) fn sort_one_key_at_a_time(&self) {
        self.single_sort.set(true);
    }

    pub(super) fn offer_menu(&self) {
        self.menu.set(true);
    }

    pub(super) fn quiet_header(&self) {
        self.quiet.set(true);
    }

    pub(super) fn is_quiet(&self) -> bool {
        self.quiet.get()
    }

    /// Whether the table's widget keeps the layout, as the app does not.
    pub(super) fn widget_keeps_layout(&self) -> bool {
        self.app.borrow().is_none()
    }

    pub(super) fn layout(&self) -> ColumnLayout {
        self.layout.borrow().clone()
    }

    pub(super) fn set_layout(&self, layout: ColumnLayout) {
        *self.layout.borrow_mut() = layout;
    }

    /// Whether the headers open the menu of columns. Without the app's
    /// layout there is nothing for the menu to change.
    pub(super) fn has_menu(&self) -> bool {
        self.menu.get() && !self.widget_keeps_layout()
    }

    pub(super) fn menu_lacks_layout(&self) -> bool {
        self.menu.get() && self.widget_keeps_layout()
    }

    /// Whether the person moves columns by their headers: the rows are
    /// described in the columns' order, so only the app can change it.
    pub(super) fn moves(&self) -> bool {
        !self.widget_keeps_layout()
    }

    pub(super) fn leave_room(&self, inset: Option<Gap>) {
        self.inset.set(inset);
    }

    pub(super) fn inset(&self) -> Option<Gap> {
        self.inset.get()
    }

    pub(super) fn keep_widths(&self, wide: bool) {
        self.wide.set(wide);
    }

    pub(super) fn is_wide(&self) -> bool {
        self.wide.get()
    }

    /// How far the rows are moved sideways, and the room of their view.
    pub(super) fn across(&self) -> (f64, f64) {
        self.across.get()
    }

    /// Moves the rows sideways. Returns whether that is news.
    pub(super) fn move_across(&self, across: f64, room: f64) -> bool {
        self.across.replace((across, room)) != (across, room)
    }

    /// Which of `columns` names the rows, as its place among them: the one
    /// declared first.
    pub(super) fn naming(columns: &[usize]) -> Option<usize> {
        (0..columns.len()).min_by_key(|at| columns[*at])
    }

    /// Where a cell that names a row, or its header, is along the row, whose
    /// place among the others is `left` and which is `width` wide: it does
    /// not leave the view at the start, unless it would take more than half
    /// of that.
    pub(super) fn stays_at(&self, left: f64, width: f64) -> f64 {
        let (across, room) = self.across.get();
        if self.wide.get() && width <= room / 2.0 { left.max(across) } else { left }
    }

    /// How wide the cell is that stays in view.
    pub(super) fn stays(&self) -> f64 {
        let widths = &self.measured.borrow().widths;
        let naming = Self::naming(&self.arrange()).and_then(|at| *widths.get(at)?);
        naming.filter(|width| self.wide.get() && *width <= self.across.get().1 / 2.0).unwrap_or(0.0)
    }

    pub(super) fn measured(&self) -> Measured {
        self.measured.borrow().clone()
    }

    pub(super) fn set_measured(&self, measured: Measured) {
        *self.measured.borrow_mut() = measured;
    }

    /// Notes that the column `column` needs `width` to show all it holds.
    pub(super) fn note_natural(&self, column: usize, width: f64) {
        let mut measured = self.measured.borrow_mut();
        if measured.natural.len() < self.columns.len() {
            measured.natural.resize(self.columns.len(), 0.0);
        }
        let most = &mut measured.natural[column];
        *most = most.max(width);
    }

    pub(super) fn dragged(&self) -> Option<Dragged> {
        self.dragged.get()
    }

    pub(super) fn set_dragged(&self, dragged: Option<Dragged>) {
        self.dragged.set(dragged);
    }

    /// The columns that show, in order, as places among those declared.
    pub(super) fn arrange(&self) -> Vec<usize> {
        self.layout.borrow().arrange(&self.columns)
    }

    /// How long the column `column` is, as the layout or its declaration
    /// says.
    fn length_of(&self, column: usize) -> Length {
        let meta = &self.columns[column];
        self.layout.borrow().width_of_key(&meta.id).unwrap_or(meta.width)
    }

    /// What the column `column` asks of the table's room. One that shares
    /// the room by its declaration gives some back when the person made it
    /// wider than there is room for.
    fn wish(&self, column: usize) -> Wish {
        let (meta, length) = (&self.columns[column], self.length_of(column));
        let shares = !matches!(meta.width, Length::Fixed(_));
        let some_leave = || self.columns.iter().any(|column| column.leaves.is_some());
        let shared = || {
            let kept = self.wide.get() || some_leave();
            meta.least.unwrap_or(if kept { LEAST_SHARED } else { LEAST_WIDTH })
        };
        let least = match length {
            Length::Fixed(width) if shares => shared().min(width),
            Length::Fixed(width) => width,
            _ => shared(),
        };
        Wish { length, least, leaves: meta.leaves }
    }

    /// How wide each of `columns` is in a row with `room` for them; none
    /// for one that leaves. A row that scrolls sideways has room for all.
    pub(super) fn widths_in(&self, columns: &[usize], room: f64) -> Vec<Option<f64>> {
        let wishes: Vec<Wish> = columns.iter().map(|column| self.wish(*column)).collect();
        let room = if self.wide.get() { room.max(all_of(&wishes)) } else { room };
        fit(&wishes, room)
    }

    /// Gives the table the layout `next`. When the app keeps the layout,
    /// it is left as it is and the command that asks the app for the new
    /// one comes back.
    fn change(&self, next: ColumnLayout) -> Option<Act> {
        match &*self.app.borrow() {
            Some(make) => Some(make(next)),
            None => {
                *self.layout.borrow_mut() = next;
                None
            }
        }
    }

    /// The layout with `column` `width` pixels wide: at least
    /// [`LEAST_WIDTH`], and no wider than leaves the other columns that
    /// show the least they need, unless the rows scroll sideways.
    fn resized(&self, layout: &ColumnLayout, column: usize, width: f64) -> ColumnLayout {
        let measured = self.measured.borrow();
        let others: f64 = self
            .arrange()
            .into_iter()
            .zip(&measured.widths)
            .filter(|(other, shows)| *other != column && shows.is_some())
            .map(|(other, _)| self.wish(other).least)
            .sum();
        let most = (measured.room - others).max(LEAST_WIDTH);
        let most = if self.wide.get() { MOST_WIDTH } else { most };
        let width = width.round().clamp(LEAST_WIDTH, most);
        layout.widened(&self.columns[column].id, Length::Fixed(width))
    }

    /// Makes the column `column` `width` pixels wide, or as near to that
    /// as the table has room for; [`Shared::change`] says what comes back.
    pub(super) fn resize(&self, column: usize, width: f64) -> Option<Act> {
        let next = self.resized(&self.layout.borrow(), column, width);
        self.change(next)
    }

    /// The layout with each of `columns` as wide as what it holds; a
    /// column that nothing in view tells the width of keeps its own.
    pub(super) fn fitted(&self, columns: &[usize]) -> ColumnLayout {
        let natural = self.measured.borrow().natural.clone();
        columns.iter().fold(self.layout(), |layout, column| match natural.get(*column) {
            Some(width) if *width > 0.0 => self.resized(&layout, *column, *width),
            _ => layout,
        })
    }

    /// Makes the column `column` as wide as what it holds.
    pub(super) fn fit_column(&self, column: usize) -> Option<Act> {
        self.change(self.fitted(&[column]))
    }

    /// The command that moves the column `column`, dragged `by` pixels
    /// toward the end of the row, to where it lands; none when that is
    /// where it was.
    pub(super) fn drop_header(&self, dragged: Dragged) -> Option<Act> {
        let shown = self.arrange();
        let cell = shown.iter().position(|column| *column == dragged.column)?;
        let widths = self.measured.borrow().widths.clone();
        if widths.len() != shown.len() {
            return None;
        }
        self.move_among(&shown, &widths, cell, landing(&widths, cell, dragged.by))
    }

    /// The command that moves the column `column` one place toward the end
    /// of the row, or toward its start; none at the row's edge.
    pub(super) fn step_header(&self, column: usize, to_end: bool) -> Option<Act> {
        let shown = self.arrange();
        let cell = shown.iter().position(|shown| *shown == column)?;
        let widths = self.measured.borrow().widths.clone();
        if widths.len() != shown.len() {
            return None;
        }
        let before = widths[..cell].iter().flatten().count();
        let to = if to_end { before + 1 } else { before.checked_sub(1)? };
        self.move_among(&shown, &widths, cell, to)
    }

    /// The command that puts the column of the cell `cell` of `shown`
    /// after the first `to` of the other cells in view.
    fn move_among(
        &self,
        shown: &[usize],
        widths: &[Option<f64>],
        cell: usize,
        to: usize,
    ) -> Option<Act> {
        let others: Vec<usize> =
            (0..shown.len()).filter(|at| *at != cell && widths[*at].is_some()).collect();
        let was = others.iter().filter(|at| **at < cell).count();
        if to == was || to > others.len() {
            return None;
        }
        let before = others.get(to).map(|at| shown[*at]);
        let next = self.layout.borrow().moved(&self.columns, shown[cell], before);
        self.change(next)
    }

    /// The command that gives the app the layout `next`, for the menu of
    /// columns; none when the table's widget keeps the layout.
    pub(super) fn act_for(&self, next: ColumnLayout) -> Option<Act> {
        self.app.borrow().as_ref().map(|make| make(next))
    }

    /// Whether a click on the header of `column` sorts.
    pub(super) fn sortable(&self, column: usize) -> bool {
        self.columns[column].sort.is_some() && self.sorting.borrow().is_some()
    }

    /// How the header of `column` shows its place in the sort, if it has
    /// one.
    pub(super) fn mark(&self, column: usize) -> Option<Mark> {
        let key = self.columns[column].sort.as_ref()?;
        let sorting = self.sorting.borrow();
        let keys = &sorting.as_ref()?.keys;
        let at = keys.iter().position(|(sorted, _)| sorted == key)?;
        Some(Mark {
            descending: keys[at].1,
            place: (keys.len() > 1).then_some((at + 1, keys.len())),
        })
    }

    /// The command a click on the header of `column` sends, with Shift
    /// held when `extend`.
    pub(super) fn sort_click(&self, column: usize, extend: bool) -> Option<Act> {
        let key = self.columns[column].sort.as_ref()?;
        let sorting = self.sorting.borrow();
        (sorting.as_ref()?.click)(key, extend && !self.single_sort.get())
    }
}
