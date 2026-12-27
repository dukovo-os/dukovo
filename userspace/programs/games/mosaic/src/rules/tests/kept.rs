// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game written down comes back as it was, and one that was edited into a
//! game that can't be is refused.

use super::{Cell, Game, Kind, Size, State, Status, at, walled};

fn round(game: &Game) -> Result<Game, serde_json::Error> {
    serde_json::from_str(&serde_json::to_string(game).expect("a game is written"))
}

#[test]
fn a_game_comes_back_as_it_was_at_every_stage() {
    let mut game = Game::new(Size::Large, Kind::Any, 9, 5);
    game.flag(at(0, 0));
    assert_eq!(round(&game).expect("read"), game);
    game.open(at(10, 10));
    game.add_time(1234);
    assert_eq!(round(&game).expect("read"), game);
    let mut lost = walled();
    lost.open(at(0, 0));
    lost.open(at(2, 0));
    assert_eq!(round(&lost).expect("read"), lost);
    lost.go_on();
    assert_eq!(round(&lost).expect("read"), lost);
    lost.open(at(4, 0));
    lost.open(at(2, 4));
    assert_eq!(lost.status, Status::Won);
    assert_eq!(round(&lost).expect("read"), lost);
}

#[test]
fn a_game_that_can_not_be_is_refused() {
    let mut game = walled();
    game.open(at(0, 0));
    assert!(round(&game).is_ok());
    let edits: [fn(&mut Game); 9] = [
        |game| _ = game.tiles.pop(),
        |game| _ = game.mines.pop(),
        |game| game.mines[0] = true,
        |game| game.tiles[2] = State::Open,
        |game| game.tiles[0] = State::Marked,
        |game| game.status = Status::Won,
        |game| game.status = Status::Lost(Cell { x: 0, y: 0 }),
        |game| game.picture = 24,
        |game| game.size = Size::Custom { columns: 5, rows: 5, mines: 9 },
    ];
    for (number, edit) in edits.iter().enumerate() {
        let mut edited = game.clone();
        edit(&mut edited);
        let error = round(&edited).expect_err("refused");
        assert!(error.to_string().contains("not a game of Mine Mosaic"), "edit {number}: {error}");
    }
}
