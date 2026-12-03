// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hand-made positions for the tests: a pile is written as the cards from
//! the bottom to the top, such as `"~7S 3H KD"`, where `~` marks a card
//! face down, the rank is `A`, `2` to `9`, `T`, `J`, `Q` or `K`, and the
//! suit is `S`, `H`, `D` or `C`.

use std::collections::HashMap;
use std::num::NonZeroU32;

use game_kit::random::Random;

use crate::cards::{Card, Rank, Suit};
use crate::rules::{History, Pile, PileId, PileKind, Rules, Table};

/// The card `text` names, as `"QH"`.
pub fn card(text: &str) -> Card {
    let mut chars = text.chars();
    let rank = match chars.next().expect("a rank") {
        'A' => 1,
        'T' => 10,
        'J' => 11,
        'Q' => 12,
        'K' => 13,
        digit => digit.to_digit(10).expect("a rank") as u8,
    };
    let suit = match chars.next().expect("a suit") {
        'S' => Suit::Spades,
        'H' => Suit::Hearts,
        'D' => Suit::Diamonds,
        'C' => Suit::Clubs,
        other => panic!("no suit {other}"),
    };
    Card::new(suit, Rank::from_number(rank).expect("a rank"), 0)
}

/// A table with the piles `spec` lists, each as its kind and its cards;
/// piles of one kind are numbered in the order given, and kinds must come
/// in the order of [`PileKind`].
pub fn table(spec: &[(PileKind, &str)]) -> Table {
    let mut counts = [0; 5];
    for (kind, _) in spec {
        counts[*kind as usize] += 1;
    }
    let mut table = Table::new(counts);
    let mut numbers = [0u8; 5];
    let mut copies: HashMap<(Suit, Rank), u8> = HashMap::new();
    for (kind, cards) in spec {
        let id = PileId::new(*kind, numbers[*kind as usize]);
        numbers[*kind as usize] += 1;
        for word in cards.split_whitespace() {
            let (up, name) = match word.strip_prefix('~') {
                Some(name) => (false, name),
                None => (true, word),
            };
            let mut found = card(name);
            let copy = copies.entry((found.suit, found.rank)).or_insert(0);
            found.copy = *copy;
            *copy += 1;
            table.pile_mut(id).push(found, up);
        }
    }
    table
}

/// The id of column `number`.
pub fn column(number: u8) -> PileId {
    PileId::new(PileKind::Column, number)
}

/// Every card on the table as a sortable name: suit, rank and copy.
pub fn card_ids(table: &Table) -> Vec<(usize, u8, u8)> {
    let mut ids: Vec<_> = table
        .piles()
        .iter()
        .flat_map(Pile::cards)
        .map(|slot| (slot.card.suit.index(), slot.card.rank.number(), slot.card.copy))
        .collect();
    ids.sort_unstable();
    ids
}

/// Plays `games` seeded games of `deal` with random legal moves, at most
/// `steps` moves each. After every move no card is lost or doubled and
/// every legal move is allowed; then every move is undone, each time
/// back to exactly the position before it (cards, faces, score, move
/// count and key), and done again to the same positions.
pub fn random_plays_undo_and_redo<G: Rules + std::fmt::Debug>(
    deal: impl Fn(u64) -> G,
    games: u64,
    steps: usize,
) {
    for seed in 0..games {
        let mut game = deal(seed);
        let cards = card_ids(game.table());
        let mut random = Random::seeded(seed.wrapping_mul(7919) + 1);
        let mut history = History::new();
        let mut states = vec![snapshot(&game)];
        for _ in 0..steps {
            let moves = game.legal_moves();
            if moves.is_empty() {
                break;
            }
            assert!(
                moves.iter().all(|&mv| game.allows(mv)),
                "seed {seed}: a listed move is refused"
            );
            let pick = random.below(NonZeroU32::new(moves.len() as u32).unwrap()) as usize;
            history.play(&mut game, moves[pick]).unwrap();
            assert_eq!(card_ids(game.table()), cards, "seed {seed}: a card was lost or doubled");
            states.push(snapshot(&game));
        }
        for expected in states.iter().rev().skip(1) {
            history.undo(&mut game).unwrap();
            assert_eq!(&snapshot(&game), expected, "seed {seed}: undo came back different");
        }
        assert!(history.undo(&mut game).is_none());
        for expected in states.iter().skip(1) {
            history.redo(&mut game).unwrap();
            assert_eq!(&snapshot(&game), expected, "seed {seed}: redo came out different");
        }
        assert!(history.redo(&mut game).is_none());
    }
}

/// Everything a game's player can tell: the table, score, moves and key.
fn snapshot<G: Rules>(game: &G) -> (Table, Option<i32>, u32, u128) {
    (game.table().clone(), game.score(), game.moves_made(), game.key())
}

/// The cards of the suit with the letter `suit` from the ace up to the
/// rank number `last`, as a pile.
pub fn run_to(suit: char, last: u8) -> String {
    let ranks = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "T", "J", "Q", "K"];
    let cards: Vec<String> =
        ranks[..usize::from(last)].iter().map(|rank| format!("{rank}{suit}")).collect();
    cards.join(" ")
}
