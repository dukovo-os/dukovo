// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `table(items, columns)`: a list whose rows lay `table_column`s' cells
//! side by side under a row of column headers (section 13.2 of the
//! design).
//!
//! A table is a [`List`] of rows, so selection, activation, sections and
//! the rest of section 13.1 are the list's. Around it the table adds the
//! header, whose cells sort the table and resize its columns, and the
//! widths the rows and the header share (`shared.rs`). The table's element
//! holds the header's row of cells and then the list; its widget (`widget.rs`)
//! keeps the two in step.
//!
//! When a column's width does not follow a drag, read `widget.rs`: the rows
//! take their widths from the table's [`ColumnLayout`] when they lay out.
//! When a column is missing or narrower than its layout says, read
//! `fit.rs`.

mod branches;
mod columns;
mod copy;
mod fit;
mod head;
mod header;
mod menu;
mod rows;
mod shared;
mod sorts;
mod source;
#[cfg(all(test, feature = "testing"))]
mod tests;
mod widget;

use std::fmt;
use std::hash::Hash;
use std::rc::Rc;

use crate::command::{Commands, Route};
use crate::element::{Act, Element, IntoElement, Kind};
use crate::key::{ElementKey, ModelKey};
use crate::layout::Align;
use crate::style::Outline;
use crate::widget::Length;
use crate::{Component, Keys, Text};

use super::list::{List, Parts, list};
use super::moves::Move;
use super::options::list_options;
use super::source::{ItemsMethod, ListSource};
use super::ticks::TickState;
use super::tree::Around;

pub use branches::TreeTable;
pub use columns::ColumnLayout;
pub use copy::table_copy;
pub use sorts::{MOST_SORTS, Sort, Sorts};

pub(crate) use widget::list_of;

use columns::Meta;
use head::HeadKind;
use header::HeaderKind;
use rows::{CellKind, RowKind};
pub(super) use shared::Shared;
use shared::Sorting;
use source::Rows;
use widget::TableKind;

/// A method that describes one cell of a table's column.
type CellFn<T, I> = Rc<dyn Fn(&T, &I) -> Element<<T as Component>::Command>>;

/// What describes the cell of each column, in the order they were declared.
type Cells<T, I> = Rc<[CellFn<T, I>]>;

/// A column being described: its title, how wide it is, which way its cell
/// aligns, and the function that describes its cell of each row.
pub struct TableColumn<T: Component, I> {
    id: Option<ModelKey>,
    title: Text,
    width: Length,
    align: Align,
    hidden: bool,
    required: bool,
    rare: bool,
    least: Option<f64>,
    leaves: Option<u32>,
    sort: Option<ElementKey>,
    cell: CellFn<T, I>,
}

/// Makes a column titled `title` whose cell in each row `cell` describes: a method of the component
/// whose view shows the table.
pub fn table_column<T, I, E>(
    title: impl Into<Text>,
    cell: impl Fn(&T, &I) -> E + 'static,
) -> TableColumn<T, I>
where
    T: Component,
    E: IntoElement<T::Command>,
{
    TableColumn {
        id: None,
        title: title.into(),
        width: Length::Fill,
        align: Align::Start,
        hidden: false,
        required: false,
        rare: false,
        least: None,
        leaves: None,
        sort: None,
        cell: Rc::new(move |component, item| cell(component, item).into_element()),
    }
}

impl<T: Component, I> TableColumn<T, I> {
    /// How wide the column is: `Share(n)` of what the fixed columns leave,
    /// the default being one share, or `Fixed(px)`.
    #[must_use]
    pub fn width(mut self, width: Length) -> TableColumn<T, I> {
        self.width = width;
        self
    }

    /// Where the column's cells sit in it, as `Align::End` puts numbers at
    /// the end of their column.
    #[must_use]
    pub fn cell_align(mut self, align: Align) -> TableColumn<T, I> {
        self.align = align;
        self
    }

    /// Names the column, so a [`ColumnLayout`] can speak of it. A column
    /// with no name is named by its place among the table's columns.
    #[must_use]
    pub fn id<N>(mut self, id: N) -> TableColumn<T, I>
    where
        N: Hash + Eq + fmt::Debug + Send + Sync + 'static,
    {
        self.id = Some(ModelKey::new(id));
        self
    }

    /// Hides the column unless a layout shows it.
    #[must_use]
    pub fn hidden(mut self, hidden: bool) -> TableColumn<T, I> {
        self.hidden = hidden;
        self
    }

    /// Keeps the column from being hidden, as the name column of a table
    /// of files is.
    #[must_use]
    pub fn required(mut self) -> TableColumn<T, I> {
        self.required = true;
        self
    }

    /// Has the column leave a table too narrow for all its columns: those
    /// of turn 1 leave first, then those of turn 2, and so on, until the
    /// columns that share the room have their least width. They come back
    /// as the table grows, and the layout does not change.
    ///
    /// A column that sorts the table leaves in its turn too, so a table
    /// that is sorted by it says so elsewhere, as in a menu.
    #[must_use]
    pub fn leaves(mut self, turn: u32) -> TableColumn<T, I> {
        self.leaves = Some(turn);
        self
    }

    /// The least a column that shares the room is wide before the columns
    /// that leave do, in logical pixels: 160, without this.
    #[must_use]
    pub fn least_width(mut self, width: f64) -> TableColumn<T, I> {
        self.least = Some(width);
        self
    }

    /// Lists the column under More in the menu of columns
    /// ([`Table::column_menu`]), apart from those most people choose
    /// among.
    #[must_use]
    pub fn rare(mut self) -> TableColumn<T, I> {
        self.rare = true;
        self
    }

    /// Makes the column's header a sort control for `key`, the key a
    /// table's `.sort` value names the column by.
    #[must_use]
    pub fn sort_key<X>(mut self, key: X) -> TableColumn<T, I>
    where
        X: Hash + Eq + fmt::Debug + 'static,
    {
        self.sort = Some(ElementKey::new(key));
        self
    }
}

/// A table being described: a list of rows under its column headers.
pub struct Table<T: Component, I, K = I, S = ()> {
    list: List<T, I, K, S>,
    shared: Rc<Shared>,
    /// What describes the cell of each column.
    cells: Cells<T, I>,
}

/// Shows the items `items` gives as a table, one row for each, laid out in `columns`. `items` is a
/// method of the component whose view shows the table, as a list's is.
#[track_caller]
pub fn table<T, I, M>(items: M, columns: impl IntoIterator<Item = TableColumn<T, I>>) -> Table<T, I>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    M: for<'a> ItemsMethod<'a, T, I> + 'static,
{
    let (shared, cells) = columns_of(columns);
    Table { list: list(items, row_of(&shared, &cells)), shared, cells }
}

/// What a table's parts share of its `columns`, and what describes the cell
/// of each.
pub(super) fn columns_of<T: Component, I: 'static>(
    columns: impl IntoIterator<Item = TableColumn<T, I>>,
) -> (Rc<Shared>, Cells<T, I>) {
    let (meta, cells): (Vec<Meta>, Vec<CellFn<T, I>>) = columns
        .into_iter()
        .enumerate()
        .map(|(at, column)| {
            let meta = Meta {
                id: column.id.unwrap_or_else(|| ModelKey::new(at)),
                title: column.title,
                width: column.width,
                align: column.align,
                hidden: column.hidden,
                required: column.required,
                rare: column.rare,
                least: column.least,
                leaves: column.leaves,
                sort: column.sort,
            };
            (meta, column.cell)
        })
        .unzip();
    (Shared::new(meta), cells.into())
}

/// What describes the row of an item: a cell for each column that shows.
pub(super) fn row_of<T: Component, I: 'static>(
    shared: &Rc<Shared>,
    cells: &Cells<T, I>,
) -> impl Fn(&T, &I) -> Element<T::Command> + 'static {
    let (shared, cells) = (Rc::clone(shared), Rc::clone(cells));
    move |component: &T, item: &I| describe_row(&shared, &cells, component, item, &|cell| cell)
}

/// The row of `item`: a cell for each column that shows, with what `around`
/// adds to the one that names the row.
fn describe_row<T: Component, I>(
    shared: &Rc<Shared>,
    cells: &[CellFn<T, I>],
    component: &T,
    item: &I,
    around: Around<'_, T::Command>,
) -> Element<T::Command> {
    let shown = shared.arrange();
    // The first column declared names the row, wherever the person moved
    // it.
    let names = shown.iter().min().copied();
    let cells = shown
        .iter()
        .map(|column| {
            let meta = &shared.columns[*column];
            let names = Some(*column) == names;
            let content = cells[*column](component, item);
            let content = if names { around(content) } else { content };
            let align = if names && shared.branches.get() { Align::Start } else { meta.align };
            CellKind::element(content, meta.title.clone(), align, names)
        })
        .collect();
    RowKind::element(shared, shown, cells)
}

impl<T, I, K, S> Table<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    /// Makes the headers sort controls: `value` is how the table is sorted
    /// now, which the headers show, and `make` makes the command a click
    /// on a header sends, with the sorts the click asks for. Sorting the
    /// items is the app's work in `run`.
    ///
    /// # Panics
    ///
    /// In a debug build, when a column's `.sort_key` is not a key of the
    /// type `value` holds.
    #[must_use]
    pub fn sort<X>(
        mut self,
        value: Sorts<X>,
        make: impl Fn(Sorts<X>) -> T::Command + 'static,
    ) -> Table<T, I, K, S>
    where
        X: Clone + Hash + Eq + fmt::Debug + 'static,
    {
        let strangers = self.shared.columns.iter().filter_map(|column| column.sort.as_ref());
        if strangers.into_iter().any(|key| key.downcast::<X>().is_none()) {
            crate::log::bug(format_args!(
                "a column of a table in the view of {} has a `.sort_key` that is not a {}, the \
                 type of the table's `.sort` value",
                std::any::type_name::<T>(),
                std::any::type_name::<X>()
            ));
        }
        let keys: Vec<(ElementKey, bool)> =
            value.iter().map(|sort| (ElementKey::new(sort.key.clone()), sort.descending)).collect();
        self.list.source.order = Rc::from(keys.clone());
        let click = move |key: &ElementKey, extend: bool| {
            let next = value.clicked(key.downcast::<X>()?.clone(), extend)?;
            Some(act(make(next)))
        };
        self.shared.sort_by(Sorting { keys, click: Rc::new(click) });
        self
    }

    /// Sorts by one key at a time: a click with Shift held sorts as a
    /// plain click does.
    #[must_use]
    pub fn single_sort(self) -> Table<T, I, K, S> {
        self.shared.sort_one_key_at_a_time();
        self
    }

    /// Makes the layout of the columns the app's state: `value` is their
    /// order, widths and which are hidden, and `make` makes the command
    /// that tells the app the layout the person's change asks for.
    ///
    /// With it the person also moves a column by dragging its header.
    /// Without it the table keeps the widths itself, and the columns stay
    /// in their order.
    #[must_use]
    pub fn columns(
        self,
        value: &ColumnLayout,
        make: impl Fn(ColumnLayout) -> T::Command + 'static,
    ) -> Table<T, I, K, S> {
        self.shared.keep_layout(value.clone(), Rc::new(move |layout| act(make(layout))));
        self
    }

    /// Makes the header small and muted, for a table whose rows are what the
    /// person looks at and not its columns, such as the files of a folder.
    #[must_use]
    pub fn quiet_header(self) -> Table<T, I, K, S> {
        self.shared.quiet_header();
        self
    }

    /// Opens the menu of columns with a secondary press on a header, or the
    /// menu key while a header has the focus: every column with a mark
    /// beside those that show, a way to fit the one pressed or all of them
    /// to what they hold, and a way to put the columns back as they were
    /// declared.
    ///
    /// The menu changes the layout, so it needs `.columns(value, make)`;
    /// without it a debug build logs a bug, and no menu opens.
    #[must_use]
    pub fn column_menu(self) -> Table<T, I, K, S> {
        self.shared.offer_menu();
        self
    }

    /// The name a person finds a row by when typing to find, which also
    /// names the row for the screen reader, as a list's `.row_name`.
    #[must_use]
    pub fn row_name<N: Into<Text>>(
        self,
        name: impl Fn(&T, &I) -> N + 'static,
    ) -> Table<T, I, K, S> {
        Table { list: self.list.row_name(name), ..self }
    }

    /// Keeps the rows in their places while the person is busy with them, as
    /// a list's `.steady` does. A click on a header sorts them at once.
    #[must_use]
    pub fn steady(self) -> Table<T, I, K, S> {
        Table { list: self.list.steady(), ..self }
    }

    /// Keeps every column as wide as it asks to be, also in a view too narrow
    /// for them all, which then scrolls sideways: none leaves, and one that
    /// shares the room has its least width at least. The cells that name the
    /// rows, those of the column declared first, stay in view while the others
    /// pass under them, unless they take more than half of it.
    #[must_use]
    pub fn wide(self) -> Table<T, I, K, S> {
        Table { list: self.list.wide(), ..self }
    }

    /// Lets the person move rows with Alt+Up and Alt+Down.
    #[must_use]
    pub fn reorder(self, make: impl Fn(Move<K, S>) -> T::Command + 'static) -> Table<T, I, K, S> {
        Table { list: self.list.reorder(make), ..self }
    }

    /// Puts tick boxes at the start of the rows, as a list's `.ticks`.
    #[must_use]
    pub fn ticks(
        self,
        state_of: impl Fn(&T, &K) -> TickState + 'static,
        make: impl Fn(Keys<K>, bool) -> T::Command + 'static,
    ) -> Table<T, I, K, S> {
        Table { list: self.list.ticks(state_of, make), ..self }
    }

    /// Lets `.reorder`'s moves cross sections.
    #[must_use]
    pub fn reorder_across_sections(self) -> Table<T, I, K, S> {
        Table { list: self.list.reorder_across_sections(), ..self }
    }
}

list_options!(Table { shared, cells });

/// The act that sends `command` to the component whose view holds the
/// table.
fn act<C: Commands>(command: C) -> Act {
    Act::new(Rc::new(command), Route::Own)
}

impl<T, I, K, S> IntoElement<T::Command> for Table<T, I, K, S>
where
    T: Component,
    I: Clone + PartialEq + 'static,
    K: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
    S: Hash + Eq + Clone + fmt::Debug + Send + Sync + 'static,
{
    fn into_element(self) -> Element<T::Command> {
        if self.shared.menu_lacks_layout() {
            menu::warn_of_no_layout(std::any::type_name::<T>());
        }
        element_of(self.list.into_parts(), self.shared)
    }
}

/// A table of the rows of the list `parts` makes, under the headers of the
/// columns `shared` has.
pub(super) fn element_of<C>(parts: Parts, shared: Rc<Shared>) -> Element<C> {
    let made = parts.made;
    shared.leave_room(parts.look.inset);
    let wide = parts.look.wide;
    shared.keep_widths(wide);
    let source: Rc<dyn ListSource> =
        Rc::new(Rows { list: parts.source, shared: Rc::clone(&shared) });
    let headers = shared.arrange().into_iter();
    let cells = headers.map(|column| HeaderKind::element(&shared, column)).collect();
    let head = HeadKind::element(&shared, cells);
    let kind = Rc::new(TableKind { shared });
    Parts { source, ..parts }.element_in(|rows| {
        let table = Element::new(Kind::Widget(kind), vec![head, rows], false).made(made);
        // The headers of columns out of view go on past the table.
        if wide { table.modified(|modifiers| modifiers.clip = Some(Outline::Rect)) } else { table }
    })
}
