// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The builder's wall.

use super::*;
use crate::walls::Draft;

fn empty() -> Draft {
    Draft::new(Wall::new("My first castle", Place::Summit).expect("a name"))
}

/// The cells with a brick.
fn laid(draft: &Draft) -> Vec<Cell> {
    draft.wall().bricks().map(|(cell, _)| cell).collect()
}

#[test]
fn a_press_lays_the_chosen_material_and_another_takes_it_away() {
    let mut draft = empty();
    draft.set_material(Material::Stone);
    assert!(draft.lay(at(3, 2)));
    assert_eq!(draft.wall().brick(at(3, 2)), Some(Material::Stone));
    assert!(!draft.lay(at(3, 2)), "it is there");
    draft.set_material(Material::Glass);
    assert!(draft.lay(at(3, 2)));
    assert_eq!(draft.wall().brick(at(3, 2)), Some(Material::Glass));
    assert!(draft.take(at(3, 2)));
    assert!(!draft.take(at(3, 2)));
    assert_eq!(laid(&draft), []);
    assert!(!draft.lay(at(COLUMNS, 0)) && !draft.lay(at(0, ROWS)), "outside the wall");
}

#[test]
fn a_line_touches_edge_to_edge_and_is_undone_in_one_go() {
    let mut draft = empty();
    draft.lay(at(2, 1));
    assert!(draft.draw_to(at(7, 4)));
    assert!(draft.draw_to(at(5, 0)));
    let cells: Cells = laid(&draft).into_iter().collect();
    assert_eq!(cells.joined_to([at(2, 1)].into_iter().collect()), cells);
    assert!(cells.contains(at(7, 4)) && cells.contains(at(5, 0)));
    assert!(!draft.draw_to(at(5, 0)), "nothing more to lay");
    assert!(draft.undo());
    assert_eq!(laid(&draft), []);
    assert!(!draft.can_undo());
    assert!(!draft.draw_to(at(9, 9)), "the press is over");
}

#[test]
fn a_line_has_as_many_cells_as_it_has_steps_whichever_way_it_goes() {
    for (from, to) in [((0, 0), (15, 13)), ((15, 0), (0, 5)), ((4, 9), (4, 2)), ((9, 3), (2, 3))] {
        let (from, to) = (at(from.0, from.1), at(to.0, to.1));
        let mut draft = empty();
        draft.lay(from);
        draft.draw_to(to);
        let steps = from.column.abs_diff(to.column) + from.row.abs_diff(to.row);
        assert_eq!(laid(&draft).len(), usize::from(steps) + 1, "{from:?} {to:?}");
    }
}

#[test]
fn a_line_that_starts_on_the_same_brick_can_be_undone_all_the_same() {
    let mut draft = empty();
    draft.lay(at(0, 0));
    assert!(!draft.lay(at(0, 0)));
    assert!(draft.draw_to(at(3, 0)));
    assert!(draft.undo());
    assert_eq!(laid(&draft), [at(0, 0)]);
}

#[test]
fn mirror_builds_and_takes_away_on_both_sides() {
    let mut draft = empty();
    draft.set_mirror(true);
    draft.lay(at(2, 1));
    draft.draw_to(at(3, 1));
    assert_eq!(laid(&draft), [at(2, 1), at(3, 1), at(12, 1), at(13, 1)]);
    draft.take(at(13, 1));
    assert_eq!(laid(&draft), [at(3, 1), at(12, 1)]);
}

#[test]
fn undo_and_redo_go_through_everything() {
    let mut draft = empty();
    let mut walls = vec![draft.wall().clone()];
    let changes: [fn(&mut Draft) -> bool; 6] = [
        |draft| draft.lay(at(1, 0)),
        |draft| draft.rename("Tower"),
        |draft| draft.set_place(Place::Quarry),
        |draft| draft.lay(at(2, 0)) && draft.draw_to(at(6, 3)),
        |draft| draft.take(at(1, 0)),
        |draft| draft.rename("  Tower at sea  "),
    ];
    for change in changes {
        assert!(change(&mut draft));
        walls.push(draft.wall().clone());
    }
    for wall in walls.iter().rev().skip(1) {
        assert!(draft.undo());
        assert_eq!(draft.wall(), wall);
    }
    assert!(!draft.undo());
    for wall in walls.iter().skip(1) {
        assert!(draft.redo());
        assert_eq!(draft.wall(), wall);
    }
    assert!(!draft.redo());
    assert_eq!(draft.wall().name(), "Tower at sea");
    draft.undo();
    draft.lay(at(9, 9));
    assert!(!draft.can_redo(), "a change ends what was undone");
}

#[test]
fn a_name_of_which_nothing_can_be_shown_changes_nothing() {
    let mut draft = empty();
    assert!(!draft.rename(" \u{202e} "));
    assert_eq!(draft.wall().name(), "My first castle");
    assert!(draft.rename("My first castle"));
    assert!(!draft.set_place(Place::Summit));
    assert!(!draft.can_undo());
}

#[test]
fn the_way_back_has_an_end() {
    let mut draft = empty();
    for number in 0..1500 {
        let changed = if number % 2 == 0 { draft.lay(at(0, 0)) } else { draft.take(at(0, 0)) };
        assert!(changed);
    }
    let mut back = 0;
    while draft.undo() {
        back += 1;
    }
    assert_eq!(back, 1000);
}
