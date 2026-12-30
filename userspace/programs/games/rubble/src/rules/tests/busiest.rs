// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Two games put together brick by brick: one in which everything happens at
//! once, and the one of the design's drawing, with a fall on its way.

use super::*;
use crate::rules::ball::MOST_BALLS;
use crate::rules::fall::Fall;

/// The wall of the busiest game, over an empty middle that the fall is on
/// its way out of.
const ROWS: [&str; 14] = [
    "iccttccssccttcci",
    "cctsstccccctsstc",
    "ggmmggttttggmmgg",
    "tccsscmmmmcsscct",
    "ssttssccccssttss",
    "ccggccttttccggcc",
    "mmttmmssssmmttmm",
    "tcccctggggtcccct",
    "................",
    "................",
    "................",
    "................",
    "................",
    "................",
];

/// The wall of the drawing, whole and as it stands there, without the seven
/// bricks that fall.
const DRAWN: [&str; 6] = [
    "tttttttttttttttt",
    "tcccccccccccccct",
    "tccccccccccccctt",
    "cssccsstssccsssc",
    "cssccttttttccssc",
    "iiggccmssmccggii",
];
const STANDS: [&str; 6] = [
    "tttttttttttttttt",
    "tcccccccccccccct",
    "tccccc....cccctt",
    "css..........ssc",
    "cs............sc",
    "iigg........ggii",
];

fn bricks(cells: &[(u8, u8, Material)]) -> Vec<(Cell, Brick)> {
    let brick = |&(column, row, material)| (at(column, row), Brick { material, cracked: false });
    cells.iter().map(brick).collect()
}

/// A ball of `number` that flies from `x` and `y`, off upright by `aside`
/// tenths of a degree.
fn flying(like: Ball, number: u32, (x, y): (i32, i32), way: Way) -> Ball {
    Ball { number, was: point(x, y), at: point(x, y), way, rest: None, ..like }
}

/// A game under way with nine balls among many bricks and a fall of twenty.
/// The ground is solid, so that no ball is lost.
pub(crate) fn busiest() -> Game {
    let help = Help { solid_ground: true, ..Help::default() };
    let choice = Choice::Wall { wall: Box::new(wall(&ROWS)), speed: Speed::Normal };
    let mut game = Game::new(choice, help, 1).expect("a good wall");
    let first = game.balls[0];
    game.balls = (0..MOST_BALLS as i32)
        .map(|number| {
            let from = (60 + 75 * number, 430 - 12 * (number % 4));
            flying(first, number as u32 + 1, from, Way::up((number - 4) * 130))
        })
        .collect();
    let materials = [Material::Clay, Material::Stone, Material::MossyStone, Material::Sandstone];
    let cells = (0..20_u8)
        .map(|number| (5 + number % 5, 8 + number / 5, materials[usize::from(number * 3 % 4)]));
    game.falls = vec![Fall::new(99, bricks(&cells.collect::<Vec<_>>()))];
    game.numbers = 99;
    game
}

/// Level 8 as the drawing has it: seven bricks on their way down, two balls,
/// a capsule that falls, and two powers that last.
pub(crate) fn drawn() -> Game {
    let choice = Choice::Journey { level: 8, speed: Speed::Normal };
    let mut game = Game::new(choice, Help::default(), 7).expect("a level");
    let rows: String = DRAWN.iter().map(|row| format!("{row}\n")).collect();
    let text = format!("rubble 1\nname: Keystone\nplace: Old Town\n\n{rows}");
    game.wall = read(text.as_bytes()).expect("a wall");
    game.bricks = Bricks::of(&wall(&STANDS));
    game.bricks.hit(at(15, 2));
    let (clay, sand, stone) = (Material::Clay, Material::Sandstone, Material::Stone);
    let mut cells = vec![(6, 2, clay), (7, 2, clay), (8, 2, clay), (9, 2, clay)];
    cells.extend([(6, 3, sand), (7, 3, stone), (8, 3, sand)]);
    let mut fall = Fall::new(9, bricks(&cells));
    // A third of a second after it came loose.
    for _ in 0..STEPS * 36 / 100 {
        assert!(fall.fall(&game.paddle).is_empty(), "it is still on its way");
    }
    game.falls = vec![fall];
    let first = game.balls[0];
    game.balls = vec![
        flying(first, 1, (318, 330), Way::up(-330).off(false)),
        flying(first, 2, (520, 430), Way::up(500).off(false)),
    ];
    let place = point(212, 392);
    game.capsules = vec![Capsule { number: 8, power: Power::Triple, was: place, at: place }];
    game.numbers = 9;
    game.lasting.start(Power::Easy);
    for _ in 0..STEPS * 5 {
        let _ = game.lasting.tick().count();
    }
    game.lasting.start(Power::Wide);
    let paddle = &mut game.paddle;
    (paddle.was, paddle.at, paddle.wide) = (458 * UNIT, 458 * UNIT, true);
    (game.score, game.lives) = (14_860, 2);
    game
}
