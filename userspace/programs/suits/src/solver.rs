// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A depth-first search over the rules of any game, for Klondike's
//! winnable deals and for every game's hints.
//!
//! The search plays moves in place and takes them back with
//! [`Rules::undo`], keeping a table of positions seen by the game's
//! [`Rules::key`] and counting each new position against a budget. A
//! position's branches are the lines of [`Rules::search_moves`], tried best
//! first: a line is worth what `priority` says of its last move, less how
//! far the columns are left from being in order. A card that can go to its
//! foundation without ever being needed in a column goes at once, without
//! branching. The search sees every card, face down or not: it chooses a
//! deal, it does not play one.
//!
//! To keep the search small it never takes a card back from a foundation,
//! never moves a whole column to an empty one, tries only the first of
//! several empty cells or columns, moves part of a face-up run only to
//! free a card for its foundation, and never makes a move that only undoes
//! the last. A deal that can be won only by one of those is reported as
//! having no way through, or is passed over when the budget ends first.
//!
//! Everything here is `Send`, so the play code can run a search on a
//! thread of its own.

use std::cmp::Reverse;
use std::collections::HashSet;

use crate::cards::{Card, Color, Rank, Suit};
use crate::klondike::{Draw, Klondike, Options, Scoring};
use crate::rules::{Done, Effect, Move, Pile, PileId, PileKind, Rules, Table};

/// The positions a search of a Klondike deal may look at before it is
/// passed over.
pub const DEAL_BUDGET: usize = 4_000;

/// The positions a search for a hint may look at.
pub const HINT_BUDGET: usize = 10_000;

/// How many points of priority one pair of cards out of order is worth.
const DISORDER_WEIGHT: i32 = 10;

/// How far the columns are from being in order: for each card, the cards
/// above it in its column that outrank it and so must move before it can,
/// less what is already on the foundations.
fn disorder(table: &Table) -> i32 {
    let mut total = 0;
    for pile in table.of(PileKind::Column) {
        let cards = pile.cards();
        for (place, below) in cards.iter().enumerate() {
            let outranking =
                cards[place + 1..].iter().filter(|above| above.card.rank > below.card.rank).count();
            total += outranking as i32;
        }
    }
    let home: usize = table.of(PileKind::Foundation).iter().map(Pile::len).sum();
    total - 3 * home as i32
}

/// How a search ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// A line of moves, from the position given, that wins.
    Won(Vec<Move>),
    /// Every position the search can reach was looked at and none wins.
    NoWay,
    /// The budget ran out first.
    Unknown,
}

/// What entering a position found.
enum Entered {
    Won,
    Dead,
    OutOfBudget,
    Open(Vec<Vec<Move>>),
}

/// A position being searched: the moves still to try from it, and how long
/// the path was before the move that led to it.
struct Frame {
    lines: Vec<Vec<Move>>,
    next: usize,
    base: usize,
}

/// The state of one search.
struct Search<G> {
    game: G,
    path: Vec<Done>,
    seen: HashSet<u128>,
    budget: usize,
}

impl<G: Rules> Search<G> {
    /// Moves the safe cards home, then settles whether the position is
    /// won, already seen, over budget, or one to try the moves of.
    fn enter(&mut self) -> Entered {
        loop {
            let moves = self.game.legal_moves();
            match moves.iter().copied().find(|&mv| is_safe(self.game.table(), mv)) {
                Some(mv) => self.path.push(self.game.perform(mv)),
                None => break,
            }
        }
        if self.game.is_won() {
            return Entered::Won;
        }
        if !self.seen.insert(self.game.key()) {
            return Entered::Dead;
        }
        if self.seen.len() > self.budget {
            return Entered::OutOfBudget;
        }
        Entered::Open(self.ordered_lines())
    }

    /// The lines the game offers from here without the ones the search
    /// never tries, the best first. A line is worth what its last move is
    /// worth on the table the line before it leaves, less a little for each
    /// move before.
    fn ordered_lines(&mut self) -> Vec<Vec<Move>> {
        let mut scored = Vec::new();
        for line in self.game.search_moves() {
            let Some((&last, before)) = line.split_last() else {
                continue;
            };
            let turns: Vec<Done> = before.iter().map(|&mv| self.game.perform(mv)).collect();
            let points = priority(self.game.table(), last, self.path.last());
            let result = points.map(|_| self.game.perform(last));
            let disorder = result.as_ref().map_or(0, |_| disorder(self.game.table()));
            if let Some(done) = result {
                self.game.undo(&done);
            }
            for done in turns.iter().rev() {
                self.game.undo(done);
            }
            if let Some(points) = points {
                scored.push((points - 10 * before.len() as i32 - DISORDER_WEIGHT * disorder, line));
            }
        }
        // The sort is stable, so lines of equal worth keep the rules' order.
        scored.sort_by_key(|&(points, _)| Reverse(points));
        scored.into_iter().map(|(_, line)| line).collect()
    }

    fn rewind(&mut self, length: usize) {
        while self.path.len() > length {
            if let Some(done) = self.path.pop() {
                self.game.undo(&done);
            }
        }
    }

    fn line(&self) -> Vec<Move> {
        self.path.iter().map(|done| done.mv).collect()
    }
}

/// Searches for a line that wins `game`, looking at no more than `budget`
/// positions.
#[must_use]
pub fn solve<G: Rules>(game: &G, budget: usize) -> Outcome {
    let mut search = Search { game: game.clone(), path: Vec::new(), seen: HashSet::new(), budget };
    let mut frames = Vec::new();
    match search.enter() {
        Entered::Won => return Outcome::Won(search.line()),
        Entered::Dead => return Outcome::NoWay,
        Entered::OutOfBudget => return Outcome::Unknown,
        Entered::Open(lines) => frames.push(Frame { lines, next: 0, base: 0 }),
    }
    while let Some(frame) = frames.last_mut() {
        let Some(line) = frame.lines.get(frame.next).cloned() else {
            let base = frame.base;
            frames.pop();
            search.rewind(base);
            continue;
        };
        frame.next += 1;
        let base = search.path.len();
        for mv in line {
            search.path.push(search.game.perform(mv));
        }
        match search.enter() {
            Entered::Won => return Outcome::Won(search.line()),
            Entered::OutOfBudget => return Outcome::Unknown,
            Entered::Dead => search.rewind(base),
            Entered::Open(lines) => frames.push(Frame { lines, next: 0, base }),
        }
    }
    Outcome::NoWay
}

/// The move to suggest in `game`: the first move of a line that wins within
/// `budget` positions, else the best move by the search's own ordering, else
/// `None` when the game is won or no move is worth making.
#[must_use]
pub fn hint<G: Rules>(game: &G, budget: usize) -> Option<Move> {
    if game.is_won() {
        return None;
    }
    if let Outcome::Won(line) = solve(game, budget) {
        return line.first().copied();
    }
    let mut search = Search { game: game.clone(), path: Vec::new(), seen: HashSet::new(), budget };
    search.ordered_lines().first().and_then(|line| line.first().copied())
}

/// A seed of a Klondike deal that can be won with `draw`: the first of
/// `seed`, `seed + 1` and so on whose shuffle the solver wins within
/// [`DEAL_BUDGET`]. A shuffle whose search runs out of budget is passed
/// over.
#[must_use]
pub fn deal_winnable(seed: u64, draw: Draw) -> u64 {
    let options = Options { draw, scoring: Scoring::None };
    let mut candidate = seed;
    while !matches!(solve(&Klondike::new(candidate, options), DEAL_BUDGET), Outcome::Won(_)) {
        candidate = candidate.wrapping_add(1);
    }
    candidate
}

/// Whether `mv` sends a card to its foundation and no card of the table
/// can need it back: an ace or a two, or a card of which both suits of the
/// other color are already built up to the rank under it.
fn is_safe(table: &Table, mv: Move) -> bool {
    let Move::Carry { from, to, count: 1 } = mv else {
        return false;
    };
    if to.kind != PileKind::Foundation || from.kind == PileKind::Foundation {
        return false;
    }
    let Some(card) = table.pile(from).top().map(|slot| slot.card) else {
        return false;
    };
    // Pyramid's one foundation is its discard pile, and taking a free king
    // there never costs anything.
    if table.of(PileKind::Foundation).len() != 4 {
        return card.rank == Rank::King;
    }
    let rank = usize::from(card.rank.number());
    let other_color = if card.color() == Color::Red { Color::Black } else { Color::Red };
    rank <= 2
        || Suit::ALL.iter().filter(|suit| suit.color() == other_color).all(|suit| {
            table.pile(PileId::new(PileKind::Foundation, suit.index() as u8)).len() + 1 >= rank
        })
}

/// Whether `card` is the next one its suit's foundation takes, in a game
/// with a foundation for each suit.
fn goes_home(table: &Table, card: Card) -> bool {
    let foundations = table.of(PileKind::Foundation);
    foundations.len() == 4
        && foundations[card.suit.index()].len() + 1 == usize::from(card.rank.number())
}

/// How good `mv` looks, or `None` for a move the search leaves out.
fn priority(table: &Table, mv: Move, last: Option<&Done>) -> Option<i32> {
    let Move::Carry { from, to, count } = mv else {
        return Some(match mv {
            Move::Stock => -500,
            _ => 1000,
        });
    };
    if from.kind == PileKind::Foundation {
        return None;
    }
    let count = usize::from(count);
    let source = table.pile(from);
    let target = table.pile(to);
    let spare_place = matches!(to.kind, PileKind::Cell | PileKind::Column)
        && target.is_empty()
        && table.of(to.kind).iter().any(|pile| pile.is_empty() && pile.id().number < to.number);
    let whole_column = from.kind == PileKind::Column && count == source.len();
    if spare_place || (to.kind == PileKind::Column && target.is_empty() && whole_column) {
        return None;
    }
    let klondike = !table.of(PileKind::Waste).is_empty();
    if klondike && from.kind == PileKind::Column && to.kind == PileKind::Column {
        // Part of a face-up run moves only to let the card under it go
        // home; otherwise the whole run moves, or nothing is gained.
        let uncovered =
            source.cards().len().checked_sub(count + 1).map(|place| source.cards()[place]);
        if count < source.up_count() && !uncovered.is_some_and(|slot| goes_home(table, slot.card)) {
            return None;
        }
    }
    if let Some(Done {
        mv: Move::Carry { from: back_to, to: back_from, count: moved },
        effect,
        ..
    }) = last
    {
        let plain =
            matches!(effect, Effect::Carried { turned: false, runs_off } if runs_off.is_empty());
        if plain && *back_to == to && *back_from == from && usize::from(*moved) == count {
            return None;
        }
    }
    let bottom = source.cards()[source.len() - count].card;
    let mut points = 0;
    if to.kind == PileKind::Foundation {
        points += 1000;
    }
    if source.len() > count && !source.cards()[source.len() - count - 1].up {
        points += 500;
    }
    let uncovered = source.len().checked_sub(count + 1).map(|place| source.cards()[place]);
    if from.kind == PileKind::Column
        && uncovered.is_some_and(|slot| slot.up && goes_home(table, slot.card))
    {
        points += 400;
    }
    if whole_column {
        points += 100;
    }
    if matches!(from.kind, PileKind::Waste | PileKind::Cell) {
        points += 200;
    }
    if to.kind == PileKind::Cell {
        points -= 300;
    }
    if target.top().is_some_and(|top| top.card.suit == bottom.suit) {
        points += 150;
    }
    if to.kind == PileKind::Column && target.is_empty() {
        points -= 100;
    }
    Some(points)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::cards::SuitCount;
    use crate::freecell::{Cells, FreeCell};
    use crate::pyramid::{self, Passes, Pyramid};
    use crate::rules::{PileId, Status};
    use crate::spider::Spider;
    use crate::testing::{column, run_to, table};
    use crate::tripeaks::{self, TriPeaks};

    const UNSCORED: Options = Options { draw: Draw::One, scoring: Scoring::None };

    fn klondike(stock: &str, foundations: [&str; 4], columns: &[&str]) -> Klondike {
        let mut spec = vec![(PileKind::Stock, stock), (PileKind::Waste, "")];
        spec.extend(foundations.iter().map(|cards| (PileKind::Foundation, *cards)));
        spec.extend(columns.iter().map(|cards| (PileKind::Column, *cards)));
        Klondike::from_table(table(&spec), UNSCORED)
    }

    /// Plays `line` on a copy of `game` and tells whether it ends won.
    fn wins_by<G: Rules>(game: &G, line: &[Move]) -> bool {
        let mut played = game.clone();
        line.iter().all(|&mv| played.play(mv).is_ok()) && played.status() == Status::Won
    }

    #[test]
    fn a_deal_that_needs_a_move_before_the_cards_go_home_is_won() {
        let spades = run_to('S', 9);
        let hearts = run_to('H', 12);
        let game = klondike(
            "",
            [&spades, &hearts, &run_to('D', 13), &run_to('C', 13)],
            &["KS TS", "JS QS", "KH"],
        );
        let Outcome::Won(line) = solve(&game, 1000) else {
            panic!("the deal has a way through");
        };
        assert!(line.contains(&Move::Carry { from: column(1), to: column(2), count: 1 }));
        assert!(wins_by(&game, &line));
    }

    #[test]
    fn a_deal_with_no_move_that_helps_has_no_way_through() {
        let game = klondike(
            "",
            [&run_to('S', 9), &run_to('H', 13), &run_to('D', 13), &run_to('C', 13)],
            &["KS TS", "JS QS"],
        );
        assert_eq!(solve(&game, 1000), Outcome::NoWay);
    }

    #[test]
    fn a_deal_whose_moves_only_go_round_in_a_circle_has_no_way_through() {
        // Two cards in the stock can be turned and put back for ever, and
        // nothing on the table can use either.
        let game = klondike(
            "~5D ~6H",
            [&run_to('S', 9), &run_to('H', 13), &run_to('D', 13), &run_to('C', 13)],
            &["KS TS", "JS QS"],
        );
        assert_eq!(solve(&game, 1000), Outcome::NoWay);
    }

    #[test]
    fn a_move_that_only_undoes_the_last_is_left_out() {
        let mut spec = vec![(PileKind::Foundation, ""); 4];
        spec.extend([(PileKind::Cell, ""); 4]);
        spec.extend([(PileKind::Column, "9C 8H"), (PileKind::Column, "9S")]);
        let mut game = FreeCell::from_table(table(&spec));
        let out = Move::Carry { from: column(0), to: column(1), count: 1 };
        let back = Move::Carry { from: column(1), to: column(0), count: 1 };
        assert!(priority(game.table(), out, None).is_some());
        let done = game.play(out).unwrap();
        assert!(priority(game.table(), back, None).is_some());
        assert_eq!(priority(game.table(), back, Some(&done)), None);
    }

    #[test]
    fn a_search_over_its_budget_is_unknown() {
        let game = Klondike::new(3, UNSCORED);
        assert_eq!(solve(&game, 0), Outcome::Unknown);
    }

    #[test]
    fn a_won_game_has_a_line_of_no_moves_and_no_hint() {
        let game = klondike(
            "",
            [&run_to('S', 13), &run_to('H', 13), &run_to('D', 13), &run_to('C', 13)],
            &[],
        );
        assert_eq!(solve(&game, 10), Outcome::Won(Vec::new()));
        assert_eq!(hint(&game, 10), None);
    }

    #[test]
    fn a_hint_one_move_from_a_win_is_that_move() {
        let game = klondike(
            "",
            [&run_to('S', 12), &run_to('H', 13), &run_to('D', 13), &run_to('C', 13)],
            &["KS"],
        );
        let last =
            Move::Carry { from: column(0), to: PileId::new(PileKind::Foundation, 0), count: 1 };
        assert_eq!(hint(&game, 100), Some(last));
        assert_eq!(hint(&game, 0), Some(last));
    }

    #[test]
    fn a_hint_in_a_position_the_search_cannot_settle_is_the_best_ordered_move() {
        let game = klondike("", [&run_to('S', 1), "", "", ""], &["3H 2S", "9D", "7C 6D"]);
        let Some(Move::Carry { to, .. }) = hint(&game, 0) else {
            panic!("a card can go home");
        };
        assert_eq!(to.kind, PileKind::Foundation);
    }

    #[test]
    fn a_hint_in_a_game_with_no_move_is_none() {
        let game = klondike(
            "",
            [&run_to('S', 9), &run_to('H', 13), &run_to('D', 13), &run_to('C', 13)],
            &["KS TS", "JS QS"],
        );
        let stuck = {
            let mut stuck = game;
            stuck
                .play(Move::Carry {
                    from: column(0),
                    to: PileId::new(PileKind::Foundation, 0),
                    count: 1,
                })
                .unwrap();
            stuck
        };
        assert_eq!(hint(&stuck, 100), None);
    }

    #[test]
    fn every_winnable_deal_given_is_won_again_by_replaying_its_line() {
        for (draw, seeds) in [(Draw::One, 12), (Draw::Three, 8)] {
            for seed in 0..seeds {
                let dealt = deal_winnable(seed, draw);
                assert!(dealt >= seed);
                let game = Klondike::new(dealt, Options { draw, scoring: Scoring::Standard });
                let Outcome::Won(line) = solve(&game, DEAL_BUDGET) else {
                    panic!("seed {dealt} was given as winnable");
                };
                assert!(wins_by(&game, &line), "seed {dealt} line fails to replay");
            }
        }
    }

    #[test]
    fn a_deal_wanted_twice_from_one_seed_is_the_same() {
        assert_eq!(deal_winnable(40, Draw::One), deal_winnable(40, Draw::One));
    }

    #[test]
    fn freecell_deals_are_won_by_their_lines_and_every_deal_gets_a_legal_hint() {
        let mut won = 0;
        for number in 1..=8 {
            let game = FreeCell::new(number, Cells::Four).unwrap();
            if let Outcome::Won(line) = solve(&game, 3000) {
                assert!(wins_by(&game, &line), "deal {number}");
                won += 1;
            }
            let hinted = hint(&game, 100).unwrap();
            assert!(game.allows(hinted));
        }
        assert!(won >= 1, "no deal of 8 was solved");
    }

    #[test]
    fn spider_hints_are_legal_moves() {
        for suits in [SuitCount::One, SuitCount::Two, SuitCount::Four] {
            let game = Spider::new(5, suits);
            let hinted = hint(&game, 2000).unwrap();
            assert!(game.allows(hinted));
        }
    }

    #[test]
    fn a_spider_deal_of_one_suit_is_won_by_its_line_when_the_search_finds_one() {
        let game = Spider::new(1, SuitCount::One);
        if let Outcome::Won(line) = solve(&game, 50_000) {
            assert!(wins_by(&game, &line));
        }
    }

    #[test]
    fn tripeaks_and_pyramid_hints_are_legal_moves_and_a_won_line_replays() {
        let peaks = TriPeaks::new(3, tripeaks::Options { wrap: true });
        let hinted = hint(&peaks, 2000).unwrap();
        assert!(peaks.allows(hinted));
        let pyramid = Pyramid::new(3, pyramid::Options { passes: Passes::Three });
        let hinted = hint(&pyramid, 2000).unwrap();
        assert!(pyramid.allows(hinted));
        let mut line_found = 0;
        for seed in 0..40 {
            let game = Pyramid::new(seed, pyramid::Options { passes: Passes::Unlimited });
            if let Outcome::Won(line) = solve(&game, 3000) {
                assert!(wins_by(&game, &line), "seed {seed}");
                line_found += 1;
            }
        }
        for seed in 0..40 {
            let game = TriPeaks::new(seed, tripeaks::Options { wrap: true });
            if let Outcome::Won(line) = solve(&game, 3000) {
                assert!(wins_by(&game, &line), "seed {seed}");
                line_found += 1;
            }
        }
        assert!(line_found > 0, "the search wins some deals of these games");
    }

    #[test]
    fn a_pyramid_with_one_pair_left_is_won_by_taking_it() {
        let mut spec =
            vec![(PileKind::Stock, ""), (PileKind::Waste, ""), (PileKind::Foundation, "")];
        spec.extend((0..28).map(|index| {
            (
                PileKind::Column,
                if index == 26 {
                    "6S"
                } else if index == 27 {
                    "7D"
                } else {
                    ""
                },
            )
        }));
        let game = Pyramid::from_table(table(&spec), pyramid::Options { passes: Passes::One });
        let line = match solve(&game, 100) {
            Outcome::Won(line) => line,
            other => panic!("{other:?}"),
        };
        assert_eq!(line.len(), 1);
        assert!(matches!(line[0], Move::Pair { .. }));
        assert_eq!(hint(&game, 100), Some(line[0]));
    }

    #[test]
    fn a_free_king_of_pyramid_goes_at_once_without_branching() {
        let mut spec =
            vec![(PileKind::Stock, ""), (PileKind::Waste, ""), (PileKind::Foundation, "")];
        spec.extend((0..28).map(|index| (PileKind::Column, if index == 27 { "KH" } else { "" })));
        let game = Pyramid::from_table(table(&spec), pyramid::Options { passes: Passes::One });
        assert!(matches!(solve(&game, 10), Outcome::Won(line) if line.len() == 1));
    }

    #[test]
    fn games_can_be_searched_on_a_thread_of_their_own() {
        let game = Klondike::new(2, UNSCORED);
        let outcome = std::thread::spawn(move || solve(&game, 10)).join().unwrap();
        assert!(matches!(outcome, Outcome::Unknown | Outcome::Won(_) | Outcome::NoWay));
    }

    /// Measures `deal_winnable` over 300 seeds for each draw and prints
    /// the slowest deal, the mean and the share of shuffles whose search
    /// ran out of budget. Run with
    /// `cargo test -p suits how_long_winnable_deals_take -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn how_long_winnable_deals_take() {
        for draw in [Draw::One, Draw::Three] {
            let options = Options { draw, scoring: Scoring::None };
            let mut slowest = Duration::ZERO;
            let mut total = Duration::ZERO;
            let mut passed_over = 0;
            let mut no_way = 0;
            for seed in 0..300 {
                let started = Instant::now();
                let dealt = deal_winnable(seed * 1000, draw);
                let elapsed = started.elapsed();
                slowest = slowest.max(elapsed);
                total += elapsed;
                for shuffle in seed * 1000..dealt {
                    match solve(&Klondike::new(shuffle, options), DEAL_BUDGET) {
                        Outcome::Unknown => passed_over += 1,
                        _ => no_way += 1,
                    }
                }
            }
            let tried = passed_over + no_way + 300;
            eprintln!(
                "{draw:?}: mean {:?}, slowest {slowest:?}, passed over {passed_over} of {tried} shuffles tried, no way {no_way}",
                total / 300
            );
        }
    }
}
