// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules of the lanes, and a row's piece as it is pressed, walked by
//! keys, read and drawn.

#![expect(
    clippy::unused_self,
    clippy::trivially_copy_pass_by_ref,
    reason = "a view's items and rows are methods that take a reference"
)]

use dukui_platform::{PointerKind, ScrollPhase};
use dukui_render::geometry::Size;

use super::cell::Columns;
use super::lanes::EVERY;
use super::{
    BLOCK, Lanes, LanesBuilder, MOST_LANES, MOST_PARENTS, RowLanes, counted, graph_cell,
    graph_cell_of,
};
use crate::access::{Action, Role};
use crate::controls::golden::sheets;
use crate::element::{Element, IntoElement};
use crate::layout::Align;
use crate::style::Scheme;
use crate::testing::{Modifiers, TestApp, Variants};
use crate::window_tree::env::Direction;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Keys, Origin, Text, col, list, row, table,
    table_column, text,
};

/// Lanes of rows whose parents are given by number, `None` for one outside,
/// with lane 0 kept for the rows of `main`.
fn built(parents: &[&[Option<usize>]], main: &[usize]) -> Lanes {
    let mut builder = LanesBuilder::new().kept_lanes(usize::from(!main.is_empty()));
    for (row, parents) in parents.iter().enumerate() {
        if main.contains(&row) {
            builder.push_in(0, parents.iter().copied());
        } else {
            builder.push(parents.iter().copied());
        }
    }
    builder.finish()
}

fn piece(lanes: &Lanes, row: usize) -> RowLanes {
    lanes.row(row).expect("the row is known")
}

/// A branch above the main line, a merge of another, and the row both stand
/// on.
fn history() -> Lanes {
    let parents: &[&[Option<usize>]] =
        &[&[Some(3)], &[Some(2), Some(4)], &[Some(5)], &[Some(5)], &[Some(5)], &[Some(6)], &[]];
    built(parents, &[1, 2, 5, 6])
}

#[test]
fn the_main_line_keeps_lane_0_though_a_branch_is_above_it() {
    let lanes = history();
    assert_eq!(piece(&lanes, 0).lane, 1);
    for row in [1, 2, 5, 6] {
        assert_eq!((piece(&lanes, row).lane, piece(&lanes, row).color), (0, 1), "row {row}");
    }
}

#[test]
fn a_branch_keeps_its_lane_until_the_row_it_stands_on() {
    let lanes = history();
    let first = piece(&lanes, 0).outgoing[0];
    assert_eq!(first.lane, 1);
    assert!(piece(&lanes, 1).passing.contains(&first));
    assert_eq!(piece(&lanes, 3).incoming, [first]);
    assert_eq!(piece(&lanes, 3).lane, 1);
    // All three branches bend into the point of the row they stand on.
    let base: Vec<usize> = piece(&lanes, 5).incoming.iter().map(|strand| strand.lane).collect();
    assert_eq!(base, [0, 1, 2]);
    assert!(piece(&lanes, 5).passing.is_empty());
}

#[test]
fn a_freed_lane_is_used_again_from_the_left() {
    let parents: &[&[Option<usize>]] = &[&[Some(4)], &[Some(2)], &[], &[Some(4)], &[]];
    let lanes = built(parents, &[]);
    assert_eq!(piece(&lanes, 1).lane, 1);
    assert_eq!(piece(&lanes, 3).lane, 1, "the lane the root left");
    assert_eq!(lanes.widest(), 2);
}

#[test]
fn a_second_parent_that_a_line_goes_to_is_joined_to_it() {
    let parents: &[&[Option<usize>]] = &[&[Some(3)], &[Some(2), Some(3)], &[Some(3)], &[]];
    let lanes = built(parents, &[]);
    let merge = piece(&lanes, 1);
    assert_eq!(merge.outgoing[1], piece(&lanes, 0).outgoing[0]);
    assert_eq!(lanes.widest(), 2);
    assert_eq!(lanes.words(1).expect("known").merge, 2);
    assert_eq!(lanes.words(3).expect("known").parting, 2);
}

#[test]
fn parents_that_point_up_to_themselves_twice_or_past_the_end_do_no_harm() {
    let parents: &[&[Option<usize>]] =
        &[&[Some(1)], &[Some(0), Some(1)], &[Some(3), Some(3)], &[Some(900), None]];
    let lanes = built(parents, &[]);
    assert!(piece(&lanes, 1).cut);
    assert!(piece(&lanes, 1).outgoing.is_empty());
    assert_eq!(piece(&lanes, 2).parents, 1);
    assert_eq!(piece(&lanes, 2).outgoing.len(), 1);
    assert!(piece(&lanes, 3).cut);
    assert!(lanes.row(4).is_none());
    assert!(lanes.words(4).is_none());
    assert!(LanesBuilder::new().finish().row(0).is_none());
}

#[test]
fn a_parent_outside_is_counted_though_another_is_outside_too() {
    let lanes = built(&[&[None, None], &[Some(2), None, Some(2)], &[]], &[]);
    let words = |row: usize| lanes.words(row).expect("known");
    assert_eq!((words(0).merge, words(0).cut, words(0).start), (2, true, false));
    assert_eq!((words(1).merge, words(1).cut), (2, true));
    assert_eq!(piece(&lanes, 1).outgoing.len(), 1);
}

#[test]
fn a_row_of_seventy_thousand_parents_tells_them_all_and_draws_the_first() {
    let count = 70_000;
    let mut builder = LanesBuilder::new();
    builder.push((1..=count).map(Some));
    builder.push([Some(300)]);
    (2..=count).for_each(|_| builder.push([]));
    let lanes = builder.finish();
    let wide = piece(&lanes, 0);
    assert_eq!((wide.parents, wide.cut, wide.outgoing.len()), (count, true, MOST_PARENTS));
    assert_eq!(lanes.widest(), MOST_PARENTS);
    let next = piece(&lanes, 1);
    assert_eq!((next.parents, next.cut), (1, false));
    assert!(piece(&lanes, MOST_PARENTS).passing.len() == 1, "the line to row 300");
    assert!(piece(&lanes, count).incoming.is_empty());
}

#[test]
fn a_line_past_the_last_lane_is_cut_and_the_rest_go_on() {
    let mut builder = LanesBuilder::new();
    // Five rows whose lines all go far down ask for more lanes than there are.
    for row in 0..5 {
        builder.push((0..MOST_PARENTS).map(|nth| Some(10_000 + row * MOST_PARENTS + nth)));
    }
    builder.push([Some(6)]);
    builder.push([]);
    let lanes = builder.finish();
    assert_eq!(lanes.widest(), MOST_LANES);
    assert!(!piece(&lanes, 3).cut);
    assert_eq!(piece(&lanes, 3).outgoing.len(), MOST_PARENTS);
    for row in 4..6 {
        assert!(piece(&lanes, row).cut, "row {row}");
        assert_eq!(piece(&lanes, row).lane, MOST_LANES - 1, "row {row}");
        assert!(piece(&lanes, row).outgoing.is_empty(), "row {row}");
    }
}

#[test]
fn a_row_has_the_lane_it_asks_for_only_where_that_is_kept() {
    let mut builder = LanesBuilder::new().kept_lanes(usize::MAX);
    builder.push_in(7, [Some(4)]);
    builder.push_in(8, [Some(4)]);
    builder.push_in(usize::MAX, [Some(4)]);
    // Another row's line is in lane 7.
    builder.push_in(7, [Some(4)]);
    builder.push([]);
    let lanes = builder.finish();
    let places: Vec<usize> = (0..4).map(|row| piece(&lanes, row).lane).collect();
    assert_eq!(places, [7, 8, 9, 10]);
    assert_eq!(lanes.widest(), 11);
    let mut builder = LanesBuilder::new();
    builder.push_in(900, [None]);
    assert_eq!(builder.finish().widest(), 1);
}

/// A number from a number, the same in every run.
fn scramble(seed: &mut u64, below: usize) -> usize {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
    ((*seed >> 33) as usize) % below
}

#[test]
fn every_line_goes_on_in_its_lane_and_color_and_ends_at_its_parent() {
    let count = 20_000;
    let mut seed = 7;
    let parents: Vec<Vec<usize>> = (0..count)
        .map(|row| {
            let many = match scramble(&mut seed, 20) {
                0 => 8,
                1..=3 => 2,
                _ => 1,
            };
            let mut all: Vec<usize> = Vec::new();
            for _ in 0..many {
                let parent = row + 1 + scramble(&mut seed, if many == 8 { 200 } else { 30 });
                if !all.contains(&parent) {
                    all.push(parent);
                }
            }
            all
        })
        .collect();
    let mut builder = LanesBuilder::new().kept_lanes(1);
    let mut early = None;
    for (row, parents) in parents.iter().enumerate() {
        let parents = parents.iter().map(|&parent| Some(parent));
        if row % 7 == 0 {
            builder.push_in(0, parents);
        } else {
            builder.push(parents);
        }
        if row == BLOCK + 10 {
            early = Some(builder.lanes());
        }
    }
    let lanes = builder.finish();
    let pieces: Vec<RowLanes> = (0..count).map(|row| piece(&lanes, row)).collect();
    for row in 0..count - 1 {
        let (above, below) = (&pieces[row], &pieces[row + 1]);
        let mut out: Vec<_> = above.passing.iter().chain(&above.outgoing).collect();
        out.sort_by_key(|strand| strand.lane);
        out.dedup();
        let mut into: Vec<_> = below.passing.iter().chain(&below.incoming).collect();
        into.sort_by_key(|strand| strand.lane);
        assert_eq!(out, into, "between the rows {row} and {}", row + 1);
        assert!(out.windows(2).all(|pair| pair[0].lane < pair[1].lane), "two lines in one lane");
    }
    for (row, parents) in parents.iter().enumerate() {
        assert_eq!(pieces[row].outgoing.len(), parents.len(), "row {row}");
        for (strand, &parent) in pieces[row].outgoing.iter().zip(parents) {
            let end = (row + 1..count).find(|&at| pieces[at].incoming.contains(strand));
            assert_eq!(end, (parent < count).then_some(parent), "row {row} to {parent}");
        }
    }
    // Rows asked out of order, and those a builder had half way.
    let fresh = lanes.clone();
    for row in [19_999, 0, BLOCK, BLOCK - 1, 9_000, 8_999, 9_100] {
        assert_eq!(piece(&fresh, row), pieces[row], "row {row}");
    }
    let early = early.expect("taken on the way");
    assert_eq!(early.len(), BLOCK + 11);
    assert_eq!(piece(&early, BLOCK + 10), pieces[BLOCK + 10]);
    assert!(early.row(BLOCK + 11).is_none());
}

#[test]
fn lanes_that_are_always_shown_take_the_last_places() {
    let columns = Columns::of(70, 12, &[40, 3]);
    assert_eq!((columns.column(3), columns.column(40)), (Some(3), Some(11)));
    assert_eq!((columns.column(10), columns.column(11)), (Some(10), None));
    // A lane that would give its place away is drawn too.
    let columns = Columns::of(70, 12, &[11, 40]);
    assert_eq!((columns.column(11), columns.column(40)), (Some(10), Some(11)));
    let all = Columns::of(4, 12, &[40]);
    assert_eq!((all.column(3), all.column(4)), (Some(3), None));
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Open,
    Expand(Keys<u32>),
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        match self {
            Command::Open => "graph.open",
            Command::Expand(_) => "graph.expand",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// Rows of a history whose second one opens, in a column, or in a list.
struct History {
    lanes: Lanes,
    rows: Vec<usize>,
    open: bool,
    /// Whether the square's command runs once and then cannot.
    once: bool,
    shown: Shape,
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Column,
    List,
    Table,
}

impl History {
    fn new(lanes: Lanes) -> History {
        let rows = (0..lanes.len()).collect();
        History { rows, lanes, open: false, once: false, shown: Shape::Column }
    }

    fn rows(&self) -> &[usize] {
        &self.rows
    }

    fn graph(&self, &number: &usize) -> Element<Command> {
        let cell = graph_cell(&self.lanes, number);
        let cell = if number == 1 { cell.fold(self.open, Command::Open) } else { cell };
        cell.into_element()
    }

    fn name(&self, number: &usize) -> Element<Command> {
        text(format!("Row {number}")).into_element()
    }

    fn row(&self, number: &usize) -> Element<Command> {
        let (cell, number) = (self.graph(number), *number);
        let name = text(format!("Row {number}"));
        // One row of two lines, which makes every row of the list as high.
        let name = if number == 4 {
            col![name, text(Text::verbatim("taller"))].into_element()
        } else {
            name.into_element()
        };
        row![cell, name].into_element()
    }
}

impl Component for History {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        if self.shown == Shape::List {
            return list(History::rows, History::row)
                .accessible_name(Text::verbatim("History"))
                .into_element();
        }
        if self.shown == Shape::Table {
            let columns = [
                table_column(Text::verbatim("What"), History::name),
                table_column(Text::verbatim("Graph"), History::graph),
            ];
            return table(History::rows, columns).accessible_name(Text::verbatim("History"));
        }
        col(self.rows.iter().map(|number| self.row(number))).into_element()
    }

    fn command_state(&self, _: &Command) -> CommandState {
        if self.once && self.open {
            CommandState::unavailable(Text::verbatim("Still reading"))
        } else {
            CommandState::available()
        }
    }

    fn run(&mut self, _: Command, _: &mut Cx<History>) {
        self.open = !self.open;
    }
}

/// One lane, so that the middle of a cell is on its square.
fn straight() -> Lanes {
    built(&[&[Some(1)], &[Some(2)], &[]], &[])
}

const MERGE: &str = "Lane 1. Nothing above leads here. Merge of 2 lines.";

#[test]
fn a_press_on_the_square_opens_and_the_reader_hears_the_row() {
    let mut app = TestApp::showing(History::new(straight()));
    app.resize(400, 300);
    let square = "Lane 1.";
    assert!(!app.find(Role::Image, square).is_expanded());
    app.click(Role::Image, square);
    assert!(app.find(Role::Image, square).is_expanded());
    app.find(Role::Image, square).perform(Action::Collapse);
    assert!(!app.find(Role::Image, square).is_expanded());
    app.expect(Role::Image, "Lane 1. Nothing above leads here.");
    app.expect(Role::Image, "Lane 1. The history begins here.");
    app.check_accessibility();
}

#[test]
fn a_press_beside_the_square_goes_to_the_row() {
    // Three lanes, so that the middle of the cell is a lane away from the
    // square in the first.
    let mut app = TestApp::showing(History::new(history()));
    app.resize(400, 400);
    app.click(Role::Image, MERGE);
    assert!(!app.find(Role::Image, MERGE).is_expanded());
}

#[test]
fn a_square_whose_command_cannot_run_says_why_and_sends_nothing() {
    let mut history = History::new(straight());
    history.once = true;
    let mut app = TestApp::showing(history);
    app.resize(400, 300);
    app.click(Role::Image, "Lane 1.");
    assert!(!app.find(Role::Image, "Lane 1.").is_enabled());
    assert_eq!(app.find(Role::Image, "Lane 1.").reason(), "Still reading");
    app.click(Role::Image, "Lane 1.");
    assert!(app.find(Role::Image, "Lane 1.").is_expanded(), "the second press sends nothing");
}

/// A list of the rows of [`history`], the second of which opens.
fn listed() -> TestApp {
    let mut app = TestApp::showing(History { shown: Shape::List, ..History::new(history()) });
    app.resize(400, 400);
    app
}

#[test]
fn a_row_of_a_list_says_what_its_piece_shows_and_whether_it_is_open() {
    let mut app = listed();
    let row = app.find(Role::ListItem, "Row 1");
    assert_eq!(row.description(), MERGE);
    assert!(!row.is_expanded());
    let plain = app.find(Role::ListItem, "Row 2");
    assert_eq!(plain.description(), "Lane 1.");
    app.find(Role::ListItem, "Row 1").perform(Action::Expand);
    assert!(app.find(Role::ListItem, "Row 1").is_expanded());
    app.find(Role::ListItem, "Row 1").perform(Action::Collapse);
    assert!(!app.find(Role::ListItem, "Row 1").is_expanded());
    app.check_accessibility();
}

#[test]
fn a_row_of_a_table_opens_and_closes_by_the_square_in_its_cell() {
    let mut app = TestApp::showing(History { shown: Shape::Table, ..History::new(history()) });
    app.resize(400, 400);
    // The row of the columns' names is the first.
    let is_open = |app: &mut TestApp| app.find_nth(Role::Row, "", 2).is_expanded();
    app.find_nth(Role::Row, "", 2).perform(Action::Expand);
    assert!(is_open(&mut app));
    app.expect(Role::Cell, MERGE);
    app.click(Role::RowHeader, "Row 1");
    app.press("Left");
    assert!(!is_open(&mut app));
    app.press("Right");
    assert!(is_open(&mut app));
}

#[test]
fn right_and_left_open_and_close_the_keyboards_row_of_a_list() {
    for (direction, open, close) in
        [(Direction::LeftToRight, "Right", "Left"), (Direction::RightToLeft, "Left", "Right")]
    {
        let mut app = listed();
        app.set_direction(direction);
        let is_open = |app: &mut TestApp| app.find(Role::ListItem, "Row 1").is_expanded();
        app.click(Role::ListItem, "Row 0");
        app.press(open);
        assert!(!is_open(&mut app), "{direction:?}: the keyboard is on the row above");
        app.press("Down");
        app.press(close);
        assert!(!is_open(&mut app), "{direction:?}: it is closed already");
        app.press(open);
        assert!(is_open(&mut app), "{direction:?}");
        app.press(open);
        assert!(is_open(&mut app), "{direction:?}: it is open already");
        app.press(close);
        assert!(!is_open(&mut app), "{direction:?}");
    }
}

#[test]
fn a_row_whose_square_cannot_be_used_says_why_and_stays_as_it_is() {
    let history = History { shown: Shape::List, once: true, ..History::new(history()) };
    let mut app = TestApp::showing(history);
    app.resize(400, 400);
    app.find(Role::ListItem, "Row 1").perform(Action::Expand);
    let row = app.find(Role::ListItem, "Row 1");
    assert!(row.is_expanded() && row.is_enabled());
    assert_eq!(row.description(), format!("{MERGE}, Still reading"));
    app.click(Role::ListItem, "Row 1");
    app.press("Left");
    assert!(app.find(Role::ListItem, "Row 1").is_expanded());
}

#[test]
fn the_lines_of_a_list_go_from_one_row_into_the_next() {
    let mut listed = History::new(history());
    listed.shown = Shape::List;
    let mut app = TestApp::showing(listed);
    app.resize(200, 330);
    app.click(Role::ListItem, "Row 2");
    let schemes = Variants::one(Scheme::Dark, 100, Direction::LeftToRight).union(Variants::one(
        Scheme::HighContrast,
        100,
        Direction::LeftToRight,
    ));
    app.snapshot_in("graph_cell_list", schemes);
}

/// Rows whose pieces the app has worked out itself, the second not yet.
struct Pieces(Lanes);

impl Component for Pieces {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        let row = |number: usize| {
            let piece = self.0.row(number).filter(|_| number != 1);
            let words = text(format!("Row {number}"));
            row![graph_cell_of(piece, self.0.widest()), words]
        };
        col![row(0), row(1), row(2)].into_element()
    }

    fn run(&mut self, _: Command, _: &mut Cx<Pieces>) {}
}

#[test]
fn pieces_from_elsewhere_take_the_room_of_the_widest() {
    let mut app = TestApp::showing(Pieces(history()));
    let places = [0, 1, 2].map(|number| {
        let id = app.find(Role::Label, &format!("Row {number}")).id();
        app.tree().node(id).and_then(|node| node.at).expect("the words have a place")[0]
    });
    let least = i32::try_from(history().widest()).unwrap() * 15;
    assert!(places[0] >= least && places == [places[0]; 3], "{places:?}");
}

/// A tree table with a graph column: a merge that holds two rows.
struct Merges {
    lanes: Lanes,
    open: Keys<u32>,
}

impl Merges {
    fn roots(&self) -> &[u32] {
        &[0, 3]
    }

    fn children(&self, key: &u32) -> &[u32] {
        if *key == 0 { &[1, 2] } else { &[] }
    }

    fn graph(&self, &key: &u32) -> Element<Command> {
        let cell = graph_cell(&self.lanes, key as usize);
        if key != 0 {
            return cell.into_element();
        }
        let open = self.open.contains(&0);
        let mut turned: Keys<u32> = Keys::default();
        if !open {
            turned = Keys::from_iter([0]);
        }
        cell.fold(open, Command::Expand(turned)).into_element()
    }

    fn name(&self, key: &u32) -> Element<Command> {
        text(format!("Row {key}")).into_element()
    }
}

impl Component for Merges {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        table(
            Merges::roots,
            [
                table_column(Text::verbatim("What"), Merges::name),
                table_column(Text::verbatim("Graph"), Merges::graph),
            ],
        )
        .children(Merges::children)
        .expanded(&self.open, Command::Expand)
        .accessible_name(Text::verbatim("Merges"))
    }

    fn run(&mut self, command: Command, _: &mut Cx<Merges>) {
        if let Command::Expand(open) = command {
            self.open = open;
        }
    }
}

#[test]
fn right_and_left_open_and_close_a_merge_of_a_tree_table() {
    let parents: &[&[Option<usize>]] = &[&[Some(3)], &[Some(2)], &[Some(3)], &[]];
    let merges = Merges { lanes: built(parents, &[]), open: Keys::default() };
    let mut app = TestApp::showing(merges);
    app.resize(400, 300);
    app.click(Role::RowHeader, "Row 0");
    app.expect_none(Role::RowHeader, "Row 1");
    app.press("Right");
    app.expect(Role::RowHeader, "Row 1");
    // The cell of the graph says where the row stands, and the row itself
    // that it is open.
    app.expect(Role::Cell, "Lane 1. Nothing above leads here.");
    app.press("Left");
    app.expect_none(Role::RowHeader, "Row 1");
}

/// Ten rows of every kind of point, in a column, the last of them taller.
fn made_up(direction_lanes: usize) -> Element<Command> {
    let lanes = history();
    let rows = (0..lanes.len()).map(|number| {
        let cell = graph_cell(&lanes, number).most(direction_lanes);
        let cell = match number {
            0 => cell.pending(),
            1 => cell.current(),
            2 => cell.fold(true, Command::Open),
            3 => cell.fold(false, Command::Open),
            _ => cell,
        };
        let words = if number == 4 {
            col![text(Text::verbatim("A row of two lines")), text(Text::verbatim("taller"))]
                .into_element()
        } else {
            text(Text::verbatim("A row")).into_element()
        };
        row![cell, words].spacing(6.0).align(Align::Stretch).into_element()
    });
    col(rows).spacing(0.0).padding(6.0).into_element()
}

/// The rows of `lanes` where one lane has room, with a square in the third.
fn narrow(lanes: &Lanes, lit: Option<u32>) -> Element<Command> {
    let rows = (0..lanes.len()).map(|number| {
        let cell = graph_cell(lanes, number).most(1).lit(lit);
        let cell = match number {
            1 => cell.current(),
            2 => cell.fold(false, Command::Open),
            _ => cell,
        };
        let words = text(Text::verbatim("A row")).single_line();
        row![cell, words].spacing(6.0).align(Align::Stretch).into_element()
    });
    col(rows).spacing(0.0).padding(6.0).into_element()
}

/// A main line beside which sixty others run, the fourth row on one of them.
fn many() -> Lanes {
    let mut builder = LanesBuilder::new().kept_lanes(1);
    builder.push_in(0, std::iter::once(Some(1)).chain((0..60).map(|nth| Some(100 + nth))));
    builder.push_in(0, [Some(2)]);
    builder.push_in(0, [Some(4), Some(3)]);
    builder.push([Some(5)]);
    builder.push_in(0, [Some(5)]);
    builder.push_in(0, []);
    builder.finish()
}

#[test]
fn graph_cells_in_their_variants() {
    let lit = piece(&history(), 0).line;
    let view: Element<Command> = row![
        made_up(12),
        narrow(&history(), None),
        narrow(&history(), Some(lit)),
        narrow(&many(), None)
    ]
    .spacing(4.0)
    .into_element();
    sheets("graph_cell", Size::new(560.0, 250.0), &view);
}

/// How many rows a list may ask for beyond those it has to show, as it
/// describes some before and after them.
const AROUND: usize = 64;

#[test]
fn a_list_works_out_and_paints_only_the_rows_it_brings() {
    let count = 40_000;
    let mut builder = LanesBuilder::new();
    (1..=count).for_each(|next| builder.push([Some(next)]));
    let mut app =
        TestApp::showing(History { shown: Shape::List, ..History::new(builder.finish()) });
    app.resize(400, 400);
    let drawn = |app: &mut TestApp| {
        app.settle();
        drop(app.scroll_layers());
        counted::take()
    };
    let scroll = |app: &mut TestApp, by: f64| {
        let phase = ScrollPhase::Update;
        let kind = PointerKind::Scroll { x: 0.0, y: by, precise: true, phase };
        app.pointer(kind, (200.0, 200.0), Modifiers::NONE);
        drawn(app)
    };
    // The keyboard stays on the first row, in another block than those shown.
    app.click(Role::ListItem, "Row 0");
    let mut top = |name: &str| app.find(Role::ListItem, name).place().expect("it shows")[1];
    let height = f64::from(top("Row 1") - top("Row 0"));
    // The last row of a block is in the middle of the view.
    scroll(&mut app, (3 * BLOCK) as f64 * height - 200.0);
    let mut brought = 0;
    for by in [height; 12].into_iter().chain([-height; 12]) {
        let counts = scroll(&mut app, by);
        assert_eq!((counts.painted, counts.laid_out), (counts.asked, counts.asked), "by {by}");
        assert!(counts.worked_out <= 2 * EVERY, "by {by}: {counts:?}");
        brought += counts.painted;
    }
    // Those that come back are brought again, and the list brings some ahead.
    assert!((24..=56).contains(&brought), "24 rows further brought {brought}");
    // The view is built again, and nothing in it is another.
    for _ in 0..2 {
        app.send_as(Command::Open, Origin::App);
        let counts = drawn(&mut app);
        assert_eq!((counts.painted, counts.laid_out), (0, 0));
        assert!((8..=13 + AROUND).contains(&counts.asked), "{counts:?}");
        assert!(counts.worked_out <= counts.asked + 3 * EVERY, "{counts:?}");
        let (last, first) = (format!("Row {}", 3 * BLOCK - 1), format!("Row {}", 3 * BLOCK));
        assert!(app.has(Role::ListItem, &last) && app.has(Role::ListItem, &first));
    }
}

#[test]
fn the_words_of_a_row_give_way_before_its_lanes_do() {
    struct Long;
    impl Component for Long {
        type Command = Command;

        fn view(&self) -> Element<Command> {
            let lanes = history();
            let rows = (0..lanes.len()).map(|number| {
                let words = Text::from("A subject ".repeat(number * 3 + 1));
                row![graph_cell(&lanes, number), text(words).single_line()].into_element()
            });
            col(rows).into_element()
        }

        fn run(&mut self, _: Command, _: &mut Cx<Long>) {}
    }
    let mut app = TestApp::showing(Long);
    app.resize(200, 400);
    let pieces = app.names(Role::Image);
    assert_eq!(pieces.len(), history().len());
    for piece in pieces {
        let [_, _, width, _] = app.find(Role::Image, &piece).place().expect("it shows");
        assert_eq!(width, 45, "{piece}");
    }
}
