// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! [`Table`]: the cards of a deal as they lie, and what the five share.

use std::collections::HashSet;

use dukui::Random;

use super::card::{self, MOST_CARDS};
use super::pile::PILES;
use super::{
    ACE, Card, Choice, Deal, Draw, Event, Events, KING, Kind, Move, Passes, Pile, Refusal, SUITS,
    Suit, freecell, klondike, pyramid, spider, tripeaks,
};

/// The most moves a finish can take: every card of a Klondike stock turned to
/// again and again.
const MOST_FINISHING: u32 = 2_000;
/// The most tables a look for a change goes through before it takes the
/// table to have moves: a few turns of the stock with a card or two that go
/// to and fro.
const MOST_IDLE: usize = 500;

/// The cards of one deal as they lie now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Table {
    pub(super) choice: Choice,
    /// The piles one after another, in the order of their numbers, each
    /// bottom card first. What lies past the last pile is blank.
    cards: [Card; MOST_CARDS],
    len: [u8; PILES],
    /// The cards of each pile that lie face down, at its bottom.
    down: [u8; PILES],
    /// The times the turned cards became the stock again.
    pub(super) redeals: u32,
    pub(super) points: u32,
    /// TriPeaks' cards played since the last turn of the stock.
    pub(super) run: u8,
}

/// Where the events of a move go. A search passes one that drops them.
pub(crate) type Sink<'a> = &'a mut dyn FnMut(Event);

impl Table {
    /// The table as `deal` leaves it.
    #[must_use]
    pub fn new(deal: Deal) -> Table {
        let (suits, decks): (&[Suit], u8) = match deal.choice {
            Choice::Spider { suits } => spider::deck(suits),
            _ => (&SUITS, 1),
        };
        let cards = card::shuffled(suits, decks, &mut Random::from_seed(deal.number));
        let mut table = Table::empty(deal.choice);
        table.fill(Pile::Stock, &cards);
        match deal.choice.kind() {
            Kind::Klondike => klondike::deal(&mut table),
            Kind::Spider => spider::deal(&mut table),
            Kind::FreeCell => freecell::deal(&mut table),
            Kind::TriPeaks => tripeaks::deal(&mut table),
            Kind::Pyramid => pyramid::deal(&mut table),
        }
        table
    }

    /// A table with no card on it.
    pub(crate) fn empty(choice: Choice) -> Table {
        Table {
            choice,
            cards: [Card::default(); MOST_CARDS],
            len: [0; PILES],
            down: [0; PILES],
            redeals: 0,
            points: 0,
            run: 0,
        }
    }

    /// Puts `cards` face down on the empty stock, or face up on another empty
    /// pile: a deal begins so, and a test builds its table so.
    pub(crate) fn fill(&mut self, pile: Pile, cards: &[Card]) {
        let index = pile.index();
        debug_assert_eq!(self.len[index], 0);
        let start = self.start(index);
        let count = cards.len();
        self.cards[start..].rotate_right(count);
        self.cards[start..start + count].copy_from_slice(cards);
        self.len[index] = count as u8;
        if pile == Pile::Stock {
            self.down[index] = count as u8;
        }
    }

    /// Puts the cards that show no face in another order: another table that
    /// a person can't tell from this one.
    #[cfg(test)]
    pub(super) fn shuffle_hidden(&mut self, random: &mut Random) {
        let places: Vec<usize> = self
            .seen()
            .piles
            .iter()
            .flat_map(|seen| {
                let start = self.start(seen.pile.index());
                start..start + usize::from(seen.hidden)
            })
            .collect();
        let mut hidden: Vec<Card> = places.iter().map(|&at| self.cards[at]).collect();
        random.shuffle(&mut hidden);
        for (at, card) in places.into_iter().zip(hidden) {
            self.cards[at] = card;
        }
    }

    fn start(&self, index: usize) -> usize {
        self.len[..index].iter().map(|&len| usize::from(len)).sum()
    }

    /// The solitaire and its choices.
    #[must_use]
    pub fn choice(&self) -> Choice {
        self.choice
    }

    pub(crate) fn pile(&self, pile: Pile) -> &[Card] {
        let index = pile.index();
        let start = self.start(index);
        &self.cards[start..start + usize::from(self.len[index])]
    }

    pub(crate) fn len(&self, pile: Pile) -> u8 {
        self.len[pile.index()]
    }

    pub(crate) fn down(&self, pile: Pile) -> u8 {
        self.down[pile.index()]
    }

    pub(crate) fn set_down(&mut self, pile: Pile, down: u8) {
        self.down[pile.index()] = down;
    }

    pub(crate) fn top(&self, pile: Pile) -> Option<Card> {
        self.pile(pile).last().copied()
    }

    /// The cards from the top of `pile` that lie face up, each one rank below
    /// the one under it and `fits` it.
    pub(crate) fn run_of(&self, pile: Pile, fits: fn(Card, Card) -> bool) -> u8 {
        let cards = &self.pile(pile)[usize::from(self.down(pile))..];
        let joined = cards
            .windows(2)
            .rev()
            .take_while(|two| two[0].rank == two[1].rank + 1 && fits(two[0], two[1]))
            .count();
        (joined + usize::from(!cards.is_empty())) as u8
    }

    /// Takes the top `count` cards of `from` onto `to`, as they lie.
    pub(super) fn shift(&mut self, from: Pile, to: Pile, count: u8) {
        let (source, target) = (from.index(), to.index());
        let count_of = usize::from(count);
        let end = self.start(source) + usize::from(self.len[source]);
        let onto = self.start(target) + usize::from(self.len[target]);
        if source < target {
            self.cards[end - count_of..onto].rotate_left(count_of);
        } else {
            self.cards[onto..end].rotate_right(count_of);
        }
        self.len[source] -= count;
        self.len[target] += count;
        self.down[source] = self.down[source].min(self.len[source]);
    }

    /// Moves cards face up and says so.
    pub(super) fn carry(&mut self, from: Pile, to: Pile, count: u8, events: Sink<'_>) {
        self.shift(from, to, count);
        events(Event::Moved { from, to, count, card: self.top(to) });
    }

    /// Turns the top card of `pile` if it lies face down.
    pub(super) fn turn_top(&mut self, pile: Pile, events: Sink<'_>) -> bool {
        let index = pile.index();
        let hidden = self.len[index] > 0 && self.down[index] == self.len[index];
        if hidden {
            self.down[index] -= 1;
            if let Some(card) = self.top(pile) {
                events(Event::Turned { pile, card });
            }
        }
        hidden
    }

    /// The piles the solitaire has, in the order of their numbers.
    #[must_use]
    pub fn piles(&self) -> Vec<Pile> {
        let (stock, foundations, cells, columns) = match self.choice {
            Choice::Klondike { .. } => (true, 4, 0, klondike::COLUMNS),
            Choice::Spider { .. } => (true, 8, 0, spider::COLUMNS),
            Choice::FreeCell { cells } => (false, 4, freecell::cells(cells), freecell::COLUMNS),
            Choice::TriPeaks { .. } => (true, 0, 0, tripeaks::PLACES),
            Choice::Pyramid { .. } => (true, 1, 0, pyramid::PLACES),
        };
        let mut piles = Vec::with_capacity(PILES);
        if stock {
            piles.push(Pile::Stock);
        }
        if matches!(self.choice.kind(), Kind::Klondike | Kind::TriPeaks | Kind::Pyramid) {
            piles.push(Pile::Waste);
        }
        piles.extend((0..foundations).map(Pile::Foundation));
        piles.extend((0..cells).map(Pile::Cell));
        piles.extend((0..columns).map(Pile::Column));
        piles
    }

    /// Whether every card that had to go has gone.
    #[must_use]
    pub fn won(&self) -> bool {
        // Columns and cells are all a won table of any kind must have empty;
        // TriPeaks keeps cards in its stock and waste.
        let tableau = &self.len[Pile::Cell(0).index()..];
        let talon = match self.choice.kind() {
            Kind::TriPeaks | Kind::Pyramid => 0,
            _ => self.len(Pile::Stock) + self.len(Pile::Waste),
        };
        talon == 0 && tableau.iter().all(|&len| len == 0)
    }

    /// Why `mv` is not allowed now; none when it is.
    #[must_use]
    pub fn why_not(&self, mv: Move) -> Option<Refusal> {
        self.allows(mv).err()
    }

    fn allows(&self, mv: Move) -> Result<(), Refusal> {
        if self.won() {
            return Err(Refusal::Over);
        }
        match self.choice.kind() {
            Kind::Klondike => klondike::allows(self, mv),
            Kind::Spider => spider::allows(self, mv),
            Kind::FreeCell => freecell::allows(self, mv),
            Kind::TriPeaks => tripeaks::allows(self, mv),
            Kind::Pyramid => pyramid::allows(self, mv),
        }
    }

    /// The top `count` cards of `from`, when they can be taken up at all.
    pub(super) fn held(&self, from: Pile, count: u8) -> Result<&[Card], Refusal> {
        let cards = self.pile(from);
        if count == 0 || usize::from(count) > cards.len() {
            return Err(Refusal::Empty);
        }
        if count > self.len(from) - self.down(from) {
            return Err(Refusal::FaceDown);
        }
        Ok(&cards[cards.len() - usize::from(count)..])
    }

    /// Every move allowed now. The order is by the pile taken from, the count
    /// and the pile put on, then pairs, then the stock, so a move keeps its
    /// number as long as the table stays.
    #[must_use]
    pub fn moves(&self) -> Vec<Move> {
        let piles = self.piles();
        let mut moves = Vec::new();
        for &from in &piles {
            for count in 1..=self.len(from) - self.down(from) {
                moves.extend(
                    piles
                        .iter()
                        .map(|&to| Move::Carry { from, to, count })
                        .filter(|&mv| self.allows(mv).is_ok()),
                );
            }
        }
        if self.choice.kind() == Kind::Pyramid {
            for (at, &a) in piles.iter().enumerate() {
                let pairs = piles[at + 1..].iter().map(|&b| Move::Pair { a, b });
                moves.extend(pairs.filter(|&mv| self.allows(mv).is_ok()));
            }
        }
        if self.allows(Move::Stock).is_ok() {
            moves.push(Move::Stock);
        }
        moves
    }

    /// Plays `mv` and tells what happened.
    ///
    /// # Errors
    ///
    /// Why the move is not allowed; the table is as before.
    pub fn play(&mut self, mv: Move) -> Result<Events, Refusal> {
        self.allows(mv)?;
        let mut events = Events::new();
        self.make(mv, &mut |event| events.push(event));
        Ok(events)
    }

    /// Plays a move that is allowed.
    pub(crate) fn make(&mut self, mv: Move, events: Sink<'_>) {
        match self.choice.kind() {
            Kind::Klondike => klondike::play(self, mv, events),
            Kind::Spider => spider::play(self, mv, events),
            Kind::FreeCell => freecell::play(self, mv, events),
            Kind::TriPeaks => tripeaks::play(self, mv, events),
            Kind::Pyramid => pyramid::play(self, mv, events),
        }
        if self.won() {
            events(Event::Won);
        }
    }

    /// Whether the top `count` cards of `from` can be taken up at all, be it
    /// only to be laid back.
    ///
    /// # Errors
    ///
    /// Why they can't.
    pub fn lifts(&self, from: Pile, count: u8) -> Result<(), Refusal> {
        let mut stays = Err(Refusal::NoSuchMove);
        for to in self.piles().into_iter().filter(|&to| to != from) {
            match self.allows(Move::Carry { from, to, count }) {
                Err(Refusal::NoSuchMove) => {}
                Err(
                    why @ (Refusal::Over
                    | Refusal::Empty
                    | Refusal::FaceDown
                    | Refusal::NotARun
                    | Refusal::Covered),
                ) => stays = Err(why),
                // The cards fit there, or only the place does not.
                _ => return Ok(()),
            }
        }
        stays
    }

    /// The piles that take the top `count` cards of `from`: to show where
    /// cards in the hand can be let go. For a card of the pyramid, its
    /// partners are among them.
    #[must_use]
    pub fn drops(&self, from: Pile, count: u8) -> Vec<Pile> {
        let pyramid = self.choice.kind() == Kind::Pyramid;
        let takes = |&to: &Pile| {
            self.allows(Move::Carry { from, to, count }).is_ok()
                || (pyramid && count == 1 && self.allows(pair(from, to)).is_ok())
        };
        self.piles().into_iter().filter(takes).collect()
    }

    /// Where one click sends the top `count` cards of `from`: to a
    /// foundation, else onto the longest run they extend, else to an empty
    /// place; in TriPeaks to the turned card, and in Pyramid away as a king
    /// or with a partner, the turned card first.
    #[must_use]
    pub fn best_move(&self, from: Pile, count: u8) -> Option<Move> {
        let drops = self.drops(from, count);
        let carry = |to| Move::Carry { from, to, count };
        match self.choice.kind() {
            Kind::TriPeaks => drops.first().map(|&to| carry(to)),
            Kind::Pyramid => {
                if let Some(&to) = drops.iter().find(|&&to| to == Pile::Foundation(0)) {
                    return Some(carry(to));
                }
                let partner = drops.iter().find(|&&to| to == Pile::Waste).or(drops.first())?;
                Some(pair(from, *partner))
            }
            kind => {
                let on_foundation = |pile: &Pile| matches!(pile, Pile::Foundation(_));
                if !on_foundation(&from)
                    && let Some(&to) = drops.iter().find(|to| on_foundation(to))
                {
                    return Some(carry(to));
                }
                let columns = drops.iter().copied().filter(|to| matches!(to, Pile::Column(_)));
                // The length of the run the cards would extend: a card of
                // another suit starts Spider's afresh.
                let first = self.held(from, count).ok()?[0];
                let extends = |to: Pile| match (kind, self.top(to)) {
                    (Kind::Spider, Some(top)) if !spider::fits(top, first) => 0,
                    (Kind::Spider, _) => self.run_of(to, spider::fits),
                    _ => self.run_of(to, klondike::fits),
                };
                let longest = columns
                    .clone()
                    .filter(|&to| self.len(to) > 0)
                    .max_by_key(|&to| (extends(to), std::cmp::Reverse(to)));
                // A whole column to an empty one, and a cell's card to
                // another cell, would change nothing.
                let changes = |to: Pile| match from {
                    Pile::Column(_) => matches!(to, Pile::Cell(_)) || count < self.len(from),
                    Pile::Cell(_) => !matches!(to, Pile::Cell(_)),
                    _ => true,
                };
                let empty = columns
                    .chain(drops.iter().copied().filter(|to| matches!(to, Pile::Cell(_))))
                    .find(|&to| self.len(to) == 0 && changes(to));
                longest.or(empty).map(carry)
            }
        }
    }

    /// Whether every card is open, so that the game finishes by itself.
    fn open(&self) -> bool {
        let face_up = self.down[Pile::Cell(0).index()..].iter().all(|&down| down == 0);
        match self.choice {
            Choice::Klondike { draw, .. } => {
                face_up && (draw == Draw::One || self.len(Pile::Stock) + self.len(Pile::Waste) <= 1)
            }
            Choice::Spider { .. } => face_up && self.len(Pile::Stock) == 0,
            Choice::FreeCell { .. } => true,
            Choice::TriPeaks { .. } | Choice::Pyramid { .. } => false,
        }
    }

    /// The next move of a game that finishes by itself; none while the game
    /// is still the person's to play.
    #[must_use]
    pub fn finishing_move(&self) -> Option<Move> {
        if self.won() || !self.open() {
            return None;
        }
        let mut table = *self;
        let mut first = None;
        for _ in 0..MOST_FINISHING {
            let next = match table.choice.kind() {
                Kind::Klondike => klondike::finishing(&table),
                Kind::Spider => spider::finishing(&table),
                _ => table.foundation_move(),
            }?;
            first.get_or_insert(next);
            table.make(next, &mut |_| {});
            if table.won() {
                return first;
            }
        }
        None
    }

    /// The move of the lowest card that a foundation takes from the top of a
    /// column, a cell or the turned cards.
    pub(super) fn foundation_move(&self) -> Option<Move> {
        self.piles()
            .into_iter()
            .filter(|from| matches!(from, Pile::Column(_) | Pile::Cell(_) | Pile::Waste))
            .filter_map(|from| {
                let card = self.top(from)?;
                let mv = Move::Carry { from, to: Pile::of(card.suit), count: 1 };
                self.allows(mv).is_ok().then_some((card.rank, mv))
            })
            .min_by_key(|&(rank, _)| rank)
            .map(|(_, mv)| mv)
    }

    /// Whether no move is left that changes anything: every table that turning
    /// the stock round, taking cards back from a foundation and moving cards
    /// to and fro lead to has only such moves too.
    #[must_use]
    pub fn stuck(&self) -> bool {
        if self.won() {
            return false;
        }
        let home = self.home();
        let mut idle = vec![*self];
        let mut met = HashSet::from([self.key()]);
        let mut at = 0;
        while let Some(&table) = idle.get(at) {
            at += 1;
            for mv in table.moves() {
                let mut next = table;
                next.make(mv, &mut |_| {});
                if !met.insert(next.key()) {
                    continue;
                }
                let changes = next.home() > home || !next.leads_back(mv, &table);
                if changes || idle.len() >= MOST_IDLE {
                    return false;
                }
                idle.push(next);
            }
        }
        true
    }

    /// The cards on the foundations.
    fn home(&self) -> u8 {
        (0..8).map(|n| self.len(Pile::Foundation(n))).sum()
    }

    /// Whether `mv`, which led here from `before`, can be made good again.
    fn leads_back(&self, mv: Move, before: &Table) -> bool {
        match mv {
            Move::Stock => match self.choice {
                Choice::Klondike { .. } => true,
                Choice::Pyramid { passes } => passes == Passes::Unlimited,
                _ => false,
            },
            Move::Carry { from, to, count } => {
                let back = Move::Carry { from: to, to: from, count };
                let mut again = *self;
                self.allows(back).is_ok() && {
                    again.make(back, &mut |_| {});
                    again.key() == before.key()
                }
            }
            Move::Pair { .. } => false,
        }
    }

    fn key(&self) -> Vec<u8> {
        let mut key = Vec::new();
        self.encode(false, &mut key);
        key
    }

    /// Writes the position, so that two tables of a deal that play alike
    /// write the same: columns and cells in an order of their own, like
    /// cards as one, and in TriPeaks and Pyramid ranks without suits. With
    /// `ring`, one-card Klondike's stock and waste are one round of cards,
    /// wherever it has been turned to. Spider's columns play alike in another
    /// order only once no row is left to be dealt on them.
    pub(crate) fn encode(&self, ring: bool, out: &mut Vec<u8>) {
        let code = |card: &Card| card.suit as u8 * KING + card.rank - ACE + 1;
        match self.choice.kind() {
            Kind::TriPeaks | Kind::Pyramid => {
                let mut places = 0_u32;
                for place in 0..pyramid::PLACES {
                    places |= u32::from(self.len(Pile::Column(place)) > 0) << place;
                }
                out.extend(places.to_le_bytes());
                out.extend([self.len(Pile::Stock), self.len(Pile::Waste)]);
                if let Choice::Pyramid { passes } = self.choice {
                    out.extend(self.pile(Pile::Stock).iter().map(|card| card.rank));
                    out.extend(self.pile(Pile::Waste).iter().map(|card| card.rank));
                    out.extend(passes_left(passes, self.redeals).map(|left| left as u8));
                } else {
                    out.extend(self.top(Pile::Waste).map(|card| card.rank));
                }
                return;
            }
            Kind::Klondike => {
                let draw_one = matches!(self.choice, Choice::Klondike { draw: Draw::One, .. });
                if !(ring && draw_one) {
                    out.push(self.len(Pile::Waste));
                }
                out.extend(self.pile(Pile::Waste).iter().map(code));
                out.extend(self.pile(Pile::Stock).iter().rev().map(code));
                out.push(0);
                out.extend((0..4).map(|n| self.len(Pile::Foundation(n))));
            }
            Kind::FreeCell => {
                out.extend((0..4).map(|n| self.len(Pile::Foundation(n))));
                let mut cells =
                    [0, 1, 2, 3].map(|n| self.top(Pile::Cell(n)).map_or(0, |card| code(&card)));
                cells.sort_unstable();
                out.extend(cells);
            }
            Kind::Spider => out.push(self.len(Pile::Stock)),
        }
        let columns: u8 = match self.choice.kind() {
            Kind::Klondike => klondike::COLUMNS,
            Kind::Spider => spider::COLUMNS,
            _ => freecell::COLUMNS,
        };
        let mut order = [0_u8; 10];
        let order = &mut order[..usize::from(columns)];
        for (n, place) in order.iter_mut().enumerate() {
            *place = n as u8;
        }
        order.sort_unstable_by(|&a, &b| {
            let (a, b) = (Pile::Column(a), Pile::Column(b));
            let cards = |pile| self.pile(pile).iter().map(code);
            self.down(a).cmp(&self.down(b)).then_with(|| cards(a).cmp(cards(b)))
        });
        for &n in order.iter() {
            let pile = Pile::Column(n);
            out.extend([self.len(pile), self.down(pile)]);
            out.extend(self.pile(pile).iter().map(code));
        }
    }
}

/// The pair of two piles, the lower first.
pub(super) fn pair(one: Pile, other: Pile) -> Move {
    Move::Pair { a: one.min(other), b: one.max(other) }
}

/// The times the turned cards may still become the stock; none without end.
pub(super) fn passes_left(passes: Passes, redeals: u32) -> Option<u32> {
    match passes {
        Passes::One => Some(0),
        Passes::Three => Some(2_u32.saturating_sub(redeals)),
        Passes::Unlimited => None,
    }
}
