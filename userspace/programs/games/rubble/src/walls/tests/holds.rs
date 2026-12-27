// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What holds, and what a ball can reach.

use super::*;

/// The kinds of fault of a wall, with how many bricks each is about.
fn found(rows: &[&str]) -> Vec<(FaultKind, usize)> {
    faults(&wall(rows)).iter().map(|fault| (fault.kind, fault.bricks.len())).collect()
}

/// What `joined_to` gives, found cell by cell.
fn joined_slowly(cells: Cells, from: Cells) -> Cells {
    let mut joined = cells.and(from);
    loop {
        let more: Vec<Cell> = cells
            .without(joined)
            .iter()
            .filter(|cell| {
                joined.iter().any(|other| {
                    cell.column.abs_diff(other.column) + cell.row.abs_diff(other.row) == 1
                })
            })
            .collect();
        if more.is_empty() {
            return joined;
        }
        joined = joined.or(more.into_iter().collect());
    }
}

#[test]
fn what_is_joined_is_found_in_any_wall() {
    let mut random = Random::from_seed(11);
    let mut any = |share: u32| -> Cells {
        (0..CELLS).map(Cell::at).filter(|_| random.below(16) < share).collect()
    };
    for number in 0..if cfg!(debug_assertions) { 60 } else { 2000 } {
        let (cells, from) = (any(6 + number % 7), any(1));
        assert_eq!(cells.joined_to(from), joined_slowly(cells, from));
    }
    // The longest way there is: a snake through the whole wall.
    let snake: Cells = (0..CELLS)
        .map(Cell::at)
        .filter(|cell| cell.row % 2 == 0 || cell.column == if cell.row % 4 == 1 { 15 } else { 0 })
        .collect();
    assert_eq!(snake.joined_to([at(0, 0)].into_iter().collect()), snake);
}

#[test]
fn a_brick_holds_by_the_top_a_side_or_iron_and_by_what_it_touches() {
    let holds = |rows: &[&str], cell: Cell| {
        let wall = wall(rows);
        let iron = wall.cells(|material| material == Material::Iron);
        held(wall.cells(|_| true), iron).contains(cell)
    };
    let hanging = [".....c..........", ".....c..........", ".....ccc........"];
    assert!(holds(&hanging, at(7, 2)));
    assert!(holds(&["................", "ccc............."], at(2, 1)));
    assert!(holds(&["................", ".............sss"], at(13, 1)));
    assert!(holds(&["................", "......i.........", "......cc........"], at(7, 2)));
    assert!(!holds(&[".....c..........", "......c........."], at(6, 1)), "a corner is no hold");
    assert!(!holds(&["................", "....cccc........"], at(5, 1)));
}

#[test]
fn a_good_wall_has_no_fault() {
    assert_eq!(found(&["....cccc....tmgs", "....c..c........", "....i..i........"]), []);
}

#[test]
fn bricks_that_hold_on_to_nothing_are_loose() {
    let castle = [
        "......tttt......",
        ".....tccccT.....",
        "....tcsssscT....",
        "...tcs....sct...",
        "...ts..gg..st...",
        "...ii......ii...",
    ];
    let castle = castle.map(|row| row.replace('T', "t"));
    let wall = wall(&castle.each_ref().map(String::as_str));
    let faults = faults(&wall);
    assert_eq!(faults.len(), 1);
    assert_eq!(faults[0].kind, FaultKind::Loose);
    assert_eq!(faults[0].bricks, [at(7, 4), at(8, 4)]);
}

#[test]
fn a_wall_without_a_brick_that_breaks_is_no_game() {
    assert_eq!(found(&[]), [(FaultKind::NothingToBreak, 0)]);
    assert_eq!(found(&["....iiii........"]), [(FaultKind::NothingToBreak, 0)]);
}

#[test]
fn iron_all_round_keeps_a_ball_out() {
    let boxed = ["......iii.......", "......iti.......", "......iii......."];
    assert_eq!(found(&boxed), [(FaultKind::OutOfReach, 1)]);
    // A corner is no gap.
    let corners = ["................", ".......i........", "......iti.......", ".......i........"];
    assert_eq!(found(&corners), [(FaultKind::OutOfReach, 1)]);
    // The sides of the field shut a pocket like iron does.
    let pocket = [
        "................",
        "ii..............",
        "cci.............",
        "cci.............",
        "ii..............",
    ];
    assert_eq!(found(&pocket), [(FaultKind::OutOfReach, 4)]);
}

#[test]
fn a_door_that_breaks_lets_a_ball_in() {
    let door = |letter: char| {
        let row = "......iti.......".to_owned();
        let below = format!("......i{letter}i.......");
        found(&["......iii.......", &row, &below])
    };
    for letter in ['c', 's', 't', 'm', 'g', '.'] {
        assert_eq!(door(letter), [], "{letter}");
    }
    assert_eq!(door('i'), [(FaultKind::OutOfReach, 1)]);
}

#[test]
fn a_ball_gets_over_the_wall_and_down_behind_it() {
    // Iron from side to side under a row of clay, with a gap at the left.
    let over = [".cccccccccccccc.", ".iiiiiiiiiiiiiii"];
    assert_eq!(found(&over), []);
    // Into the pocket only by the gap over the wall.
    let behind = [".....i...i......", ".....i.c.i......", ".....iiiii......"];
    assert_eq!(found(&behind), []);
    let lid = [".....iiiii......", ".....i.c.i......", ".....iiiii......"];
    // It touches iron, so it neither falls nor is reached.
    assert_eq!(found(&lid), [(FaultKind::OutOfReach, 1)]);
}

#[test]
fn a_brick_that_is_loose_in_a_shut_pocket_falls_and_is_not_out_of_reach() {
    let floats = [
        "................",
        "....iiiii.......",
        "....i...i.......",
        "....i.c.i.......",
        "....i...i.......",
        "....iiiii.......",
    ];
    assert_eq!(found(&floats), [(FaultKind::Loose, 1)]);
    let hangs = floats.map(|row| if row == "....i.c.i......." { "....icc.i......." } else { row });
    assert_eq!(found(&hangs), [(FaultKind::OutOfReach, 2)]);
}

#[test]
fn iron_shut_off_at_the_bottom_opens_nothing_however_long_the_way() {
    let maze = [
        "iiiiiiiiiiiiiiii",
        "ic.............i",
        "iiiiiiiiiiiiii.i",
        "i..............i",
        "i.iiiiiiiiiiiiii",
        "i..............i",
        "iiiiiiiiiiiiii.i",
    ];
    assert_eq!(found(&maze), []);
    let mut shut = maze;
    shut[6] = "iiiiiiiiiiiiiiii";
    assert_eq!(found(&shut), [(FaultKind::OutOfReach, 1)]);
}
