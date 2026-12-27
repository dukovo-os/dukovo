// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `window-test mcp games`, an AI client that plays two of the catalog's
//! games, Mine Mosaic and Suit Yourself, with what they offer to clients
//! (ADR 1320), for the boot test `games-ai`. It writes to the log as
//! [`mcp_client`](crate::mcp_client) says.
//!
//! It sees what a person sees and no more: a closed tile is a closed tile,
//! and a card that lies face down has no name.

use std::time::{Duration, Instant};

use serde_json::{Value, json};
use window_test::Outcome;

use crate::mcp_client::{Era, Peer, asked, asks_for, command, done, refused};
use crate::{TURN, ensure, write};

/// The rows and columns of Mine Mosaic's small board.
const SMALL: usize = 9;

/// The tile in the middle of it, counted from 1 as a call does.
const MIDDLE: usize = 5;

/// A closed tile and one with a flag, as the board writes them.
const CLOSED: char = '#';
const FLAGGED: char = 'F';

/// How long the search for a game that can be won may take.
const DEALT_WITHIN: Duration = Duration::from_secs(60);

/// The value that an action answered with: an object is the answer itself,
/// and anything else is its `value`.
fn value(result: &Value) -> Outcome<Value> {
    let answer = done(result)?;
    Ok(answer.get("value").unwrap_or(answer).clone())
}

/// The tile in `row` and `column`, counted from 0, as a call names it.
fn tile((row, column): (usize, usize)) -> Value {
    json!({"tiles": [{"row": row + 1, "column": column + 1}]})
}

/// The rows of `board`, which are to be a small board's.
fn rows(board: &Value) -> Outcome<Vec<Vec<char>>> {
    let rows = board["rows"].as_array().map_or(&[][..], Vec::as_slice);
    let rows: Vec<Vec<char>> =
        rows.iter().map(|row| row.as_str().unwrap_or_default().chars().collect()).collect();
    let is_small = rows.len() == SMALL && rows.iter().all(|row| row.len() == SMALL);
    ensure(is_small, || format!("not a small board: {board}"))?;
    Ok(rows)
}

/// The first closed tile of `rows`, counted from 0.
fn closed(rows: &[Vec<char>]) -> Outcome<(usize, usize)> {
    let tiles = |row: &Vec<char>| row.iter().position(|tile| *tile == CLOSED);
    let first = rows.iter().enumerate().find_map(|(at, row)| Some((at, tiles(row)?)));
    first.ok_or_else(|| "no tile is closed".to_owned())
}

/// The client: it asks for each game and plays it.
pub fn plays() -> Outcome {
    let mut peer = Peer::start(Era::Legacy)?;
    write("asks for Mine Mosaic");
    asks_for(&mut peer, "Mine Mosaic")?;
    mosaic(&mut peer)?;
    write("asks for Suit Yourself");
    asks_for(&mut peer, "Suit Yourself")?;
    suits(&mut peer)?;
    write("played both games");
    Ok(())
}

/// Starts a small board, opens the clearing in its middle and sets a flag.
/// A tile that the person said no to stays closed.
fn mosaic(peer: &mut Peer) -> Outcome {
    let start = json!({"value": "small"});
    done(&asked(peer, "mosaic.new-game", "mosaic_new_game", start)?)?;
    write("has a board");

    let middle = (MIDDLE - 1, MIDDLE - 1);
    let board = value(&asked(peer, "mosaic.open", "mosaic_open", tile(middle))?)?;
    let seen = rows(&board)?;
    ensure(seen[middle.0][middle.1] == '0', || format!("no clearing in the middle: {board}"))?;
    write("opened a clearing");

    let (row, column) = closed(&seen)?;
    let flagged = asked(peer, "mosaic.flag", "mosaic_flag", tile((row, column)))?;
    let flagged = value(&flagged)?;
    ensure(rows(&flagged)?[row][column] == FLAGGED, || format!("no flag: {flagged}"))?;
    let left = |board: &Value| board["mines_left"].as_i64();
    ensure(left(&flagged) == left(&board).map(|mines| mines - 1), || {
        format!("{board} and then {flagged}")
    })?;
    write("set a flag");

    let next = closed(&rows(&flagged)?)?;
    let no = asked(peer, "mosaic.open", "mosaic_open", tile(next))?;
    refused(&no, "The person declined.")?;
    let still = value(&command(peer, "mosaic_board", json!({}))?)?;
    ensure(still == flagged, || format!("{flagged} and after a no {still}"))?;
    let status = value(&command(peer, "mosaic_status", json!({}))?)?;
    ensure(status["helped"] == true, || format!("not marked as played with help: {status}"))?;
    write("read the board, which a no left as it was");
    Ok(())
}

/// Deals Klondike, makes a move and takes it back.
fn suits(peer: &mut Peer) -> Outcome {
    let deal = json!({"value": "klondike"});
    done(&asked(peer, "suits.new-game", "suits_new_game", deal)?)?;
    let until = Instant::now() + DEALT_WITHIN;
    let moves = loop {
        let moves = value(&command(peer, "suits_moves", json!({}))?)?;
        if moves.as_array().is_some_and(|moves| !moves.is_empty()) {
            break moves;
        }
        ensure(Instant::now() < until, || format!("nothing was dealt: {moves}"))?;
        std::thread::sleep(TURN);
    };
    let dealt = value(&command(peer, "suits_table", json!({}))?)?;
    write("has a deal");

    let first = json!({"value": moves[0]["number"]});
    let moved = value(&asked(peer, "suits.move", "suits_move", first)?)?;
    ensure(moved["piles"] != dealt["piles"], || format!("nothing moved: {moves} on {dealt}"))?;
    write("made a move");
    let back = value(&asked(peer, "suits.undo", "suits_undo", json!({}))?)?;
    ensure(back["piles"] == dealt["piles"], || format!("{dealt}, and after the undo {back}"))?;
    let status = value(&command(peer, "suits_status", json!({}))?)?;
    ensure(status["helped"] == true, || format!("not marked as played with help: {status}"))?;
    write("took it back");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(first: &str) -> Value {
        let mut rows = vec![first.to_owned()];
        rows.resize(SMALL, "#".repeat(SMALL));
        json!({"rows": rows, "mines_left": 10, "status": "playing"})
    }

    #[test]
    fn a_board_is_an_answer_and_a_list_is_its_value() {
        let answer = |answer: Value| value(&json!({"structuredContent": answer}));
        assert_eq!(answer(board("0011F####")), Ok(board("0011F####")));
        assert_eq!(answer(json!({"value": [1, 2]})), Ok(json!([1, 2])));
        assert!(value(&json!({"isError": true, "content": []})).is_err());
    }

    #[test]
    fn a_tile_is_named_as_the_board_counts_it() {
        let seen = rows(&board("0011F####")).unwrap();
        assert_eq!(closed(&seen), Ok((0, 5)));
        assert_eq!(tile((0, 5)), json!({"tiles": [{"row": 1, "column": 6}]}));
        assert!(closed(&[vec!['0', FLAGGED]]).is_err());
    }

    #[test]
    fn a_board_of_another_size_is_none() {
        assert!(rows(&board("0011")).is_err());
        assert!(rows(&json!(null)).is_err());
    }
}
