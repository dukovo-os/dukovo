// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game's board of 40 by 24 tiles in one canvas, each tile a node of the
//! screen reader's: a press that opens one tile costs what one costs.

use accesskit::TreeUpdate;

use super::{CanvasNode, canvas};
use crate::access::{Role, State};
use crate::element::{Element, IntoElement as _};
use crate::i18n::pieces::without_isolates;
use crate::layout::{Point, Rect, Size};
use crate::window_tree::WindowTree;
use crate::window_tree::env::Env;
use crate::{Attributes, Commands, Text, col};

const COLUMNS: usize = 40;
const ROWS: usize = 24;
const TILE: f64 = 16.0;

/// Opens the tile of its number.
#[derive(Clone, Debug, PartialEq)]
struct Open(usize);

impl Commands for Open {
    fn id(&self) -> &'static str {
        "board.open"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }
}

/// A tile as the reader has it: "Row 4, column 7, closed".
fn tile(at: usize, open: bool) -> CanvasNode<Open> {
    let (row, column) = (at / COLUMNS, at % COLUMNS);
    let corner = Point::new(column as f64 * TILE, row as f64 * TILE);
    let source = "test-tile = Row { $row }, column { $column }, { $open ->\n    [0] closed\n   *[other] open\n}\n";
    let name = Text::message_in("test-tile", source)
        .arg("row", row + 1)
        .arg("column", column + 1)
        .arg("open", u32::from(open));
    CanvasNode::new(Rect::new(corner, Size::new(TILE, TILE)), Role::Button)
        .name(name)
        .states(open.then_some(State::Selected))
        .command(Open(at))
}

/// A board of `tiles`, those of `open` open.
fn board(tiles: usize, open: &[usize]) -> Element<Open> {
    let tiles = (0..tiles).map(|at| tile(at, open.contains(&at)));
    col![canvas(|_, _| {}).accessible(tiles)]
}

fn shown(window: &mut WindowTree, view: &Element<Open>) -> Option<TreeUpdate> {
    window.show(&view.node);
    window.layout(Size::new(COLUMNS as f64 * TILE, ROWS as f64 * TILE));
    window.access("Board")
}

/// What the reader is sent of `update`: each node's number and name.
fn names(update: Option<TreeUpdate>) -> Vec<(u64, String)> {
    let nodes = update.map_or_else(Vec::new, |update| update.nodes);
    let name = |node: &accesskit::Node| without_isolates(node.label().unwrap_or_default());
    nodes.iter().map(|(id, node)| (id.0, name(node))).collect()
}

#[test]
fn a_press_that_opens_one_of_960_tiles_costs_what_it_does_on_a_board_of_one() {
    let mut window = WindowTree::new(Env::for_tests());
    let mut costs = Vec::new();
    for tiles in [1, COLUMNS * ROWS] {
        let first = shown(&mut window, &board(tiles, &[])).expect("a first update");
        assert!(first.nodes.len() >= tiles, "{} nodes", first.nodes.len());
        window.restart_access();
        let all = names(shown(&mut window, &board(tiles, &[])));
        let last = tiles - 1;
        let sent = names(shown(&mut window, &board(tiles, &[last])));
        costs.push(window.access_made());
        let (row, column) = (last / COLUMNS + 1, last % COLUMNS + 1);
        let closed = format!("Row {row}, column {column}, closed");
        let (number, _) = all.iter().find(|(_, name)| *name == closed).expect("the last tile");
        assert_eq!(sent, [(*number, format!("Row {row}, column {column}, open"))]);
    }
    assert_eq!(costs, [2, 2], "the canvas's node and the tile's");
}

#[test]
fn a_board_shown_again_as_it_was_sends_nothing_and_makes_no_tile() {
    let mut window = WindowTree::new(Env::for_tests());
    let view = board(COLUMNS * ROWS, &[7]);
    shown(&mut window, &view);
    for view in [&view, &board(COLUMNS * ROWS, &[7])] {
        assert_eq!(shown(&mut window, view), None);
        assert_eq!(window.access_made(), 1, "the canvas's node");
    }
}

#[test]
fn a_tile_in_a_row_is_made_with_its_row_and_sent_alone() {
    let rows = |open: Option<usize>| -> Element<Open> {
        let row = |row: usize| {
            let place = Rect::new(Point::new(0.0, row as f64 * TILE), Size::new(640.0, TILE));
            let tiles = row * COLUMNS..(row + 1) * COLUMNS;
            CanvasNode::new(place, Role::Row).children(tiles.map(|at| tile(at, Some(at) == open)))
        };
        col![canvas(|_, _| {}).accessible((0..ROWS).map(row))]
    };
    let mut window = WindowTree::new(Env::for_tests());
    shown(&mut window, &rows(None));
    let sent = names(shown(&mut window, &rows(Some(41))));
    assert_eq!(sent.iter().map(|(_, name)| &**name).collect::<Vec<_>>(), ["Row 2, column 2, open"]);
    assert_eq!(window.access_made(), 3, "the canvas's, the row's and the tile's");
}

#[test]
fn tiles_that_moved_or_are_read_in_other_words_are_made_again() {
    let mut window = WindowTree::new(Env::for_tests());
    let moved = |down: f64| board(60, &[]).padding(down);
    shown(&mut window, &moved(0.0));
    let sent = shown(&mut window, &moved(10.0)).expect("the tiles moved");
    let top = |node: &accesskit::Node| node.bounds().map(|bounds| bounds.y0);
    assert_eq!(top(&sent.nodes[1].1), Some(10.0));
    assert_eq!(window.access_made(), 61);
    window.set_env(Env::for_tests());
    assert_eq!(shown(&mut window, &moved(10.0)), None, "the new language has the same words");
    assert_eq!(window.access_made(), 61, "which only making them shows");
}

#[test]
fn a_reader_that_begins_to_listen_gets_every_tile() {
    let mut window = WindowTree::new(Env::for_tests());
    let view = board(60, &[]);
    shown(&mut window, &view);
    window.restart_access();
    let whole = shown(&mut window, &view).expect("the whole tree");
    assert_eq!(whole.nodes.len(), 62, "the window's node, the canvas's and the tiles'");
}
