// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table of a tree in a window: the arrow in the cell that names a row,
//! the keys that expand and collapse, sorting within each item, the layout
//! the app keeps and what the screen reader hears.

// A table calls its methods with the component and the key by reference.
#![allow(clippy::trivially_copy_pass_by_ref, clippy::unused_self)]

use std::cell::{Cell, RefCell};

use crate::access::Role;
use crate::collection::{ColumnLayout, Selection, SelectionChange, Sorts, table, table_column};
use crate::style::Scheme;
use crate::testing::{Direction, TestApp, Variants};
use crate::widget::Length;
use crate::{
    Attributes, Commands, Component, Cx, Element, IntoElement, Keys, Text, TreeChildren, text,
};

thread_local! {
    /// How many rows were described.
    static DESCRIBED: Cell<usize> = const { Cell::new(0) };
    static HELD: RefCell<Held> = RefCell::new(Held::default());
}

#[derive(Clone, Debug, Default)]
struct Held {
    selected: Vec<u32>,
    expanded: Vec<u32>,
    loads: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Select(SelectionChange<u32>),
    Sort(Sorts<u8>),
    Layout(ColumnLayout),
    Expanded(Keys<u32>),
    Load(u32),
    /// The parts of the Shell came.
    Came,
}

impl Commands for Act {
    fn id(&self) -> &'static str {
        "programs.act"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        None
    }
}

/// Two programs with parts and one that is still asked for them:
/// 1 Files (3 Search, 4 Thumbnails), 2 Web (5 Tab), 6 Shell.
struct Programs {
    selection: Selection<u32>,
    expanded: Keys<u32>,
    sorts: Sorts<u8>,
    layout: ColumnLayout,
    /// How many parts Files has beyond its two.
    workers: u32,
    /// Whether the parts of Shell are there.
    has_shell: bool,
}

impl Programs {
    fn roots(&self) -> Keys<u32> {
        self.sorted(vec![1, 2, 6])
    }

    fn children(&self, key: &u32) -> TreeChildren<u32> {
        match key {
            1 => TreeChildren::Keys(self.sorted((3..=4).chain(100..100 + self.workers).collect())),
            2 => TreeChildren::Keys(Keys::from([5])),
            6 if self.has_shell => TreeChildren::Keys(Keys::from([7])),
            6 => TreeChildren::Loading,
            _ => TreeChildren::None,
        }
    }

    fn sorted(&self, mut keys: Vec<u32>) -> Keys<u32> {
        keys.sort_by(|a, b| {
            self.sorts.compare(a, b, |key, a, b| match key {
                0 => name(*a).cmp(name(*b)),
                _ => a.cmp(b),
            })
        });
        keys.into_iter().collect()
    }

    fn name(&self, key: &u32) -> Element<Act> {
        DESCRIBED.set(DESCRIBED.get() + 1);
        text(name(*key).to_string()).into_element()
    }

    fn number(&self, key: &u32) -> Element<Act> {
        text(key.to_string()).into_element()
    }
}

fn name(key: u32) -> &'static str {
    match key {
        1 => "Files",
        2 => "Web",
        3 => "Search",
        4 => "Thumbnails",
        5 => "Tab",
        7 => "Job",
        _ => "Shell",
    }
}

impl Component for Programs {
    type Command = Act;

    fn view(&self) -> Element<Act> {
        HELD.with_borrow_mut(|held| {
            held.selected = self.selection.keys().to_vec();
            held.expanded = self.expanded.to_vec();
        });
        let columns = [
            table_column(Text::verbatim("Name"), Programs::name)
                .id("name")
                .width(Length::Share(2))
                .sort_key(0_u8),
            table_column(Text::verbatim("Number"), Programs::number).id("number").sort_key(1_u8),
        ];
        table(Programs::roots, columns)
            .sort(self.sorts, Act::Sort)
            .columns(&self.layout, Act::Layout)
            .selection(&self.selection, Act::Select)
            .row_name(|_: &Programs, key: &u32| name(*key).to_string())
            .children(Programs::children)
            .expanded(&self.expanded, Act::Expanded)
            .on_expand(Act::Load)
            .accessible_name(Text::verbatim("Programs"))
            .into_element()
    }

    fn run(&mut self, command: Act, _cx: &mut Cx<Programs>) {
        match command {
            Act::Select(change) => self.selection.apply(change),
            Act::Sort(sorts) => self.sorts = sorts,
            Act::Layout(layout) => self.layout = layout,
            Act::Expanded(keys) => self.expanded = keys,
            Act::Load(key) => HELD.with_borrow_mut(|held| held.loads.push(key)),
            Act::Came => self.has_shell = true,
        }
    }
}

fn programs(layout: ColumnLayout) -> TestApp {
    with_workers(layout, 0)
}

fn with_workers(layout: ColumnLayout, workers: u32) -> TestApp {
    HELD.with_borrow_mut(|held| *held = Held::default());
    let mut app = TestApp::showing(Programs {
        selection: Selection::default(),
        expanded: Keys::new(),
        sorts: Sorts::by(0),
        layout,
        workers,
        has_shell: false,
    });
    app.resize(400, 300);
    app
}

fn held() -> Held {
    HELD.with_borrow(Held::clone)
}

/// The names of the rows, in the order the reader reaches them.
fn shown(app: &mut TestApp) -> Vec<String> {
    // The first is the row of the headers, which has no name.
    app.find(Role::Table, "Programs").items().split_off(1)
}

#[test]
fn right_expands_a_row_and_left_collapses_it_and_goes_to_its_parent() {
    let mut app = programs(ColumnLayout::new());
    assert_eq!(shown(&mut app), ["Files", "Shell", "Web"]);
    app.click(Role::RowHeader, "Files");
    app.press("Right");
    assert_eq!(shown(&mut app), ["Files", "Search", "Thumbnails", "Shell", "Web"]);
    assert_eq!(held().expanded, [1], "the app holds what is expanded");
    app.press("Right");
    assert_eq!(held().selected, [3], "Right goes on to the first part");
    app.press("Left");
    assert_eq!(held().selected, [1], "Left on a part goes up to its program");
    app.press("Left");
    assert_eq!(shown(&mut app), ["Files", "Shell", "Web"]);
}

#[test]
fn the_reader_hears_a_rows_level_and_whether_it_is_expanded() {
    let mut app = programs(ColumnLayout::new());
    app.click(Role::RowHeader, "Files");
    app.press("Right");
    assert_eq!(app.find(Role::Row, "Files").level(), Some(1));
    assert!(app.find(Role::Row, "Files").is_expanded());
    assert_eq!(app.find(Role::Row, "Search").level(), Some(2));
    assert!(!app.find(Role::Row, "Web").is_expanded());
}

#[test]
fn a_press_on_the_arrow_expands_wherever_the_naming_column_is() {
    for (layout, direction) in [
        (ColumnLayout::new(), Direction::LeftToRight),
        (ColumnLayout::new().order(["number", "name"]), Direction::LeftToRight),
        (ColumnLayout::new(), Direction::RightToLeft),
    ] {
        let mut app = programs(layout);
        app.set_direction(direction);
        let [left, top, width, height] =
            app.find(Role::RowHeader, "Files").place().expect("the row shows");
        // The arrow's place is the first 16 pixels of the cell's content,
        // which the cell's padding comes before.
        let in_from_start = 16;
        let x = match direction {
            Direction::LeftToRight => left + in_from_start,
            Direction::RightToLeft => left + width - in_from_start,
        };
        app.press_at((f64::from(x), f64::from(top + height / 2)));
        assert_eq!(held().expanded, [1], "{direction:?}");
    }
}

#[test]
fn a_sort_orders_the_parts_within_their_program() {
    let mut app = programs(ColumnLayout::new());
    app.click(Role::RowHeader, "Files");
    app.press("Right");
    app.click(Role::ColumnHeader, "Name");
    assert_eq!(shown(&mut app), ["Web", "Shell", "Files", "Thumbnails", "Search"]);
}

#[test]
fn a_row_whose_parts_are_loading_asks_the_app_for_them_once() {
    let mut app = programs(ColumnLayout::new());
    app.click(Role::RowHeader, "Shell");
    app.press("Right");
    app.press("Down");
    assert_eq!(held().loads, [6]);
}

#[test]
fn parts_that_come_late_show_under_their_program_and_move_no_selection() {
    let mut app = programs(ColumnLayout::new());
    app.click(Role::RowHeader, "Shell");
    app.press("Right");
    app.click(Role::RowHeader, "Web");
    app.run(Act::Came);
    app.settle();
    assert_eq!(shown(&mut app), ["Files", "Shell", "Job", "Web"]);
    assert_eq!(held().selected, [2]);
    app.press("Up");
    assert_eq!(held().selected, [7], "the keyboard is where the person left it");
}

#[test]
fn right_to_left_the_arrow_keys_are_the_other_way_round() {
    let mut app = programs(ColumnLayout::new());
    app.set_direction(Direction::RightToLeft);
    app.click(Role::RowHeader, "Files");
    app.press("Left");
    assert_eq!(held().expanded, [1]);
    app.press("Left");
    assert_eq!(held().selected, [3]);
    app.press("Right Right");
    assert!(held().expanded.is_empty());
}

#[test]
fn golden_images_of_a_table_of_a_tree() {
    let mut app = programs(ColumnLayout::new());
    app.click(Role::RowHeader, "Files");
    app.press("Right");
    app.click(Role::RowHeader, "Shell");
    app.press("Right");
    app.press("Up");
    let looks = [
        Variants::one(Scheme::Dark, 100, Direction::LeftToRight),
        Variants::one(Scheme::Light, 100, Direction::LeftToRight),
        Variants::one(Scheme::HighContrast, 200, Direction::RightToLeft),
    ];
    for look in looks {
        app.snapshot_in("tree-table", look);
    }
}

#[test]
fn a_program_of_a_hundred_thousand_parts_describes_the_rows_in_view_alone() {
    let mut app = with_workers(ColumnLayout::new(), 100_000);
    app.click(Role::RowHeader, "Files");
    DESCRIBED.set(0);
    app.press("Right");
    assert!(DESCRIBED.get() < 120, "{} rows described", DESCRIBED.get());
}
