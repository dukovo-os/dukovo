// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person sees, and that nothing hidden comes with it.

use super::{Direction, Player, Status, Tile, in_maze};
use crate::mazes::COUNT;
use crate::rules::{Cell, Game};

/// The turns of a short walk at a night maze's start.
fn walk(game: &mut Game) -> Vec<crate::rules::seen::Seen> {
    let mut seen = vec![game.seen()];
    for moves in 0..12 {
        if matches!(moves % 7, 0) {
            let way =
                [Direction::Up, Direction::Right, Direction::Down, Direction::Right][moves / 7 % 4];
            game.turn(Player::Leaf, way);
        }
        game.step();
        seen.push(game.seen());
    }
    seen
}

#[test]
fn a_night_maze_shows_whole_until_the_first_turn_or_the_look_ends() {
    let mut game = in_maze(16);
    assert!(game.seen().tiles.iter().all(Option::is_some));
    game.darken();
    let seen = game.seen();
    assert!(seen.tiles.iter().any(Option::is_none));
    let head = seen.snakes[0].parts[0].cell;
    let lit = |cell: Cell| seen.tiles[game.board.index(cell)].is_some();
    assert!(lit(Cell { x: head.x + 7, y: head.y }));
    for lamp in game.board.cells().filter(|&c| game.board.tile(c) == Tile::Lamp) {
        assert!(lit(lamp));
    }
    assert!(seen.berry.is_some_and(lit));

    let mut turned = in_maze(16);
    turned.turn(Player::Leaf, Direction::Right);
    assert!(turned.seen().tiles.iter().any(Option::is_none));
    turned.status = Status::Over(crate::rules::Ending::Filled);
    assert!(turned.seen().tiles.iter().all(Option::is_some), "all is seen after a game");
}

#[test]
fn nothing_that_is_dark_comes_out_of_the_game() {
    for number in 16..=COUNT {
        let mut one = in_maze(number);
        one.darken();
        let other = one.clone();
        let first = walk(&mut one);
        // Another world: every hedge never lit is a pond. A snake plays the
        // two alike.
        let mut other = other;
        let mut changed = 0;
        for index in 0..other.board.len() {
            let dark = first.iter().all(|seen| seen.tiles[index].is_none());
            if dark && other.board.tiles[index] == Tile::Hedge {
                other.board.tiles[index] = Tile::Water;
                changed += 1;
            }
        }
        assert!(changed > 0, "maze {number} hides no hedge from this walk");
        assert_eq!(walk(&mut other), first, "maze {number}");
    }
}

#[test]
fn a_gate_says_how_many_berries_it_still_waits_for() {
    let mut game = in_maze(11);
    game.snakes[0].eaten = 5;
    let seen = game.seen();
    for (cell, waits) in &seen.gates {
        let waited = match game.board.tile(*cell) {
            Tile::Gate(after) => after,
            tile => panic!("{tile:?}"),
        };
        assert_eq!(*waits, u32::from(waited).saturating_sub(5));
    }
    assert!(seen.gates.iter().any(|&(_, waits)| waits == 0));
    assert!(seen.gates.iter().any(|&(_, waits)| waits == 3));
    assert_eq!((seen.wanted, seen.maze.map(|m| (m.number, m.tries))), (Some(12), Some((11, 3))));
}
