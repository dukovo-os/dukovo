// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! FreeCell: all 52 cards face up in eight columns, with two to four free
//! cells and four foundations.
//!
//! The deal is numbered, 1 to 1,000,000: number n is the shuffle of the
//! seed [`deal_seed`], and the shuffled deck goes to the columns one card
//! at a time from the left, so the first four columns hold seven cards and
//! the rest six. A column builds down in alternating colors and any card
//! may go to an empty column. A run moves at once when the free cells and
//! empty columns could carry it a card at a time: `(cells + 1) x 2^(empty
//! columns)`, where `cells` counts the empty free cells and the column a
//! run is going to is not counted among the empty ones. Foundation
//! number 0 holds spades, then hearts, diamonds and clubs; a card never
//! comes back from a foundation, and a free cell never passes its card to
//! another, as that changes nothing. There is no score.

use std::fmt;

use crate::cards::{shuffle, standard_deck};
use crate::rules::{Done, Effect, Move, Pile, PileId, PileKind, Rules, Status, Table};

const COLUMNS: usize = 8;
/// The lowest deal number.
pub const FIRST_DEAL: u32 = 1;
/// The highest deal number.
pub const LAST_DEAL: u32 = 1_000_000;
/// Mixed into every deal number so that the deals match no other program's
/// numbers.
const DEAL_SALT: u64 = 0x5EED_F4EE_CE11_D0C5;

/// How many free cells the game has.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cells {
    /// Four.
    Four,
    /// Three.
    Three,
    /// Two.
    Two,
}

impl Cells {
    /// The number of cells.
    #[must_use]
    pub fn count(self) -> usize {
        match self {
            Cells::Four => 4,
            Cells::Three => 3,
            Cells::Two => 2,
        }
    }
}

/// The error of a deal number outside 1 to 1,000,000.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DealOutOfRange;

impl fmt::Display for DealOutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "deal numbers run from {FIRST_DEAL} to {LAST_DEAL}")
    }
}

impl std::error::Error for DealOutOfRange {}

/// The seed of the shuffle for deal `number`.
#[must_use]
pub fn deal_seed(number: u32) -> u64 {
    DEAL_SALT ^ u64::from(number).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// A game of FreeCell.
#[derive(Clone, Debug)]
pub struct FreeCell {
    table: Table,
    moves: u32,
}

impl FreeCell {
    /// The game of deal `number` with `cells` free cells.
    ///
    /// # Errors
    ///
    /// [`DealOutOfRange`] when `number` is not from 1 to 1,000,000.
    pub fn new(number: u32, cells: Cells) -> Result<FreeCell, DealOutOfRange> {
        if !(FIRST_DEAL..=LAST_DEAL).contains(&number) {
            return Err(DealOutOfRange);
        }
        let mut deck = standard_deck();
        shuffle(&mut deck, deal_seed(number));
        let mut table = Table::new([0, 0, 4, cells.count(), COLUMNS]);
        for (place, card) in deck.into_iter().enumerate() {
            table.pile_mut(column_id(place % COLUMNS)).push(card, true);
        }
        Ok(FreeCell { table, moves: 0 })
    }

    /// A game on a hand-made table.
    #[cfg(test)]
    pub(crate) fn from_table(table: Table) -> FreeCell {
        FreeCell { table, moves: 0 }
    }

    /// How many cards the top of `column` holds in a valid run: each card
    /// one rank under the one below it and of the other color.
    fn run_length(column: &Pile) -> usize {
        let cards = column.cards();
        let mut length = usize::from(!cards.is_empty());
        while length < cards.len()
            && cards[cards.len() - length].card.fits_on(cards[cards.len() - length - 1].card)
        {
            length += 1;
        }
        length
    }

    /// How many cards could move to `to` at once, a card at a time through
    /// the empty cells and the empty columns other than `to`.
    fn capacity(&self, to: &Pile) -> usize {
        let cells = self.table.of(PileKind::Cell).iter().filter(|cell| cell.is_empty()).count();
        let empty =
            self.table.of(PileKind::Column).iter().filter(|column| column.is_empty()).count();
        let helpers = empty - usize::from(to.is_empty());
        (cells + 1) << helpers
    }

    fn carry_allowed(&self, from: PileId, to: PileId, count: usize) -> bool {
        let (Some(source), Some(target)) = (self.table.get(from), self.table.get(to)) else {
            return false;
        };
        if count == 0 || count > source.len() {
            return false;
        }
        let fits_source = match from.kind {
            PileKind::Column => count <= Self::run_length(source),
            PileKind::Cell => count == 1,
            _ => false,
        };
        if !fits_source {
            return false;
        }
        let bottom = source.cards()[source.len() - count].card;
        match to.kind {
            PileKind::Foundation => {
                count == 1
                    && to.number as usize == bottom.suit.index()
                    && target.len() + 1 == usize::from(bottom.rank.number())
            }
            PileKind::Cell => count == 1 && from.kind == PileKind::Column && target.is_empty(),
            PileKind::Column => {
                from != to
                    && count <= self.capacity(target)
                    && target.top().is_none_or(|top| bottom.fits_on(top.card))
            }
            _ => false,
        }
    }
}

fn column_id(number: usize) -> PileId {
    PileId::new(PileKind::Column, number as u8)
}

impl Rules for FreeCell {
    fn table(&self) -> &Table {
        &self.table
    }

    fn allows(&self, mv: Move) -> bool {
        match mv {
            Move::Carry { from, to, count } => self.carry_allowed(from, to, usize::from(count)),
            Move::Stock | Move::Pair { .. } => false,
        }
    }

    fn legal_moves(&self) -> Vec<Move> {
        let mut moves = Vec::new();
        for source in self.table.of(PileKind::Cell).iter().chain(self.table.of(PileKind::Column)) {
            let most =
                if source.id().kind == PileKind::Column { Self::run_length(source) } else { 1 };
            let targets = self
                .table
                .of(PileKind::Foundation)
                .iter()
                .chain(self.table.of(PileKind::Cell))
                .chain(self.table.of(PileKind::Column));
            for target in targets {
                for count in 1..=most.min(source.len()) {
                    let mv = Move::Carry { from: source.id(), to: target.id(), count: count as u8 };
                    if self.allows(mv) {
                        moves.push(mv);
                    }
                }
            }
        }
        moves
    }

    fn perform(&mut self, mv: Move) -> Done {
        let Move::Carry { from, to, count } = mv else {
            unreachable!("FreeCell has only Carry moves");
        };
        self.table.carry(from, to, usize::from(count));
        self.moves += 1;
        Done {
            mv,
            score_before: 0,
            effect: Effect::Carried { turned: false, runs_off: Vec::new() },
        }
    }

    fn undo(&mut self, done: &Done) {
        let Move::Carry { from, to, count } = done.mv else {
            unreachable!("FreeCell has only Carry moves");
        };
        self.table.carry(to, from, usize::from(count));
        self.moves -= 1;
    }

    fn is_won(&self) -> bool {
        self.table.of(PileKind::Foundation).iter().map(Pile::len).sum::<usize>() == 52
    }

    fn status(&self) -> Status {
        if self.is_won() {
            Status::Won
        } else if self.legal_moves().is_empty() {
            Status::Lost
        } else {
            Status::Playing
        }
    }

    fn score(&self) -> Option<i32> {
        None
    }

    fn moves_made(&self) -> u32 {
        self.moves
    }

    fn key(&self) -> u128 {
        self.table.key(&[PileKind::Cell, PileKind::Column], &[], 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{Card, Suit};
    use crate::testing::{card, card_ids, column, random_plays_undo_and_redo, run_to, table};

    fn cell(number: u8) -> PileId {
        PileId::new(PileKind::Cell, number)
    }

    fn foundation(number: u8) -> PileId {
        PileId::new(PileKind::Foundation, number)
    }

    fn carry(from: PileId, to: PileId, count: u8) -> Move {
        Move::Carry { from, to, count }
    }

    /// A position from the cells (one string each), the foundations and
    /// the columns, each bottom first.
    fn position(cells: &[&str], foundations: [&str; 4], columns: &[&str]) -> FreeCell {
        let mut spec: Vec<(PileKind, &str)> =
            foundations.iter().map(|cards| (PileKind::Foundation, *cards)).collect();
        spec.extend(cells.iter().map(|cards| (PileKind::Cell, *cards)));
        spec.extend(columns.iter().map(|cards| (PileKind::Column, *cards)));
        FreeCell::from_table(table(&spec))
    }

    const NONE: [&str; 4] = ["", "", "", ""];
    const FOUR_CELLS: [&str; 4] = ["", "", "", ""];
    const FULL_CELLS: [&str; 4] = ["KS", "KH", "KD", "KC"];
    const DEAL_ONE_TOPS: [&str; 8] = ["3C", "4C", "QH", "AD", "2H", "9S", "7H", "5S"];

    #[test]
    fn a_deal_has_every_card_face_up_in_columns_of_seven_and_six() {
        let game = FreeCell::new(1, Cells::Four).unwrap();
        let lengths: Vec<usize> = game.table().of(PileKind::Column).iter().map(Pile::len).collect();
        assert_eq!(lengths, [7, 7, 7, 7, 6, 6, 6, 6]);
        assert!(game.table().piles().iter().flat_map(Pile::cards).all(|slot| slot.up));
        assert_eq!(game.table().card_count(), 52);
        assert_eq!(card_ids(game.table()).len(), 52);
        assert_eq!(game.table().of(PileKind::Cell).len(), 4);
        assert_eq!(FreeCell::new(1, Cells::Two).unwrap().table().of(PileKind::Cell).len(), 2);
        assert_eq!(FreeCell::new(1, Cells::Three).unwrap().table().of(PileKind::Cell).len(), 3);
    }

    #[test]
    fn deal_one_is_the_same_every_time() {
        let first = FreeCell::new(1, Cells::Four).unwrap();
        assert_eq!(first.table(), FreeCell::new(1, Cells::Four).unwrap().table());
        let tops: Vec<Card> = first
            .table()
            .of(PileKind::Column)
            .iter()
            .map(|pile| pile.top().unwrap().card)
            .collect();
        assert_eq!(tops, DEAL_ONE_TOPS.map(card));
    }

    #[test]
    fn deal_numbers_are_our_own_and_each_differs() {
        let one = FreeCell::new(1, Cells::Four).unwrap();
        assert_ne!(one.table(), FreeCell::new(2, Cells::Four).unwrap().table());
        let mut plain = crate::cards::standard_deck();
        shuffle(&mut plain, 1);
        let dealt: Vec<Card> =
            one.table().of(PileKind::Column)[0].cards().iter().map(|s| s.card).collect();
        let plain_first: Vec<Card> = plain.iter().step_by(8).copied().collect();
        assert_ne!(dealt, plain_first);
        assert_ne!(deal_seed(1), 1);
    }

    #[test]
    fn deal_numbers_run_from_one_to_a_million() {
        assert_eq!(FreeCell::new(0, Cells::Four).unwrap_err(), DealOutOfRange);
        assert_eq!(FreeCell::new(1_000_001, Cells::Four).unwrap_err(), DealOutOfRange);
        assert!(FreeCell::new(1_000_000, Cells::Four).is_ok());
        assert!(!DealOutOfRange.to_string().is_empty());
    }

    #[test]
    fn a_card_goes_to_an_empty_column_a_cell_or_a_card_one_higher_of_the_other_color() {
        let game = position(&FOUR_CELLS, NONE, &["8S", "7H", "7S", "", "9C 5D"]);
        assert!(game.allows(carry(column(1), column(0), 1)));
        assert!(!game.allows(carry(column(2), column(0), 1)));
        assert!(game.allows(carry(column(1), column(3), 1)));
        assert!(game.allows(carry(column(1), cell(0), 1)));
        assert!(game.allows(carry(column(1), cell(3), 1)));
        assert!(!game.allows(carry(column(4), column(0), 1)));
        assert!(!game.allows(carry(column(1), column(1), 1)));
    }

    #[test]
    fn a_cell_holds_one_card_and_gives_it_to_a_column_or_a_foundation() {
        let game = position(&["7H", "AS", "", ""], NONE, &["8S", "5C"]);
        assert!(game.allows(carry(cell(0), column(0), 1)));
        assert!(!game.allows(carry(cell(0), column(1), 1)));
        assert!(game.allows(carry(cell(1), foundation(0), 1)));
        assert!(!game.allows(carry(cell(1), foundation(1), 1)));
        assert!(!game.allows(carry(cell(0), cell(2), 1)));
        assert!(!game.allows(carry(column(1), cell(0), 1)));
        assert!(!game.allows(carry(cell(2), column(0), 1)));
        assert!(!game.allows(carry(cell(0), column(0), 2)));
    }

    #[test]
    fn the_foundations_take_each_suit_in_order_and_give_nothing_back() {
        let game = position(&FOUR_CELLS, ["AS", "", "", ""], &["2S", "3S", "AH", "KC"]);
        assert!(game.allows(carry(column(0), foundation(0), 1)));
        assert!(!game.allows(carry(column(1), foundation(0), 1)));
        assert!(game.allows(carry(column(2), foundation(1), 1)));
        assert!(!game.allows(carry(column(2), foundation(0), 1)));
        assert!(!game.allows(carry(foundation(0), column(3), 1)));
        assert!(!game.allows(carry(foundation(0), cell(0), 1)));
    }

    #[test]
    fn a_run_must_alternate_colors_and_descend() {
        let game = position(&FOUR_CELLS, NONE, &["9S 8H 7S", "9S 8S 7S", "TD", "9S 7H"]);
        assert!(game.allows(carry(column(0), column(2), 3)));
        assert!(!game.allows(carry(column(1), column(2), 3)));
        assert!(!game.allows(carry(column(1), column(2), 2)));
        assert!(!game.allows(carry(column(3), column(2), 2)));
        assert!(!game.allows(carry(column(0), column(2), 0)));
    }

    #[test]
    fn free_cells_carry_a_run_a_card_at_a_time() {
        // Each target takes the run of the length its name gives: the 9 of
        // hearts takes six cards, the 8 of clubs five, and so on.
        let columns = ["8S 7H 6C 5D 4S 3H", "9H", "8C", "7D", "6S"];
        let game = position(&FOUR_CELLS, NONE, &columns);
        assert!(game.allows(carry(column(0), column(2), 5)));
        assert!(!game.allows(carry(column(0), column(1), 6)));
        let busy = position(&["QD", "", "", ""], NONE, &columns);
        assert!(busy.allows(carry(column(0), column(3), 4)));
        assert!(!busy.allows(carry(column(0), column(2), 5)));
        let two = position(&["", ""], NONE, &columns);
        assert!(two.allows(carry(column(0), column(4), 3)));
        assert!(!two.allows(carry(column(0), column(3), 4)));
    }

    #[test]
    fn empty_columns_multiply_what_a_run_may_be() {
        let run = "9S 8H 7C 6D 5S 4H 3C 2D";
        let roomy = position(&FOUR_CELLS, NONE, &[run, "TD", "", ""]);
        assert!(roomy.allows(carry(column(0), column(1), 8)));
        let tight = position(&FULL_CELLS, NONE, &[run, "TD", "", ""]);
        assert!(!tight.allows(carry(column(0), column(1), 8)));
        let three_empty = position(&FULL_CELLS, NONE, &[run, "TD", "", "", ""]);
        assert!(three_empty.allows(carry(column(0), column(1), 8)));
    }

    #[test]
    fn a_run_going_to_an_empty_column_has_one_fewer_empty_column_to_use() {
        let run = "9S 8H 7C 6D 5S 4H 3C 2D";
        let game = position(&["KS", "KH", "KD", ""], NONE, &[run, "TD", "", ""]);
        assert!(game.allows(carry(column(0), column(1), 8)));
        assert!(game.allows(carry(column(0), column(2), 4)));
        assert!(!game.allows(carry(column(0), column(2), 5)));
    }

    #[test]
    fn a_game_with_every_card_home_is_won_and_one_with_no_move_is_lost() {
        let (s, h, d, c) = (run_to('S', 13), run_to('H', 13), run_to('D', 13), run_to('C', 13));
        let won = position(&FOUR_CELLS, [&s, &h, &d, &c], &[]);
        assert_eq!(won.status(), Status::Won);
        let lost = position(&["KS", "KH"], NONE, &["9S", "8S"]);
        assert_eq!(lost.status(), Status::Lost);
        let playing = position(&["KS", "KH"], NONE, &["9S", "8D"]);
        assert_eq!(playing.status(), Status::Playing);
    }

    #[test]
    fn the_rest_goes_up_by_itself_when_the_cards_can_all_go() {
        let (s, h, d, c) = (run_to('S', 11), run_to('H', 11), run_to('D', 13), run_to('C', 13));
        let game = position(&["KH", "", "", ""], [&s, &h, &d, &c], &["KS QS", "QH"]);
        let line = game.finishing_moves();
        assert_eq!(line.len(), 4);
        let mut played = game.clone();
        for mv in line {
            played.play(mv).unwrap();
        }
        assert_eq!(played.status(), Status::Won);
        let blocked = position(&["KH", "", "", ""], [&s, &h, &d, &c], &["QS KS", "QH"]);
        assert!(blocked.finishing_moves().is_empty());
    }

    #[test]
    fn thousands_of_random_plays_undo_and_redo_exactly() {
        for cells in [Cells::Four, Cells::Three, Cells::Two] {
            random_plays_undo_and_redo(
                |seed| FreeCell::new(u32::try_from(seed).unwrap() + 1, cells).unwrap(),
                200,
                150,
            );
        }
    }

    #[test]
    fn a_suit_takes_the_foundation_of_its_number() {
        for suit in Suit::ALL {
            let name = ["AS", "AH", "AD", "AC"][suit.index()];
            let game = position(&FOUR_CELLS, NONE, &[name]);
            assert!(game.allows(carry(column(0), foundation(suit.index() as u8), 1)));
            assert_eq!(card(name).suit, suit);
        }
    }
}
