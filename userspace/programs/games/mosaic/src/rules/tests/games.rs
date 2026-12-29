// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ten thousand games of chance presses, with what must hold after each.

use dukui::Random;

use super::{Cell, Game, Kind, Size, State, Status, clear};

fn size(random: &mut Random) -> Size {
    match random.below(10) {
        0 => Size::Medium,
        1 => Size::Large,
        2..=4 => Size::Small,
        _ => Size::Custom {
            columns: 5 + random.below(12) as u8,
            rows: 5 + random.below(8) as u8,
            mines: random.below(60) as u16,
        }
        .within_bounds(),
    }
}

fn check(game: &Game) {
    let seen = game.seen();
    assert_eq!(seen.tiles.len(), game.grid().len());
    if game.is_laid() {
        let mines = game.mines.iter().filter(|&&mine| mine).count();
        assert_eq!(mines, usize::from(game.size.mines()));
        for (at, &tile) in game.tiles.iter().enumerate() {
            assert!(tile != State::Open || !game.mines[at], "an open mine");
        }
        let cleared =
            game.tiles.iter().zip(&game.mines).all(|(&t, &mine)| mine || t == State::Open);
        assert_eq!(game.status == Status::Won, cleared);
    }
    let kept = serde_json::to_string(game).expect("a game is written");
    assert_eq!(serde_json::from_str::<Game>(&kept).expect("a game is read"), *game);
}

#[test]
fn ten_thousand_games_hold_what_must_always_hold() {
    let mut random = Random::from_seed(18);
    for number in 0..10_000 {
        let size = size(&mut random);
        let mut game = Game::new(size, Kind::Any, number, random.below(1 << 24));
        let grid = game.grid();
        for _ in 0..30 {
            // A board has at most 960 tiles.
            let cell: Cell = grid.cell(random.below(grid.len() as u32) as usize);
            match random.below(8) {
                0 => _ = game.flag(cell),
                1 => game.add_time(100),
                2 if random.below(4) == 0 => game.start_again(),
                _ => _ = game.open(cell),
            }
            if matches!(game.status, Status::Lost(_)) && random.below(2) == 0 {
                assert!(game.go_on());
            }
        }
        check(&game);
        if matches!(game.status, Status::Playing | Status::Waiting) && game.is_laid() {
            // A flag may keep a tile closed; the last clears them.
            for at in 0..grid.len() {
                if game.tiles[at] == State::Flagged {
                    game.flag(grid.cell(at));
                }
            }
            clear(&mut game, &mut random);
            assert_eq!(game.status, Status::Won, "board {number}");
            check(&game);
        }
    }
}

/// The games of a fixed seed come out the same on every computer, in a debug
/// build and in a release one: their states hashed (FNV-1a) give this.
#[test]
fn a_hundred_games_end_in_the_same_state_everywhere() {
    let mut random = Random::from_seed(19);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for number in 0..100 {
        let size = size(&mut random);
        let kind = if number % 2 == 0 { Kind::NoGuess } else { Kind::Any };
        let mut game = Game::new(size, kind, number, 0);
        let grid = game.grid();
        for _ in 0..20 {
            // A board has at most 960 tiles.
            game.open(grid.cell(random.below(grid.len() as u32) as usize));
            game.add_time(7);
        }
        for byte in serde_json::to_string(&game).expect("a game is written").bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    assert_eq!(hash, 0xc700_e2c9_a2bf_bdb1);
}
