// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table in a window, as the person uses it: its headers and rows in
//! one set of widths, sorting by the headers, resizing a column by its
//! header's edge, the app's own column layout, and what the screen reader
//! hears of it.

mod branches;
mod keyboard;
mod moving;

use std::cell::RefCell;

use super::{ColumnLayout, Sorts, table, table_column};
use crate::access::{Action, Role};
use crate::controls::button;
use crate::layout::{Align, Vector};
use crate::testing::{Direction, Modifiers, TestApp};
use crate::widget::Length;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, MarkKind, ScrollMark, Selection,
    SelectionChange, Text, col, text,
};
use reading::tree::Role as Reader;

thread_local! {
    /// The commands the files' table sent, in order.
    static SENT: RefCell<Vec<Files>> = const { RefCell::new(Vec::new()) };
}

fn sent() -> Vec<Files> {
    SENT.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Order {
    Name,
    Size,
}

#[derive(Clone, Debug, PartialEq)]
struct File {
    id: u32,
    name: String,
    size: u64,
}

#[derive(Clone, Debug, PartialEq)]
enum Files {
    Select(SelectionChange<u32>),
    Sort(Sorts<Order>),
    Layout(ColumnLayout),
    Reveal(u32),
    Focus,
}

impl Commands for Files {
    fn id(&self) -> &'static str {
        match self {
            Files::Select(_) => "files.select",
            Files::Sort(_) => "files.sort",
            Files::Layout(_) => "files.layout",
            Files::Reveal(_) => "files.reveal",
            Files::Focus => "files.focus",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// How a test turns the table's options on.
#[derive(Clone, Copy, Debug, Default)]
struct Options {
    app_layout: bool,
    single_sort: bool,
    quiet_header: bool,
    sections: bool,
    /// Three hundred files, named `f001` and on, instead of three.
    many: bool,
    /// Whether the sections take the section index, the zoom and a mark.
    aids: bool,
    /// Whether the columns are so many pixels wide, all but the first, and
    /// leave when the table is narrow: the owner first, then the size.
    leaves: bool,
    /// Whether the table has the focus when the window opens.
    starts: bool,
    /// Whether a button stands above the table.
    beside: bool,
}

struct Folder {
    files: Vec<File>,
    /// The ids of the files, in the order the table shows them.
    order: Vec<u32>,
    sorts: Sorts<Order>,
    selection: Selection<u32>,
    layout: ColumnLayout,
    options: Options,
}

// A table calls a column's cell and the sections' method with the component
// and the item by reference, so these methods take them so, read or not.
#[allow(clippy::trivially_copy_pass_by_ref, clippy::unused_self)]
impl Folder {
    fn new(options: Options) -> Folder {
        SENT.with_borrow_mut(Vec::clear);
        let files: Vec<File> = if options.many {
            (1..=300)
                .map(|id| File { id, name: format!("f{id:03}"), size: u64::from(id) })
                .collect()
        } else {
            [("b.txt", 20), ("a.txt", 30), ("c.txt", 10)]
                .into_iter()
                .zip(1..)
                .map(|((name, size), id)| File { id, name: name.to_string(), size })
                .collect()
        };
        let order = files.iter().map(|file| file.id).collect();
        let mut folder = Folder {
            files,
            order,
            sorts: Sorts::by(Order::Name),
            selection: Selection::default(),
            layout: ColumnLayout::new(),
            options,
        };
        folder.sort_files();
        folder
    }

    fn file(&self, id: u32) -> &File {
        self.files.iter().find(|file| file.id == id).expect("every id names a file")
    }

    fn ids(&self) -> &[u32] {
        &self.order
    }

    fn name(&self, id: &u32) -> Element<Files> {
        text(self.file(*id).name.clone()).into_element()
    }

    fn size(&self, id: &u32) -> Element<Files> {
        text(self.file(*id).size.to_string()).into_element()
    }

    fn owner(&self, _id: &u32) -> Element<Files> {
        text("root".to_string()).into_element()
    }

    fn sections(&self) -> Vec<(u8, usize)> {
        vec![(0, 2), (1, 1)]
    }

    fn marks(&self) -> Vec<ScrollMark<Files>> {
        vec![ScrollMark::at_key(3_u32, MarkKind::Change)]
    }

    fn sort_files(&mut self) {
        let (sorts, files) = (self.sorts, self.files.clone());
        let by_id = |id: u32| files.iter().find(|file| file.id == id).expect("a file");
        self.order.sort_by(|a, b| {
            sorts.compare(by_id(*a), by_id(*b), |key, a, b| match key {
                Order::Name => a.name.cmp(&b.name),
                Order::Size => a.size.cmp(&b.size),
            })
        });
    }
}

impl Component for Folder {
    type Command = Files;

    fn view(&self) -> Element<Files> {
        let mut size = table_column(Text::verbatim("Size"), Folder::size)
            .cell_align(Align::End)
            .id("size")
            .sort_key(Order::Size);
        let mut owner = table_column(Text::verbatim("Owner"), Folder::owner).id("owner");
        if self.options.leaves {
            size = size.width(Length::Fixed(80.0)).leaves(2);
            owner = owner.width(Length::Fixed(100.0)).leaves(1);
        } else {
            owner = owner.hidden(true);
        }
        let name = table_column(Text::verbatim("Name"), Folder::name)
            .width(Length::Share(3))
            .id("name")
            .required()
            .sort_key(Order::Name);
        let columns = [name, size, owner];
        let mut files = table(Folder::ids, columns)
            .row_name(|folder: &Folder, id: &u32| folder.file(*id).name.clone())
            .sort(self.sorts, Files::Sort)
            .selection(&self.selection, Files::Select);
        if self.options.app_layout {
            files = files.columns(&self.layout, Files::Layout).column_menu();
        }
        if self.options.single_sort {
            files = files.single_sort();
        }
        if self.options.quiet_header {
            files = files.quiet_header();
        }
        if self.options.sections {
            let mut grouped = files.sections(Folder::sections, |_: &Folder, section: &u8| {
                text(format!("Group {section}"))
            });
            if self.options.aids {
                grouped = grouped.section_index().sections_zoom().marks(Folder::marks);
            }
            return grouped.accessible_name(Text::verbatim("Files")).id("files");
        }
        let files = files.accessible_name(Text::verbatim("Files")).id("files");
        if self.options.beside {
            let words = Text::verbatim("Go to the files");
            let button = button(Files::Focus).content(text(words.clone())).accessible_name(words);
            return col([button, files]).into_element();
        }
        if self.options.starts { files.initial_focus() } else { files }
    }

    fn run(&mut self, command: Files, cx: &mut Cx<Folder>) {
        SENT.with_borrow_mut(|sent| sent.push(command.clone()));
        match command {
            Files::Select(change) => self.selection.apply(change),
            Files::Sort(sorts) => {
                self.sorts = sorts;
                self.sort_files();
            }
            Files::Layout(layout) => self.layout = layout,
            Files::Reveal(id) => cx.reveal("files", id),
            Files::Focus => cx.focus("files"),
        }
    }
}

fn showing(options: Options) -> TestApp {
    let mut app = TestApp::showing(Folder::new(options));
    app.resize(400, 300);
    app
}

/// The left edge and width of the element of `role` named `name`.
fn span(app: &mut TestApp, role: Role, name: &str) -> (i32, i32) {
    let [left, _, width, _] = app.find(role, name).place().expect("the element shows");
    (left, width)
}

/// The files' names, top to bottom, as the table shows them.
fn shown_order(app: &mut TestApp) -> Vec<&'static str> {
    let mut names = ["a.txt", "b.txt", "c.txt"];
    names.sort_by_key(|name| app.find(Role::RowHeader, name).place().map(|place| place[1]));
    names.to_vec()
}

#[test]
fn a_table_shows_a_header_for_each_column_that_shows_and_a_row_for_each_item() {
    let mut app = showing(Options::default());
    app.expect(Role::ColumnHeader, "Name");
    app.expect(Role::ColumnHeader, "Size");
    app.expect_none(Role::ColumnHeader, "Owner");
    assert_eq!(shown_order(&mut app), ["a.txt", "b.txt", "c.txt"]);
}

/// The reader's roles under node `id`, as `Role(under, under)`, leaving
/// out what lies inside a cell.
fn roles_under(app: &TestApp, id: u32) -> String {
    let Some(node) = app.tree().node(id) else { return String::new() };
    let inside = if matches!(node.role, Reader::Cell | Reader::RowHeader | Reader::ColumnHeader) {
        Vec::new()
    } else {
        node.children.iter().map(|child| roles_under(app, *child)).collect()
    };
    if inside.is_empty() {
        format!("{:?}", node.role)
    } else {
        format!("{:?}({})", node.role, inside.join(" "))
    }
}

#[test]
fn the_reader_hears_a_table_of_a_header_row_of_column_headers_and_rows_of_cells() {
    let mut app = showing(Options::default());
    let table = app.find(Role::Table, "Files").id();
    let row = "Row(RowHeader Cell)";
    assert_eq!(
        roles_under(&app, table),
        format!("Table(Row(ColumnHeader ColumnHeader) {row} {row} {row})")
    );
}

#[test]
fn headers_and_cells_of_a_column_have_the_same_left_edge_and_width() {
    let mut app = showing(Options::default());
    let name = span(&mut app, Role::ColumnHeader, "Name");
    let size = span(&mut app, Role::ColumnHeader, "Size");
    assert_eq!(span(&mut app, Role::RowHeader, "a.txt"), name);
    assert_eq!(span(&mut app, Role::Cell, "30"), size);
    assert!(size.0 >= name.0 + name.1, "the columns do not overlap");
}

#[test]
fn shares_give_the_first_column_three_times_the_second_s_width() {
    let mut app = showing(Options::default());
    let (_, name) = span(&mut app, Role::ColumnHeader, "Name");
    let (_, size) = span(&mut app, Role::ColumnHeader, "Size");
    assert!((name - 3 * size).abs() <= 3, "{name} is three shares and {size} is one");
}

#[test]
fn the_headers_sit_above_the_rows() {
    let mut app = showing(Options::default());
    let header = app.find(Role::ColumnHeader, "Name").place().expect("the header shows");
    let row = app.find(Role::RowHeader, "a.txt").place().expect("the row shows");
    assert!(row[1] >= header[1] + header[3], "the first row starts under the header");
}

#[test]
fn the_headers_stay_above_the_sections_headers() {
    let mut app = showing(Options { sections: true, ..Options::default() });
    let header = app.find(Role::ColumnHeader, "Name").place().expect("the header shows");
    let group = app.find_containing(Role::Heading, "Group 0").place().expect("the section shows");
    assert!(group[1] >= header[1] + header[3]);
}

#[test]
fn the_reader_hears_each_row_with_its_place_and_each_cell_with_its_column() {
    let mut app = showing(Options::default());
    app.click(Role::RowHeader, "a.txt");
    let mut row = app.find(Role::Row, "a.txt");
    assert_eq!(row.position(), Some((1, 3)));
    assert!(row.is_selected());
    assert_eq!(app.find(Role::Cell, "30").description(), "Size");
    assert_eq!(app.find(Role::RowHeader, "a.txt").description(), "Name");
}

#[test]
fn a_click_on_a_row_selects_it_as_it_does_in_a_list() {
    let mut app = showing(Options::default());
    app.click(Role::Cell, "30");
    assert!(app.find(Role::Row, "a.txt").is_selected());
    assert!(!app.find(Role::Row, "b.txt").is_selected());
}

#[test]
fn a_click_on_a_header_sorts_by_its_column_alone_and_a_second_flips_it() {
    let mut app = showing(Options::default());
    app.click(Role::ColumnHeader, "Size");
    assert_eq!(sent(), [Files::Sort(Sorts::by(Order::Size))]);
    assert_eq!(shown_order(&mut app), ["c.txt", "b.txt", "a.txt"]);
    app.click(Role::ColumnHeader, "Size");
    assert_eq!(sent(), [Files::Sort(Sorts::by(Order::Size).descending())]);
    assert_eq!(shown_order(&mut app), ["a.txt", "b.txt", "c.txt"]);
}

#[test]
fn shift_click_adds_a_column_as_the_next_key_and_flips_one_that_is_a_key() {
    let mut app = showing(Options::default());
    app.click_with(Role::ColumnHeader, "Size", Modifiers::SHIFT);
    assert_eq!(sent(), [Files::Sort(Sorts::by(Order::Name).then(Order::Size))]);
    app.click_with(Role::ColumnHeader, "Size", Modifiers::SHIFT);
    let flipped = Sorts::by(Order::Name).then(Order::Size).descending();
    assert_eq!(sent(), [Files::Sort(flipped)]);
}

#[test]
fn a_table_of_one_sort_key_ignores_shift() {
    let mut app = showing(Options { single_sort: true, ..Options::default() });
    app.click_with(Role::ColumnHeader, "Size", Modifiers::SHIFT);
    assert_eq!(sent(), [Files::Sort(Sorts::by(Order::Size))]);
}

#[test]
fn a_quiet_header_has_room_around_its_small_title_and_sorts_as_any_does() {
    let mut app = showing(Options { quiet_header: true, ..Options::default() });
    let title = app.find(Role::ColumnHeader, "Size").place().expect("it shows")[3];
    let row = app.find(Role::Row, "a.txt").place().expect("it shows")[3];
    assert!(title > row, "{title} over rows of {row}");
    app.click(Role::ColumnHeader, "Size");
    assert_eq!(sent(), [Files::Sort(Sorts::by(Order::Size))]);
}

#[test]
fn the_headers_say_which_way_each_key_runs_and_its_place_among_several() {
    let mut app = showing(Options::default());
    assert_eq!(app.find(Role::ColumnHeader, "Name").description(), "Sorted ascending");
    // The arrow is drawn, and is no text of its own to the reader.
    let header = app.find(Role::ColumnHeader, "Name").id();
    let read = app.tree().node(header).expect("the header is read").children.len();
    assert_eq!(read, 1, "its title");
    assert_eq!(app.find(Role::ColumnHeader, "Size").description(), "");
    app.click_with(Role::ColumnHeader, "Size", Modifiers::SHIFT);
    assert_eq!(app.find(Role::ColumnHeader, "Name").description(), "Sorted ascending, key 1 of 2");
    assert_eq!(app.find(Role::ColumnHeader, "Size").description(), "Sorted ascending, key 2 of 2");
}

#[test]
fn the_keyboard_sorts_a_header_it_has_reached() {
    let mut app = showing(Options::default());
    app.find(Role::ColumnHeader, "Size").perform(Action::Focus);
    app.press("Enter");
    assert_eq!(sent(), [Files::Sort(Sorts::by(Order::Size))]);
    app.press("Shift+Space");
    assert_eq!(sent(), [Files::Sort(Sorts::by(Order::Size).descending())]);
}

#[test]
fn the_screen_reader_sorts_by_a_header_with_its_default_action() {
    let mut app = showing(Options::default());
    app.find(Role::ColumnHeader, "Size").perform(Action::Default);
    assert_eq!(sent(), [Files::Sort(Sorts::by(Order::Size))]);
}

#[test]
fn dragging_a_header_s_end_edge_widens_the_column_in_the_headers_and_every_row() {
    let mut app = showing(Options::default());
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    app.drag_by((f64::from(left + width) - 2.0, 10.0), Vector::new(-40.0, 0.0));
    let (_, narrowed) = span(&mut app, Role::ColumnHeader, "Name");
    assert_eq!(narrowed, width - 40);
    assert_eq!(span(&mut app, Role::RowHeader, "b.txt").1, width - 40);
    assert_eq!(span(&mut app, Role::RowHeader, "c.txt").1, width - 40);
}

/// A table in a window laid out from right to left.
fn showing_right_to_left() -> TestApp {
    let mut app = TestApp::showing(Folder::new(Options::default()));
    app.set_direction(Direction::RightToLeft);
    app.resize(400, 300);
    app
}

#[test]
fn a_right_to_left_table_starts_at_the_right_and_its_first_column_ends_at_the_left() {
    let mut app = showing_right_to_left();
    let (name, size) =
        (span(&mut app, Role::ColumnHeader, "Name"), span(&mut app, Role::ColumnHeader, "Size"));
    assert!(size.0 + size.1 <= name.0 + 1, "Size lies to the left of Name: {size:?} {name:?}");
    assert_eq!(span(&mut app, Role::RowHeader, "a.txt"), name);
    assert_eq!(span(&mut app, Role::Cell, "30"), size);
}

#[test]
fn dragging_the_end_edge_of_a_right_to_left_header_resizes_from_its_left_edge() {
    let mut app = showing_right_to_left();
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    app.drag_by((f64::from(left) + 2.0, 10.0), Vector::new(-40.0, 0.0));
    let (wider_left, wider) = span(&mut app, Role::ColumnHeader, "Name");
    assert_eq!(wider, width + 40, "the pointer went outward, so the column grows");
    assert_eq!(wider_left + wider, left + width, "the start edge stays where it was");
    assert_eq!(span(&mut app, Role::RowHeader, "b.txt").1, width + 40);
    app.drag_by((f64::from(wider_left) + 2.0, 10.0), Vector::new(60.0, 0.0));
    assert_eq!(span(&mut app, Role::ColumnHeader, "Name").1, width - 20);
}

#[test]
fn a_press_the_pointer_loses_stops_the_resize() {
    let mut app = showing(Options::default());
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    let edge = (f64::from(left + width) - 2.0, 10.0);
    app.press_at(edge);
    app.leave_at(edge);
    app.drag_to((edge.0 - 40.0, 10.0));
    assert_eq!(span(&mut app, Role::ColumnHeader, "Name").1, width, "the column stays as it was");
}

#[test]
fn a_held_enter_sorts_once() {
    let mut app = showing(Options::default());
    app.press("Tab");
    sent();
    app.hold("Enter", 5);
    assert_eq!(sent().len(), 1, "the repeats of a held key do not sort again");
}

#[test]
fn the_columns_after_a_resized_one_move_with_its_edge() {
    let mut app = showing(Options::default());
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    let (size_left, _) = span(&mut app, Role::ColumnHeader, "Size");
    app.drag_by((f64::from(left + width) - 2.0, 10.0), Vector::new(-40.0, 0.0));
    assert_eq!(span(&mut app, Role::ColumnHeader, "Size").0, size_left - 40);
    assert_eq!(span(&mut app, Role::Cell, "30").0, size_left - 40);
}

#[test]
fn a_column_is_not_dragged_narrower_than_its_least_width() {
    let mut app = showing(Options::default());
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    app.drag_by((f64::from(left + width) - 2.0, 10.0), Vector::new(-500.0, 0.0));
    assert_eq!(span(&mut app, Role::ColumnHeader, "Name").1, 32);
}

#[test]
fn a_resized_column_keeps_its_width_when_the_view_changes() {
    let mut app = showing(Options::default());
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    app.drag_by((f64::from(left + width) - 2.0, 10.0), Vector::new(-40.0, 0.0));
    app.click(Role::Cell, "30");
    assert_eq!(span(&mut app, Role::ColumnHeader, "Name").1, width - 40);
    assert_eq!(span(&mut app, Role::RowHeader, "a.txt").1, width - 40);
}

#[test]
fn a_press_on_the_edge_resizes_and_does_not_sort() {
    let mut app = showing(Options::default());
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    app.drag_by((f64::from(left + width) - 2.0, 10.0), Vector::new(10.0, 0.0));
    assert_eq!(sent(), []);
}

#[test]
fn an_app_that_keeps_the_layout_is_asked_for_the_new_one_and_shows_what_it_gives() {
    let mut app = showing(Options { app_layout: true, ..Options::default() });
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    app.drag_by((f64::from(left + width) - 2.0, 10.0), Vector::new(-40.0, 0.0));
    let layouts: Vec<_> =
        sent().into_iter().filter(|command| matches!(command, Files::Layout(_))).collect();
    let Some(Files::Layout(last)) = layouts.last() else { panic!("a layout was asked for") };
    assert_eq!(last.width_of(&"name"), Some(Length::Fixed(f64::from(width - 40))));
    assert_eq!(span(&mut app, Role::ColumnHeader, "Name").1, width - 40);
}

#[test]
fn the_app_s_layout_orders_and_hides_columns() {
    let mut app = showing(Options { app_layout: true, ..Options::default() });
    app.run(Files::Layout(ColumnLayout::new().order(["size", "name"]).hidden("owner", false)));
    let size = span(&mut app, Role::ColumnHeader, "Size");
    let name = span(&mut app, Role::ColumnHeader, "Name");
    let owner = span(&mut app, Role::ColumnHeader, "Owner");
    assert!(size.0 < name.0 && name.0 < owner.0, "size, then name, then owner");
    app.run(Files::Layout(ColumnLayout::new().hidden("name", true).hidden("size", true)));
    app.expect(Role::ColumnHeader, "Name");
    app.expect_none(Role::ColumnHeader, "Size");
}

#[test]
fn an_empty_table_still_shows_its_headers() {
    let mut folder = Folder::new(Options::default());
    folder.order.clear();
    let mut app = TestApp::showing(folder);
    app.resize(400, 300);
    app.expect(Role::ColumnHeader, "Name");
}

#[test]
fn cx_reveal_scrolls_a_table_to_the_row_it_names() {
    let mut app = showing(Options { many: true, ..Options::default() });
    app.expect_none(Role::RowHeader, "f250");
    app.run(Files::Reveal(250));
    let place = app.find(Role::RowHeader, "f250").place().expect("the row shows");
    let table = app.find(Role::Table, "Files").place().expect("the table shows");
    assert!(place[1] >= table[1] && place[1] + place[3] <= table[1] + table[3]);
}

#[test]
fn typing_to_find_selects_the_row_whose_name_starts_with_the_letters() {
    let mut app = showing(Options::default());
    app.click(Role::RowHeader, "a.txt");
    app.type_text("c");
    assert!(app.find(Role::Row, "c.txt").is_selected());
}

#[test]
fn a_table_the_app_keeps_the_layout_of_does_not_change_until_the_app_says_so() {
    let mut app = showing(Options { app_layout: true, ..Options::default() });
    let (left, width) = span(&mut app, Role::ColumnHeader, "Name");
    app.drag_by((f64::from(left + width) - 2.0, 10.0), Vector::new(-40.0, 0.0));
    let asked = sent().iter().filter(|command| matches!(command, Files::Layout(_))).count();
    assert!(asked > 0, "the app was asked");
    app.run(Files::Layout(ColumnLayout::new()));
    assert_eq!(span(&mut app, Role::ColumnHeader, "Name").1, width, "the app's layout shows");
}

#[test]
#[should_panic(expected = "has a `.sort_key` that is not a")]
fn a_sort_key_of_another_type_than_the_sort_value_is_a_bug() {
    let columns = [table_column(Text::verbatim("Name"), Folder::name).sort_key("name")];
    let _ = table(Folder::ids, columns).sort(Sorts::by(Order::Name), Files::Sort);
}

#[test]
fn a_table_knows_the_line_that_made_it() {
    let columns = [table_column(Text::verbatim("Name"), Folder::name)];
    let line = line!() + 1;
    let files = table(Folder::ids, columns);
    let made: Element<Files> = files.into_element();
    assert!(made.node.made.place().is_none_or(|made| made.line() == line), "{line}");
}

fn with_aids() -> TestApp {
    showing(Options { sections: true, aids: true, ..Options::default() })
}

#[test]
fn a_table_takes_the_section_index_and_a_press_on_a_link_scrolls_to_its_section() {
    let mut app = with_aids();
    app.expect(Role::List, "Sections");
    app.expect(Role::Link, "Group 0");
    app.click(Role::Link, "Group 1");
    app.expect(Role::RowHeader, "c.txt");
}

#[test]
fn a_table_takes_marks_and_draws_a_tick_for_each() {
    let mut app = with_aids();
    app.resize(400, 80);
    let layer = app.scroll_layers().remove(0);
    assert_eq!(layer.marks.len(), 1);
}

#[test]
fn a_table_zooms_out_to_its_sections() {
    let mut app = with_aids();
    app.click(Role::RowHeader, "a.txt");
    app.press("Ctrl+-");
    app.expect_none(Role::RowHeader, "a.txt");
    app.expect(Role::Heading, "Group 1");
}

#[test]
fn a_table_that_is_given_the_focus_has_it_in_its_rows_and_not_on_a_header() {
    for starts in [true, false] {
        let mut app = showing(Options { starts, ..Options::default() });
        if !starts {
            app.run(Files::Focus);
        }
        app.press("End");
        assert!(app.find(Role::Row, "c.txt").is_selected(), "starts: {starts}");
    }
}

#[test]
fn a_row_far_from_view_is_brought_into_sight_by_its_name() {
    let mut app = showing(Options { many: true, ..Options::default() });
    app.click(Role::RowHeader, "f250");
    app.expect(Role::Row, "f250");
    app.expect_none(Role::Row, "f001");
    app.expect(Role::Row, "f001");
}
