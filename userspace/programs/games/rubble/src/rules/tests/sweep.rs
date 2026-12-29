// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A ball's way through any wall, and the numbers it is made of.

use super::*;
use crate::rules::sweep::{Meeting, Met, Obstacles, first};
use crate::rules::way::FLATTEST;
use crate::walls::{Cells, FaultKind};

/// Any wall, with bricks in `share` of 16 cells and `letters` to choose from.
fn any_wall(random: &mut Random, share: u32, letters: &[Material]) -> Wall {
    let rows: String = (0..CELLS)
        .map(|index| {
            let end = if index % 16 == 15 { "\n" } else { "" };
            let brick = random.pick(letters).filter(|_| random.below(16) < share);
            format!("{}{end}", brick.map_or('.', |material| material.letter()))
        })
        .collect();
    let text = format!("rubble 1\nname: Any\nplace: Quarry\n\n{rows}");
    read(text.as_bytes()).expect("a wall")
}

/// Whether a ball at `at` is inside the brick at `cell`, as the square it
/// is.
fn is_inside(at: Point, cell: Cell) -> bool {
    let middle = middle(cell);
    (at.x - middle.x).abs() < (25 + BALL) * UNIT && (at.y - middle.y).abs() < (12 + BALL) * UNIT
}

#[test]
fn a_sine_is_right_to_nine_places() {
    for tenths in 0..=FLATTEST {
        let length = 1000 * UNIT;
        let (x, y) = Way::up(tenths).go(length);
        let angle = f64::from(tenths).to_radians() / 10.0;
        let exact = (angle.sin() * f64::from(length), -angle.cos() * f64::from(length));
        assert!((f64::from(x) - exact.0).abs() < 1.1, "{tenths}: {x} {exact:?}");
        assert!((f64::from(y) - exact.1).abs() < 1.1, "{tenths}: {y} {exact:?}");
        assert_eq!(Way::up(-tenths).go(length), (-x, y));
        assert_eq!(Way::up(tenths).off(false).go(length), (x, -y));
    }
}

#[test]
fn a_ball_is_never_inside_a_brick_at_any_speed_and_any_way() {
    let mut random = Random::from_seed(21);
    // As fast as nine balls ever are, and twenty times that.
    let lengths = [135_861, 40_000, 20 * 135_861, 7];
    let rounds = if cfg!(debug_assertions) { 200 } else { 20_000 };
    for round in 0..rounds {
        let bricks = Bricks::of(&any_wall(&mut random, 1 + round % 9, &[Material::Iron]));
        let cells: Cells = bricks.which(|_| true);
        let obstacles = Obstacles { bricks: &bricks, paddle: None, ground: true };
        let mut way = Way::up(random.below(1401) as i32 - 700);
        // Often at a whole unit, where faces and corners are.
        let fine = if round % 2 == 0 { UNIT } else { 1 };
        let mut any = |most: i32| (random.below((most * (UNIT / fine)) as u32) as i32) * fine;
        let mut at = Point { x: BALL * UNIT + any(784), y: BALL * UNIT + any(584) };
        if cells.iter().any(|cell| is_inside(at, cell)) {
            continue;
        }
        for step in 0..300 {
            let mut left = lengths[step % 4];
            for _ in 0..40 {
                let by = way.go(left);
                let Some(meeting) = first(at, by, left, obstacles) else {
                    at = Point { x: at.x + by.0, y: at.y + by.1 };
                    break;
                };
                (at, left) = (meeting.at, meeting.left);
                way = way.off(meeting.upright);
            }
            let across = BALL * UNIT..=(WIDTH - BALL) * UNIT;
            let down = BALL * UNIT..=(HEIGHT - BALL) * UNIT;
            assert!(across.contains(&at.x) && down.contains(&at.y), "{round}: {at:?}");
            if let Some(cell) = cells.iter().find(|&cell| is_inside(at, cell)) {
                panic!("round {round}, step {step}: {at:?} is inside {cell:?}");
            }
        }
    }
}

#[test]
fn a_way_and_its_mirror_meet_the_mirror_s_bricks() {
    let mut random = Random::from_seed(22);
    let mirrored = |bricks: &Bricks| {
        let cells = bricks.which(|_| true);
        let rows: String = (0..14_u8)
            .map(|row| {
                let letter =
                    |column: u8| if cells.contains(at(15 - column, row)) { 'i' } else { '.' };
                (0..16_u8).map(letter).chain(['\n']).collect::<String>()
            })
            .collect();
        let text = format!("rubble 1\nname: Any\nplace: Quarry\n\n{rows}");
        Bricks::of(&read(text.as_bytes()).expect("a wall"))
    };
    let turned = |at: Point| Point { x: WIDTH * UNIT - at.x, ..at };
    for _ in 0..2000 {
        let bricks = Bricks::of(&any_wall(&mut random, 4, &[Material::Iron]));
        let other = mirrored(&bricks);
        let from = Point {
            x: (BALL + random.below(784) as i32) * UNIT + 77,
            y: 400 * UNIT + random.below(9_000_000) as i32,
        };
        let aside = random.below(1401) as i32 - 700;
        let meets = |bricks: &Bricks, from: Point, aside: i32| {
            let obstacles = Obstacles { bricks, paddle: None, ground: false };
            let length = 700 * UNIT;
            first(from, Way::up(aside).go(length), length, obstacles)
        };
        let here = meets(&bricks, from, aside);
        let there = meets(&other, turned(from), -aside);
        let back = there.map(|meeting| Meeting {
            what: match meeting.what {
                Met::Brick(cell) => Met::Brick(cell.mirrored()),
                what => what,
            },
            at: turned(meeting.at),
            ..meeting
        });
        // On the line between two bricks each way takes its own left one.
        if here.map(|m| m.at) == back.map(|m| m.at) && here.map(|m| m.what) != back.map(|m| m.what)
        {
            let meeting = here.expect("met");
            assert_eq!(meeting.at.x % (50 * UNIT), 0, "{here:?} {back:?}");
            continue;
        }
        assert_eq!(here, back);
    }
}

#[test]
fn no_ball_slips_between_two_bricks_that_touch_at_a_corner() {
    // A chain of iron from side to side whose bricks touch at corners.
    let steps = ["i...i...i...i...", ".i.i.i.i.i.i.i.i", "..i...i...i...i.", "...............c"];
    let bricks = Bricks::of(&wall(&steps[..3]));
    let obstacles = Obstacles { bricks: &bricks, paddle: None, ground: true };
    let mut random = Random::from_seed(23);
    for _ in 0..if cfg!(debug_assertions) { 500 } else { 20_000 } {
        let mut from = point(8 + random.below(785) as i32, 200);
        let mut way = Way::up(random.below(1401) as i32 - 700);
        for _ in 0..30 {
            let length = 400 * UNIT;
            let by = way.go(length);
            from = match first(from, by, length, obstacles) {
                Some(meeting) => {
                    assert_ne!(meeting.what, Met::Top, "it got through at {:?}", meeting.at);
                    way = way.off(meeting.upright);
                    meeting.at
                }
                None => Point { x: from.x + by.0, y: from.y + by.1 },
            };
        }
    }
}

#[test]
fn of_two_bricks_that_a_ball_meets_at_once_it_hits_the_one_under_its_middle() {
    let bricks = Bricks::of(&wall(&["......cs........"]));
    let hits = |x: i32| {
        let obstacles = Obstacles { bricks: &bricks, paddle: None, ground: false };
        let length = 200 * UNIT;
        first(point(x, 200), Way::up(0).go(length), length, obstacles).map(|met| met.what)
    };
    assert_eq!(hits(345), Some(Met::Brick(at(6, 0))));
    assert_eq!(hits(350), Some(Met::Brick(at(6, 0))));
    assert_eq!(hits(355), Some(Met::Brick(at(7, 0))));
    assert_eq!(hits(407), Some(Met::Brick(at(7, 0))), "with its edge");
    assert_eq!(hits(408), Some(Met::Top), "along it");
}

#[test]
fn a_ball_that_flies_right_into_a_corner_comes_back_the_way_it_came() {
    let bricks = Bricks::of(&wall(&["......ii........", "......i........."]));
    let obstacles = Obstacles { bricks: &bricks, paddle: None, ground: false };
    let (from, by) = (point(398, 102), (-80 * UNIT, -80 * UNIT));
    let one = first(from, by, 100 * UNIT, obstacles).expect("the corner");
    assert_eq!((one.at, one.left), (point(358, 62), 50 * UNIT));
    let on = if one.upright { (UNIT, -UNIT) } else { (-UNIT, UNIT) };
    let two = first(one.at, on, UNIT, obstacles).expect("the other side of it");
    assert_eq!((two.at, two.upright), (one.at, !one.upright));
}

#[test]
fn no_ball_ever_gets_to_a_brick_that_the_check_of_walls_calls_out_of_reach() {
    let mut random = Random::from_seed(24);
    let (mut out_of_reach, mut hit) = (0, 0);
    for _ in 0..if cfg!(debug_assertions) { 200 } else { 3000 } {
        let any = any_wall(&mut random, 7, &[Material::Iron, Material::Iron, Material::Clay]);
        let faults = faults(&any);
        let out = faults.iter().find(|fault| fault.kind == FaultKind::OutOfReach);
        let out: Cells = out.into_iter().flat_map(|fault| &fault.bricks).copied().collect();
        out_of_reach += out.len();
        let mut bricks = Bricks::of(&any);
        for _ in 0..20 {
            let mut at = point(8 + random.below(785) as i32, 500);
            let mut way = Way::up(random.below(1401) as i32 - 700);
            for _ in 0..60 {
                let length = 300 * UNIT;
                let by = way.go(length);
                let obstacles = Obstacles { bricks: &bricks, paddle: None, ground: true };
                let Some(meeting) = first(at, by, length, obstacles) else {
                    at = Point { x: at.x + by.0, y: at.y + by.1 };
                    continue;
                };
                at = meeting.at;
                way = way.off(meeting.upright);
                let Met::Brick(cell) = meeting.what else { continue };
                if bricks.at(cell).is_some_and(|brick| brick.material == Material::Clay) {
                    assert!(!out.contains(cell), "{cell:?} of\n{}", any.text());
                    let _ = bricks.take(cell);
                    hit += 1;
                }
            }
        }
    }
    assert!(out_of_reach > 100 && hit > 100, "{out_of_reach} {hit}");
}
