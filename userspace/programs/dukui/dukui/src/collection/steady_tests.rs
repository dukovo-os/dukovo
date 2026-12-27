// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows that hold still (`steady.rs`): programs by their load in a list, a
//! table, a tree and a list of a `Sorted`'s keys, which another load sorts
//! otherwise while the person points at them, moves through them, or has the
//! menu of one open.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use super::{Selection, SelectionChange, Sorts, TreeChildren, list, table, table_column, tree};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::sorted::Sorted;
use crate::style::Scheme;
use crate::testing::{TestApp, Variants};
use crate::widget::Direction;
use crate::{
    Attributes, Commands, Component, Cx, Keys, Text, button, col, context_menu, menu, row, text,
};

/// A second, after which a monitor reads the loads again.
const SECOND: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, PartialEq)]
enum Work {
    /// Gives a program another load.
    Load(u32, u32),
    /// Gives every program another load, in no order.
    Turn,
    /// The program with this number ended.
    Ended(u32),
    /// A program with this number and load came.
    Came(u32, u32),
    SortBy(Sorts<By>),
    Select(SelectionChange<u32>),
    Open(u32),
    End(u32),
    Elsewhere,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum By {
    Name,
    Load,
}

impl Commands for Work {
    fn id(&self) -> &'static str {
        match self {
            Work::Load(..) => "work.load",
            Work::Turn => "work.turn",
            Work::Ended(_) => "work.ended",
            Work::Came(..) => "work.came",
            Work::SortBy(_) => "work.sort-by",
            Work::Select(_) => "work.select",
            Work::Open(_) => "work.open",
            Work::End(_) => "work.end",
            Work::Elsewhere => "work.elsewhere",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new().internal()
    }

    fn message(&self) -> Option<Text> {
        match self {
            Work::Elsewhere => Some(Text::verbatim("Elsewhere")),
            Work::End(_) => Some(Text::verbatim("End")),
            _ => None,
        }
    }
}

thread_local! {
    /// The programs that were opened, and the ones told to end.
    static OPENED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static TOLD_TO_END: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    /// How many times a row or a cell with a load was described.
    static DESCRIBED: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq)]
struct Program {
    id: u32,
    load: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    List,
    Table,
    /// The programs under one that started them.
    Tree,
    /// By the keys of a `Sorted`.
    Keys,
}

struct Monitor {
    shape: Shape,
    /// Sorted as `sort` says, the most load first unless the person asked for
    /// another order.
    programs: Vec<Program>,
    sorted: Sorted<u32, std::cmp::Reverse<u32>>,
    sort: Sorts<By>,
    selection: Selection<u32>,
}

/// The number of the program that started the others, in a tree.
const SHELL: u32 = 0;

fn name(id: u32) -> String {
    if id == SHELL { "Shell".to_owned() } else { format!("Program {id}") }
}

impl Monitor {
    fn app(shape: Shape) -> TestApp {
        Monitor::app_of(shape, 5)
    }

    fn app_of(shape: Shape, programs: u32) -> TestApp {
        OPENED.take();
        TOLD_TO_END.take();
        let mut monitor = Monitor {
            shape,
            programs: (1..=programs).map(|id| Program { id, load: programs + 95 - id }).collect(),
            sorted: Sorted::new(),
            sort: Sorts::by(By::Load).descending(),
            selection: Selection::default(),
        };
        monitor.arrange();
        let mut app = TestApp::showing(monitor);
        app.resize(400, 400);
        app.expect(Role::Button, "Elsewhere");
        app
    }

    fn arrange(&mut self) {
        let sort = self.sort;
        self.programs.sort_by(|a, b| {
            sort.compare(a, b, |key, a, b| match key {
                By::Name => a.id.cmp(&b.id),
                By::Load => a.load.cmp(&b.load),
            })
        });
        let loads: Vec<Program> = self.programs.clone();
        let load = |id: &u32| loads.iter().find(|p| p.id == *id).map(|p| std::cmp::Reverse(p.load));
        let ids: Vec<u32> =
            self.sorted.keys().iter().copied().chain(loads.iter().map(|p| p.id)).collect();
        self.sorted.update(ids, load);
    }

    /// The load of a program that is there: a component is never asked of one
    /// that is not.
    fn load(&self, id: u32) -> u32 {
        DESCRIBED.set(DESCRIBED.get() + 1);
        self.programs.iter().find(|p| p.id == id).expect("a program that is there").load
    }

    #[allow(clippy::trivially_copy_pass_by_ref)] // A list calls its row method with the key by reference.
    fn row(&self, id: &u32) -> Element<Work> {
        if *id == SHELL {
            return text(name(SHELL)).into_element();
        }
        row![button(Work::End(*id)), text(name(*id)), text(format!("{} percent", self.load(*id)))]
            .into_element()
    }

    fn ids(&self) -> Keys<u32> {
        self.programs.iter().map(|program| program.id).collect()
    }

    fn roots(_: &Monitor) -> Keys<u32> {
        [SHELL].into()
    }

    #[allow(clippy::trivially_copy_pass_by_ref)] // A tree asks for children by the key by reference.
    fn below(&self, id: &u32) -> TreeChildren<u32> {
        if *id == SHELL { TreeChildren::Keys(self.ids()) } else { TreeChildren::None }
    }

    fn rows(&self) -> Element<Work> {
        let menu = || context_menu![menu::item(Work::Elsewhere)];
        let named = Text::verbatim("Programs");
        match self.shape {
            Shape::List => list(
                |this: &Monitor| this.programs.clone(),
                |this: &Monitor, p: &Program| this.row(&p.id),
            )
            .key_by(|program: &Program| program.id)
            .selection(&self.selection, Work::Select)
            .on_activate(Work::Open)
            .steady()
            .context_menu(menu())
            .accessible_name(named)
            .id("programs"),
            Shape::Keys => list(|this: &Monitor| this.sorted.keys(), Monitor::row)
                .selection(&self.selection, Work::Select)
                .on_activate(Work::Open)
                .steady()
                .context_menu(menu())
                .accessible_name(named)
                .id("programs"),
            Shape::Tree => tree(Monitor::roots, Monitor::below, Monitor::row)
                .expanded(&[SHELL].into(), |_| Work::Elsewhere)
                .selection(&self.selection, Work::Select)
                .on_activate(Work::Open)
                .steady()
                .context_menu(menu())
                .accessible_name(named)
                .id("programs"),
            Shape::Table => table(
                Monitor::ids,
                [
                    table_column(Text::verbatim("Name"), |_: &Monitor, id: &u32| text(name(*id)))
                        .sort_key(By::Name),
                    table_column(Text::verbatim("Load"), |this: &Monitor, id: &u32| {
                        text(this.load(*id).to_string())
                    })
                    .sort_key(By::Load),
                ],
            )
            .row_name(|_: &Monitor, id: &u32| Text::data(&name(*id)))
            .sort(self.sort, Work::SortBy)
            .selection(&self.selection, Work::Select)
            .on_activate(Work::Open)
            .steady()
            .accessible_name(named)
            .id("programs"),
        }
    }
}

impl Component for Monitor {
    type Command = Work;

    fn view(&self) -> Element<Work> {
        col![button(Work::Elsewhere), self.rows()].into_element()
    }

    fn run(&mut self, command: Work, _cx: &mut Cx<Monitor>) {
        match command {
            Work::Load(id, load) => {
                if let Some(program) = self.programs.iter_mut().find(|p| p.id == id) {
                    program.load = load;
                }
            }
            Work::Turn => {
                for program in &mut self.programs {
                    program.load = program.id * 7919 % 100_003;
                }
            }
            Work::Ended(id) => self.programs.retain(|program| program.id != id),
            Work::Came(id, load) => self.programs.push(Program { id, load }),
            Work::SortBy(sort) => self.sort = sort,
            Work::Select(change) => self.selection.apply(change),
            Work::Open(id) => OPENED.with_borrow_mut(|opened| opened.push(id)),
            Work::End(id) => TOLD_TO_END.with_borrow_mut(|told| told.push(id)),
            Work::Elsewhere => {}
        }
        self.arrange();
    }
}

/// The numbers of the programs shown, down the window as they are drawn.
fn shown(app: &mut TestApp) -> Vec<u32> {
    let tree = app.tree();
    let mut rows: Vec<(i32, u32)> = tree
        .order()
        .into_iter()
        .filter_map(|id| tree.node(id))
        .filter_map(|node| {
            let number = node.name.strip_prefix("Program ")?.parse().ok()?;
            Some((node.at?[1], number))
        })
        .collect();
    rows.sort_unstable();
    let mut ids: Vec<u32> = rows.into_iter().map(|(_, id)| id).collect();
    // A row and its first cell have one name.
    ids.dedup();
    ids
}

const SHAPES: [Shape; 4] = [Shape::List, Shape::Keys, Shape::Tree, Shape::Table];

fn role(shape: Shape) -> Role {
    match shape {
        Shape::List | Shape::Keys => Role::ListItem,
        Shape::Tree => Role::TreeItem,
        Shape::Table => Role::Row,
    }
}

/// The load that the row of the program `id` shows.
fn load_shown(app: &mut TestApp, shape: Shape, id: u32) -> u32 {
    let words = if shape == Shape::Table {
        app.within(Role::Row, &name(id)).find_containing(Role::Cell, "").text()
    } else {
        app.find(role(shape), &name(id)).description()
    };
    let load = words.split_whitespace().find_map(|word| word.parse().ok());
    load.unwrap_or_else(|| panic!("{} shows no load: {words}", name(id)))
}

/// Has a key choose the second row, with the pointer elsewhere.
fn chosen_by_key(app: &mut TestApp, shape: Shape) {
    app.click(role(shape), &name(1));
    app.hover(Role::Button, "Elsewhere");
    app.press("Down");
}

fn selected(app: &mut TestApp, shape: Shape) -> Vec<u32> {
    let ids = shown(app);
    ids.into_iter().filter(|id| app.find(role(shape), &name(*id)).is_selected()).collect()
}

#[test]
fn rows_move_with_the_order_while_nobody_is_busy_with_them() {
    for shape in SHAPES {
        let mut app = Monitor::app(shape);
        assert_eq!(shown(&mut app), [1, 2, 3, 4, 5], "{shape:?}");
        app.run(Work::Load(5, 200));
        assert_eq!(shown(&mut app), [5, 1, 2, 3, 4], "{shape:?}");
    }
}

#[test]
fn rows_keep_their_places_under_the_pointer_while_what_they_show_changes() {
    for shape in SHAPES {
        let mut app = Monitor::app(shape);
        app.window(0).set_focused(true);
        app.hover(role(shape), &name(3));
        app.run(Work::Load(5, 200));
        assert_eq!(shown(&mut app), [1, 2, 3, 4, 5], "{shape:?}");
        assert_eq!(load_shown(&mut app, shape, 5), 200, "{shape:?}");
        app.advance(60 * SECOND);
        app.settle();
        assert_eq!(shown(&mut app), [1, 2, 3, 4, 5], "{shape:?}, though the pointer lay still");
    }
}

#[test]
fn a_still_pointer_holds_the_rows_for_a_while_in_a_window_without_the_keyboard() {
    for shape in SHAPES {
        let mut app = Monitor::app(shape);
        app.hover(role(shape), &name(3));
        app.window(0).set_focused(false);
        app.run(Work::Load(5, 200));
        app.advance(4 * SECOND);
        assert_eq!(shown(&mut app), [1, 2, 3, 4, 5], "{shape:?}, four seconds on");
        app.advance(2 * SECOND);
        app.settle();
        assert_eq!(shown(&mut app), [5, 1, 2, 3, 4], "{shape:?}, once the pointer lay still");
    }
}

#[test]
fn a_window_that_loses_the_keyboard_shows_the_order_that_waited() {
    let mut app = Monitor::app(Shape::List);
    app.window(0).set_focused(true);
    app.hover(Role::ListItem, &name(3));
    app.run(Work::Load(5, 200));
    app.advance(10 * SECOND);
    assert_eq!(shown(&mut app), [1, 2, 3, 4, 5]);
    app.window(0).set_focused(false);
    app.advance(SECOND);
    app.settle();
    assert_eq!(shown(&mut app), [5, 1, 2, 3, 4]);
}

#[test]
fn a_second_tap_is_on_the_row_that_had_the_first() {
    let mut app = Monitor::app(Shape::List);
    let at = app.find(Role::ListItem, &name(3)).place().expect("it shows");
    let middle = (f64::from(at[0] + at[2] / 2), f64::from(at[1] + at[3] / 2));
    app.tap_at(middle);
    app.run(Work::Load(5, 200));
    assert_eq!(shown(&mut app), [1, 2, 3, 4, 5]);
    app.advance(6 * SECOND);
    app.settle();
    assert_eq!(shown(&mut app), [5, 1, 2, 3, 4]);
}

#[test]
fn a_press_is_on_the_row_shown_there_though_the_order_changed_before_it() {
    for shape in SHAPES {
        let mut app = Monitor::app(shape);
        app.hover(role(shape), &name(3));
        let at = app.find(role(shape), &name(3)).place().expect("it shows");
        let middle = (f64::from(at[0] + at[2] / 2), f64::from(at[1] + at[3] / 2));
        app.run(Work::Load(5, 200));
        app.press_at(middle);
        app.run(Work::Load(4, 300));
        app.release_at(middle);
        assert_eq!(selected(&mut app, shape), [3], "{shape:?}");
    }
}

#[test]
fn a_press_while_rows_glide_is_on_the_row_drawn_there() {
    let mut app = Monitor::app(Shape::List).frames();
    app.hover(Role::ListItem, &name(3));
    app.run(Work::Load(5, 200));
    app.hover(Role::Button, "Elsewhere");
    app.advance(Duration::from_millis(32));
    let tree = app.tree();
    let first = tree
        .order()
        .into_iter()
        .filter_map(|id| tree.node(id))
        .find(|node| node.name == name(1))
        .and_then(|node| node.at)
        .expect("Program 1 shows");
    app.press_at((f64::from(first[0] + first[2] / 2), f64::from(first[1] + first[3] / 2)));
    app.settle();
    assert_eq!(selected(&mut app, Shape::List), [1]);
}

#[test]
fn the_order_moves_on_as_the_pointer_leaves() {
    for shape in SHAPES {
        let mut app = Monitor::app(shape);
        app.hover(role(shape), &name(3));
        app.run(Work::Load(5, 200));
        app.hover(Role::Button, "Elsewhere");
        app.settle();
        assert_eq!(shown(&mut app), [5, 1, 2, 3, 4], "{shape:?}");
    }
}

#[test]
fn a_row_whose_item_ended_stays_faint_and_takes_nothing() {
    for shape in SHAPES {
        let mut app = Monitor::app(shape);
        app.click(role(shape), &name(3));
        app.run(Work::Ended(3));
        assert_eq!(shown(&mut app), [1, 2, 3, 4, 5], "{shape:?}");
        assert!(selected(&mut app, shape).is_empty(), "{shape:?}: it is not selected any more");
        let ended = app.find(role(shape), &name(3));
        assert!(!ended.is_enabled(), "{shape:?}");
        assert_eq!(ended.description(), "No longer there", "{shape:?}");
        app.double_click(role(shape), &name(3));
        app.press("Enter");
        assert!(selected(&mut app, shape).is_empty(), "{shape:?}");
        assert!(OPENED.take().is_empty(), "{shape:?}: it opened");
        app.hover(Role::Button, "Elsewhere");
        app.advance(6 * SECOND);
        app.settle();
        assert_eq!(shown(&mut app), [1, 2, 4, 5], "{shape:?}");
    }
}

#[test]
fn a_button_in_the_row_of_an_item_that_ended_sends_nothing() {
    let mut app = Monitor::app(Shape::List);
    let at = app.find(Role::ListItem, &name(1)).place().expect("it shows");
    // The button starts the row.
    let middle = (f64::from(at[0]) + 12.0, f64::from(at[1] + at[3] / 2));
    app.press_at(middle);
    app.release_at(middle);
    assert_eq!(TOLD_TO_END.take(), [1]);
    app.run(Work::Ended(1));
    app.press_at(middle);
    app.release_at(middle);
    assert!(TOLD_TO_END.take().is_empty());
}

#[test]
fn an_item_that_came_waits_until_the_person_is_done() {
    for shape in SHAPES {
        let mut app = Monitor::app(shape);
        app.hover(role(shape), &name(3));
        app.run(Work::Came(6, 500));
        assert_eq!(shown(&mut app), [1, 2, 3, 4, 5], "{shape:?}");
        app.hover(Role::Button, "Elsewhere");
        app.settle();
        assert_eq!(shown(&mut app), [6, 1, 2, 3, 4, 5], "{shape:?}");
    }
}

#[test]
fn an_item_that_comes_back_is_as_it_was() {
    let mut app = Monitor::app(Shape::List);
    app.hover(Role::ListItem, &name(3));
    app.run(Work::Ended(2));
    app.run(Work::Came(2, 7));
    assert_eq!(shown(&mut app), [1, 2, 3, 4, 5]);
    assert!(app.find(Role::ListItem, &name(2)).is_enabled());
    assert_eq!(load_shown(&mut app, Shape::List, 2), 7);
}

#[test]
fn a_key_that_moved_the_chosen_row_holds_the_rows_for_a_while() {
    for shape in SHAPES {
        let mut app = Monitor::app(shape);
        chosen_by_key(&mut app, shape);
        app.run(Work::Load(5, 200));
        assert_eq!(shown(&mut app), [1, 2, 3, 4, 5], "{shape:?}");
        app.advance(6 * SECOND);
        app.settle();
        assert_eq!(shown(&mut app), [5, 1, 2, 3, 4], "{shape:?}");
    }
}

#[test]
fn a_press_or_a_key_elsewhere_ends_it() {
    let mut app = Monitor::app(Shape::List);
    chosen_by_key(&mut app, Shape::List);
    app.run(Work::Load(5, 200));
    assert_eq!(shown(&mut app), [1, 2, 3, 4, 5]);
    app.click(Role::Button, "Elsewhere");
    app.settle();
    assert_eq!(shown(&mut app), [5, 1, 2, 3, 4]);
}

#[test]
fn the_menu_of_a_row_holds_the_rows_until_it_closes() {
    let mut app = Monitor::app(Shape::List);
    app.right_click(Role::ListItem, &name(3));
    app.run(Work::Load(5, 200));
    app.advance(10 * SECOND);
    assert_eq!(shown(&mut app), [1, 2, 3, 4, 5]);
    assert_eq!(selected(&mut app, Shape::List), [3], "the menu acts on the row it opened for");
    app.press("Escape");
    app.advance(6 * SECOND);
    app.settle();
    assert_eq!(shown(&mut app), [5, 1, 2, 3, 4]);
}

#[test]
fn an_order_the_person_asks_for_by_a_header_shows_at_once() {
    let mut app = Monitor::app(Shape::Table);
    chosen_by_key(&mut app, Shape::Table);
    app.run(Work::Load(5, 200));
    assert_eq!(shown(&mut app), [1, 2, 3, 4, 5]);
    app.run(Work::SortBy(Sorts::by(By::Name).descending()));
    app.settle();
    assert_eq!(shown(&mut app), [5, 4, 3, 2, 1]);
}

#[test]
fn a_list_of_other_items_shows_them_at_once() {
    let mut app = Monitor::app(Shape::List);
    app.hover(Role::ListItem, &name(3));
    app.run(Work::Came(9, 1));
    for id in 1..=5 {
        app.run(Work::Ended(id));
    }
    app.settle();
    assert_eq!(shown(&mut app), [9], "none of the items there were is left");
}

#[test]
fn a_second_of_a_monitor_describes_the_rows_in_view_alone() {
    for shape in SHAPES {
        let mut app = Monitor::app_of(shape, 300);
        app.hover(role(shape), &name(3));
        DESCRIBED.set(0);
        app.run(Work::Turn);
        let seen = shown(&mut app);
        assert!(seen.iter().copied().eq(1..=seen.len() as u32), "{shape:?}: {seen:?}");
        let described = DESCRIBED.get();
        assert!(described <= 2 * seen.len(), "{shape:?}: {described} for {}", seen.len());
    }
}

#[test]
fn a_table_that_holds_still_with_a_row_that_ended() {
    let mut app = Monitor::app(Shape::Table);
    app.resize(320, 220);
    app.hover(Role::Row, &name(3));
    app.run(Work::Load(5, 200));
    app.run(Work::Ended(2));
    let light = Variants::one(Scheme::Light, 100, Direction::RightToLeft);
    let contrast = Variants::one(Scheme::HighContrast, 200, Direction::LeftToRight);
    app.snapshot("steady-table");
    app.snapshot_in("steady-table", light | contrast);
}
