// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules of the grid.

use super::*;

const AREA: Size = Size::new(1280.0, 720.0);

const ON_GRID: Rules = Rules { grid: true, arrange: false };
const OFF_GRID: Rules = Rules { grid: false, arrange: false };
const ARRANGED: Rules = Rules { grid: true, arrange: true };

fn grid() -> Grid {
    Grid::new(AREA, 48)
}

fn at(column: f64, row: f64) -> At {
    At::new(column, row)
}

fn icon(launcher: &str, column: f64, row: f64) -> Placed {
    Placed { id: launcher.into(), at: at(column, row), drifts: false }
}

#[test]
fn a_cell_at_48_is_the_drawing_s_and_grows_with_the_icon() {
    let grid = grid();
    assert_eq!(grid.rect(at(0.0, 0.0)), Rect::new(Point::new(16.0, 16.0), Size::new(76.0, 84.0)));
    assert_eq!(grid.rect(at(1.0, 2.0)).origin, Point::new(106.0, 184.0));
    let large = Grid::new(AREA, 64);
    assert_eq!(large.cell(), Size::new(92.0, 100.0));
    assert_eq!(Grid::new(AREA, 32).cell(), Size::new(76.0, 68.0));
}

#[test]
fn cells_go_down_the_first_column_and_then_the_next_and_keep_to_the_work_area() {
    let grid = grid();
    let placed = grid.place(&[None; 10], ON_GRID);
    assert_eq!(placed[..3], [at(0.0, 0.0), at(0.0, 1.0), at(0.0, 2.0)]);
    assert_eq!(placed[8], at(1.0, 0.0), "eight fit in the height");
    for cell in grid.place(&[None; 300], ON_GRID) {
        let rect = grid.rect(cell);
        assert!(rect.right() <= AREA.width && rect.bottom() <= AREA.height, "{rect:?}");
    }
}

#[test]
fn an_icon_keeps_its_own_cell_and_one_without_takes_the_first_free() {
    let placed = grid().place(&[Some(at(0.0, 0.0)), None, Some(at(0.0, 1.0)), None], ON_GRID);
    assert_eq!(placed, [at(0.0, 0.0), at(0.0, 2.0), at(0.0, 1.0), at(0.0, 3.0)]);
    let same = grid().place(&[Some(at(2.0, 2.0)), Some(at(2.0, 2.0))], ON_GRID);
    assert_eq!(same, [at(2.0, 2.0), at(0.0, 0.0)]);
}

#[test]
fn a_smaller_screen_gives_free_cells_to_those_that_do_not_fit() {
    let small = Grid::new(Size::new(300.0, 300.0), 48);
    let own = [Some(at(10.0, 1.0)), Some(at(0.0, 0.0))];
    assert_eq!(small.place(&own, ON_GRID), [at(0.0, 1.0), at(0.0, 0.0)]);
    assert_eq!(grid().place(&own, ON_GRID), [at(10.0, 1.0), at(0.0, 0.0)], "the file keeps them");
}

#[test]
fn arranged_by_itself_they_are_in_order_with_no_gaps() {
    let placed = grid().place(&[Some(at(5.0, 5.0)), None, Some(at(3.0, 0.0))], ARRANGED);
    assert_eq!(placed, [at(0.0, 0.0), at(0.0, 1.0), at(0.0, 2.0)]);
}

#[test]
fn a_drop_on_the_grid_takes_the_nearest_free_cell() {
    let placed = [icon("a", 0.0, 0.0), icon("b", 0.0, 1.0)];
    // Onto the other one, from where it comes: the next free cell.
    let change =
        dropped(&grid(), ON_GRID, &placed, &["a".into()], (&"a".into(), Vector::new(3.0, 80.0)));
    assert_eq!(change, Some(Change::Place(vec![("a".into(), at(0.0, 0.0))])));
    let change =
        dropped(&grid(), ON_GRID, &placed, &["a".into()], (&"a".into(), Vector::new(200.0, 90.0)));
    assert_eq!(change, Some(Change::Place(vec![("a".into(), at(2.0, 1.0))])));
}

#[test]
fn a_drop_off_the_grid_leaves_an_icon_where_it_was_dropped() {
    let rules = Rules { grid: false, arrange: false };
    let placed = [icon("a", 0.0, 0.0)];
    let change =
        dropped(&grid(), rules, &placed, &["a".into()], (&"a".into(), Vector::new(45.0, 21.0)));
    assert_eq!(change, Some(Change::Place(vec![("a".into(), at(0.5, 0.25))])));
    let change =
        dropped(&grid(), rules, &placed, &["a".into()], (&"a".into(), Vector::new(-500.0, 0.0)));
    assert_eq!(change, Some(Change::Place(vec![("a".into(), at(0.0, 0.0))])), "it stays on");
}

#[test]
fn a_drop_keeps_the_others_where_they_show() {
    let mut drifting = icon("b", 0.0, 1.0);
    drifting.drifts = true;
    let placed = [icon("a", 0.0, 0.0), drifting];
    let change =
        dropped(&grid(), ON_GRID, &placed, &["a".into()], (&"a".into(), Vector::new(180.0, 0.0)));
    let places = vec![("a".into(), at(2.0, 0.0)), ("b".into(), at(0.0, 1.0))];
    assert_eq!(change, Some(Change::Place(places)));
}

#[test]
fn a_drop_into_an_arranged_list_inserts() {
    let rules = Rules { grid: true, arrange: true };
    let placed = [icon("a", 0.0, 0.0), icon("b", 0.0, 1.0), icon("c", 0.0, 2.0)];
    let change =
        dropped(&grid(), rules, &placed, &["c".into()], (&"c".into(), Vector::new(0.0, -168.0)));
    let insert = Change::Insert { launchers: vec!["c".into()], before: Some("a".into()) };
    assert_eq!(change, Some(insert));
    let change =
        dropped(&grid(), rules, &placed, &["a".into()], (&"a".into(), Vector::new(0.0, 400.0)));
    assert_eq!(change, Some(Change::Insert { launchers: vec!["a".into()], before: None }));
}

#[test]
fn an_app_dropped_here_is_put_at_the_place_of_the_drop() {
    let placed = [icon("a", 0.0, 0.0)];
    let point = Point::new(234.0, 226.0);
    let add = |rules| added(&grid(), rules, &placed, "n", point);
    let cell = Change::Add { launcher: "n".into(), at: Some(at(2.0, 2.0)), before: None };
    assert_eq!(add(ON_GRID), cell);
    let on_top = added(&grid(), ON_GRID, &placed, "n", Point::new(50.0, 50.0));
    assert_eq!(on_top, Change::Add { launcher: "n".into(), at: Some(at(0.0, 1.0)), before: None });
    let arranged = add(Rules { grid: true, arrange: true });
    assert_eq!(arranged, Change::Add { launcher: "n".into(), at: None, before: None });
}

#[test]
fn lining_up_moves_each_to_its_nearest_free_cell() {
    let placed = [icon("a", 0.4, 0.2), icon("b", 0.1, 0.3)];
    let change = lined_up(&grid(), &placed);
    let places = vec![("a".into(), at(0.0, 0.0)), ("b".into(), at(0.0, 1.0))];
    assert_eq!(change, Change::Place(places));
}

#[test]
fn those_with_no_place_of_their_own_keep_the_cell_they_stand_in() {
    let mut placed = [icon("a", 0.0, 0.0), icon("b", 0.0, 1.0), icon("c", 0.0, 2.0)];
    placed[1].drifts = true;
    placed[2].drifts = true;
    assert_eq!(kept(&placed, &["a".into(), "b".into()]), [("c".into(), at(0.0, 2.0))]);
}

#[test]
fn off_the_grid_an_icon_laid_partly_over_another_keeps_both_where_they_are() {
    let own = [Some(at(2.0, 2.0)), Some(at(2.4, 2.2))];
    assert_eq!(grid().place(&own, OFF_GRID), [at(2.0, 2.0), at(2.4, 2.2)]);
    assert_eq!(grid().place(&own, ON_GRID), [at(2.0, 2.0), at(0.0, 0.0)]);
}

fn went(rules: Rules, placed: &[Placed], moved: &[&str], way: Arrow) -> Option<Vec<(Id, At)>> {
    let moved: Vec<Id> = moved.iter().map(|&id| id.into()).collect();
    let after = stepped(&grid(), rules, placed, &moved, way)?;
    Some(after.into_iter().map(|icon| (icon.id, icon.at)).collect())
}

#[test]
fn a_key_takes_icons_to_the_next_place_with_room_for_them_all() {
    let placed = [icon("a", 0.0, 0.0), icon("b", 0.0, 1.0), icon("c", 0.0, 2.0)];
    let after = went(ON_GRID, &placed, &["a"], Arrow::Down).unwrap();
    assert_eq!(after[0], ("a".into(), at(0.0, 3.0)), "past the two below it");
    let after = went(ON_GRID, &placed, &["a", "b"], Arrow::Ahead).unwrap();
    assert_eq!(after[..2], [("a".into(), at(1.0, 0.0)), ("b".into(), at(1.0, 1.0))]);
    assert_eq!(went(ON_GRID, &placed, &["a"], Arrow::Up), None, "at the edge");
    assert_eq!(went(ON_GRID, &placed, &["a"], Arrow::Back), None);
    let after = went(OFF_GRID, &placed, &["a"], Arrow::Down).unwrap();
    assert_eq!(after[0], ("a".into(), at(0.0, 1.0)), "one cell, over another");
}

#[test]
fn a_key_moves_icons_that_arrange_themselves_in_their_order() {
    let placed = [icon("a", 0.0, 0.0), icon("b", 0.0, 1.0), icon("c", 0.0, 2.0)];
    let after = stepped(&grid(), ARRANGED, &placed, &["a".into()], Arrow::Down).unwrap();
    let order: Vec<_> = after.iter().map(|icon| (icon.id.app().unwrap(), icon.at)).collect();
    assert_eq!(order, [("b", at(0.0, 0.0)), ("a", at(0.0, 1.0)), ("c", at(0.0, 2.0))]);
    let insert = Change::Insert { launchers: vec!["a".into()], before: Some("c".into()) };
    assert_eq!(step_change(ARRANGED, &after, &["a".into()]), insert);
    assert_eq!(stepped(&grid(), ARRANGED, &placed, &["a".into()], Arrow::Up), None);
}
