// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What one view of a table shares among its parts: the columns it
//! declared, the layout they have, and the commands a click on a header
//! sends.
//!
//! The header's cells, the rows and the table's own widget each hold the
//! same [`Shared`], so a column dragged wider is wider in every row at the
//! next layout. A view makes a new one, and the table's widget carries the
//! person's widths from one to the next (`widget.rs`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::element::Act;
use crate::key::ElementKey;
use crate::widget::Length;

use super::columns::{ColumnLayout, LEAST_WIDTH, Meta, Shown};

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

/// What a view of a table shares.
pub(super) struct Shared {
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
    /// The widths of the header's cells, which the table's widget sets at
    /// each layout for the header's row to lay them out by.
    widths: RefCell<Vec<f64>>,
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
            widths: RefCell::default(),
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

    pub(super) fn widths(&self) -> Vec<f64> {
        self.widths.borrow().clone()
    }

    pub(super) fn set_widths(&self, widths: &[f64]) {
        self.widths.borrow_mut().clear();
        self.widths.borrow_mut().extend_from_slice(widths);
    }

    /// The columns that show, in order.
    pub(super) fn arrange(&self) -> Vec<Shown> {
        self.layout.borrow().arrange(&self.columns)
    }

    /// How long the column `column` is, as the layout or its declaration
    /// says.
    pub(super) fn length_of(&self, column: usize) -> Length {
        let meta = &self.columns[column];
        self.layout.borrow().width_of_key(&meta.id).unwrap_or(meta.width)
    }

    /// Makes the column `column` `width` pixels wide, at least
    /// [`LEAST_WIDTH`]. When the app keeps the layout, the layout is left
    /// as it is and the command that asks the app for the new one comes
    /// back.
    pub(super) fn resize(&self, column: usize, width: f64) -> Option<Act> {
        let id = &self.columns[column].id;
        let wider = self.layout.borrow().widened(id, Length::Fixed(width.max(LEAST_WIDTH)));
        match &*self.app.borrow() {
            Some(make) => Some(make(wider)),
            None => {
                *self.layout.borrow_mut() = wider;
                None
            }
        }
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
