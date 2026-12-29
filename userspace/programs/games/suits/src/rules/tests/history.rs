// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way back, and the game as it is kept.

use std::time::Instant;

use dukui::Random;

use super::super::history::MOST_MOVES;
use super::{Choice, Deal, KINDS, Kind, Move, Passes, Pile, Table};
use crate::rules::{Card, History, SpiderSuits};

/// A game of `kind` played at random for up to `moves` moves.
fn played(kind: Kind, number: u64, moves: usize) -> History {
    let mut history = History::new(Deal { choice: Choice::first(kind), number }).expect("a deal");
    let mut random = Random::from_seed(number);
    while history.at() < moves {
        let Some(&mv) = random.pick(&history.table().moves()) else { break };
        history.play(mv).expect("a listed move");
    }
    history
}

#[test]
fn every_moment_can_be_gone_to_and_the_later_moves_stay() {
    for kind in KINDS {
        let mut history = played(kind, 7, 100);
        let tables: Vec<Table> = (0..=history.moves().len())
            .scan(Table::new(history.deal()), |table, at| {
                if at > 0 {
                    table.play(history.moves()[at - 1]).expect("the move again");
                }
                Some(*table)
            })
            .collect();
        let mut random = Random::from_seed(1);
        for _ in 0..200 {
            let moment = random.below(tables.len() as u32) as usize;
            history.go_to(moment);
            assert_eq!(*history.table(), tables[moment], "{kind:?} at {moment}");
            assert_eq!(history.moves().len() + 1, tables.len());
        }
    }
}

#[test]
fn undo_is_one_step_and_a_move_there_drops_what_came_after() {
    let mut history = played(Kind::Klondike, 2, 80);
    let end = *history.table();
    assert!(history.undo());
    assert_eq!(history.at(), 79);
    assert!(history.redo());
    assert_eq!(*history.table(), end);
    assert!(!history.redo());
    history.go_to(40);
    let mv = history.table().moves()[0];
    history.play(mv).expect("a move");
    assert_eq!((history.at(), history.moves().len()), (41, 41));
    history.go_to(0);
    assert!(!history.undo());
}

#[test]
fn a_card_turned_and_then_undone_is_hidden_again() {
    // Turning the stock shows a card; going back hides it.
    let mut history =
        History::new(Deal { choice: Choice::first(Kind::Klondike), number: 9 }).expect("a deal");
    let dealt = history.seen();
    history.play(Move::Stock).expect("a turn");
    assert_ne!(history.seen().pile(Pile::Waste), dealt.pile(Pile::Waste));
    history.undo();
    assert_eq!(history.seen(), dealt);
}

#[test]
fn a_kept_game_goes_on_alike() {
    for kind in KINDS {
        let mut history = played(kind, 12, 60);
        history.go_to(history.moves().len() / 2);
        history.mark_helped();
        let text = serde_json::to_string(&history).expect("text");
        let mut back: History = serde_json::from_str(&text).expect("a game");
        assert_eq!(back, history);
        while let Some(&mv) = history.table().moves().first() {
            assert_eq!(history.play(mv), back.play(mv));
            if history.at() > 100 {
                break;
            }
        }
        assert_eq!(back, history);
    }
}

#[test]
fn a_file_a_person_edited_is_refused() {
    let choice = Choice::Pyramid { passes: Passes::One };
    let mut history = History::new(Deal { choice, number: 4 }).expect("a deal");
    history.play(Move::Stock).expect("a turn");
    let good = serde_json::to_string(&history).expect("text");
    let edits = [
        ("\"version\":1", "\"version\":2"),
        ("\"at\":1", "\"at\":2"),
        ("[[0,0,0]]", "[[14,41,1]]"),
        ("[[0,0,0]]", "[[99,1,1]]"),
        ("[[0,0,0]]", "[[1,2,200]]"),
        ("\"one\"", "\"nine\""),
        ("\"helped\":false", "\"helped\":false,\"more\":1"),
        ("{\"Pyramid\":{\"passes\":\"one\"}}", "{\"FreeCell\":{\"cells\":\"four\"}}"),
    ];
    assert!(serde_json::from_str::<History>(&good).is_ok());
    for (from, to) in edits {
        let edited = good.replacen(from, to, 1);
        assert_ne!(edited, good, "{from}");
        assert!(serde_json::from_str::<History>(&edited).is_err(), "{edited}");
    }
    let no_deal = good
        .replacen("{\"Pyramid\":{\"passes\":\"one\"}}", "{\"FreeCell\":{\"cells\":\"four\"}}", 1)
        .replacen("\"number\":4", "\"number\":1000000", 1)
        .replacen("[[0,0,0]]", "[]", 1)
        .replacen("\"at\":1", "\"at\":0", 1);
    assert!(serde_json::from_str::<History>(&no_deal).is_err());
}

/// A game of the longest kind a person could make: the stock turned for
/// hundreds of rounds.
#[test]
fn going_to_a_moment_of_a_long_game_is_quick() {
    let choice = Choice::Klondike { draw: crate::rules::Draw::One, winnable: false, points: true };
    let mut history = History::new(Deal { choice, number: 3 }).expect("a deal");
    while history.at() < MOST_MOVES {
        history.play(Move::Stock).expect("a turn");
    }
    assert_eq!(history.play(Move::Stock), Err(crate::rules::Refusal::TooLong));
    let kept = serde_json::to_string(&history).expect("text");
    assert!(kept.len() < 1 << 20, "{} bytes", kept.len());
    let start = Instant::now();
    for moment in (0..MOST_MOVES).rev().step_by(97) {
        history.go_to(moment);
    }
    // 207 moments, so a millisecond each would be far too slow.
    assert!(start.elapsed().as_millis() < 200, "{:?}", start.elapsed());
}

#[test]
fn no_file_however_mangled_does_more_than_be_refused() {
    let history = played(Kind::Spider, 3, 40);
    let good = serde_json::to_string(&history).expect("text").into_bytes();
    let mut random = Random::from_seed(5);
    let marks = b"0123456789[]{},:\"-.e ";
    for _ in 0..if cfg!(debug_assertions) { 2_000 } else { 100_000 } {
        let mut text = good.clone();
        for _ in 0..=random.below(3) {
            let at = random.below(text.len() as u32) as usize;
            match random.below(3) {
                0 => text[at] = *random.pick(marks).expect("a mark"),
                1 => text.insert(at, *random.pick(marks).expect("a mark")),
                _ => _ = text.remove(at),
            }
        }
        // Whatever is read is a game the rules allow.
        if let Ok(game) = serde_json::from_slice::<History>(&text) {
            assert!(game.at() <= game.moves().len());
        }
    }
}

#[test]
fn every_card_has_one_number_which_it_keeps_wherever_it_goes() {
    for choice in [
        Choice::first(Kind::Klondike),
        Choice::Spider { suits: SpiderSuits::Four },
        Choice::first(Kind::Pyramid),
    ] {
        let mut history = History::new(Deal { choice, number: 12 }).expect("a deal");
        let faces = |history: &History| {
            let table = history.table();
            let piles = table.piles().into_iter().map(|pile| table.pile(pile).to_vec());
            let mut faces: Vec<(u8, Card)> =
                history.numbers().into_iter().flatten().zip(piles.flatten()).collect();
            faces.sort_by_key(|(number, _)| *number);
            faces
        };
        let dealt = faces(&history);
        assert!(dealt.iter().zip(0..).all(|((number, _), at)| *number == at), "each has its own");
        for _ in 0..60 {
            let Some(&mv) = history.table().moves().last() else { break };
            history.play(mv).expect("it is one of those allowed");
            let now = faces(&history);
            // Two cards of the same face may change their numbers: nobody
            // can tell them apart.
            assert!(now.iter().zip(&dealt).all(|(one, other)| one.1 == other.1), "{mv:?}");
        }
    }
}

#[test]
fn a_card_can_be_taken_up_where_only_its_own_place_takes_it() {
    let table = *History::new(Deal { choice: Choice::first(Kind::FreeCell), number: 1 })
        .expect("a deal")
        .table();
    for column in 0..8 {
        let pile = Pile::Column(column);
        assert_eq!(table.lifts(pile, 1), Ok(()));
        assert!(table.lifts(pile, 40).is_err(), "there are not so many");
    }
    assert!(table.lifts(Pile::Cell(0), 1).is_err(), "an empty cell has none");
}
