// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The solver, against a full search and against the clock.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use dukui::Random;
use dukui::time::Date;

use super::{
    Answer, Hint, MOMENT_BUDGET, Stop, Winnable, deal_budget, hint, hint_budget, last_winnable,
    solve, today, winnable,
};
use crate::rules::tests::{cards, lay};
use crate::rules::{
    Card, Cells, Choice, Deal, Draw, History, Kind, Passes, Pile, SUITS, SpiderSuits, Suit, Table,
};

fn choices() -> [Choice; 10] {
    let klondike = |draw| Choice::Klondike { draw, winnable: true, points: true };
    [
        klondike(Draw::One),
        klondike(Draw::Three),
        Choice::Spider { suits: SpiderSuits::One },
        Choice::Spider { suits: SpiderSuits::Two },
        Choice::Spider { suits: SpiderSuits::Four },
        Choice::FreeCell { cells: Cells::Four },
        Choice::FreeCell { cells: Cells::Two },
        Choice::TriPeaks { wrap: true },
        Choice::Pyramid { passes: Passes::Three },
        Choice::Pyramid { passes: Passes::One },
    ]
}

/// Prints, for each choice, what the search says of 200 deals and how long a
/// deal that can be won takes. Run in release, with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement, for a release build"]
fn measure() {
    let stop = AtomicBool::new(false);
    for choice in choices() {
        let (mut won, mut not, mut unknown) = (0, 0, 0);
        let mut times = Vec::new();
        for number in 1..=200 {
            let start = Instant::now();
            match solve(&Table::new(Deal { choice, number }), deal_budget(choice.kind()), &stop) {
                Answer::Won(_) => won += 1,
                Answer::CannotBeWon => not += 1,
                Answer::NotFound => unknown += 1,
            }
            times.push(start.elapsed());
        }
        times.sort();
        let hinted = (1..=200).filter(|&number| {
            let table = Table::new(Deal { choice, number });
            matches!(solve(&table, hint_budget(choice.kind()), &stop), Answer::Won(_))
        });
        eprintln!("{choice:?}\n  a hint from the deal knows a way in {} of 200", hinted.count());
        eprintln!(
            "  of 200: won {won}, cannot {not}, not found {unknown}; a search median {:?} p95 {:?}",
            times[100], times[190]
        );
        // A choice that wins few deals takes minutes to time, and none asks
        // for a deal of it that can be won.
        if won < 40 {
            continue;
        }
        let mut random = Random::from_seed(1);
        let mut deals: Vec<_> = (0..200)
            .map(|_| {
                let start = Instant::now();
                winnable(choice, &mut random, &stop).expect("a deal");
                start.elapsed()
            })
            .collect();
        deals.sort();
        eprintln!(
            "  a deal that can be won: median {:?} p95 {:?} max {:?}",
            deals[100], deals[190], deals[199]
        );
    }
}

static GO: AtomicBool = AtomicBool::new(false);

/// Whether any moves win, by every move there is from every position.
fn all_ways_win(table: &Table) -> Option<bool> {
    // Written out pile by pile, so that it does not share a fault with the
    // form the search tells positions by. With no row left to deal, columns
    // play alike in any order, but those of the peaks and the pyramid.
    let key = |table: &Table| {
        let written = |pile: Pile| {
            let cards = table.pile(pile).iter().map(|card| (card.suit as u8, card.rank));
            (table.down(pile), cards.collect::<Vec<_>>())
        };
        let (mut columns, others): (Vec<Pile>, Vec<Pile>) =
            table.piles().into_iter().partition(|pile| matches!(pile, Pile::Column(_)));
        if !matches!(table.choice().kind(), Kind::TriPeaks | Kind::Pyramid) {
            columns.sort_by_key(|&pile| written(pile));
        }
        let piles: Vec<_> = columns.into_iter().chain(others).map(written).collect();
        (piles, table.seen().passes_left)
    };
    let mut met = HashSet::from([key(table)]);
    let mut waiting = vec![*table];
    while let Some(table) = waiting.pop() {
        if table.won() {
            return Some(true);
        }
        for mv in table.moves() {
            let mut next = table;
            next.play(mv).expect("a listed move");
            if met.insert(key(&next)) {
                waiting.push(next);
            }
        }
        if met.len() > if cfg!(debug_assertions) { 20_000 } else { 100_000 } {
            return None;
        }
    }
    Some(false)
}

/// The cards from ace to `top` of every suit, shuffled.
fn small_deck(top: u8, random: &mut Random) -> Vec<Card> {
    let mut deck: Vec<Card> = SUITS
        .into_iter()
        .flat_map(|suit| (1..=top).map(move |rank| Card { suit, rank, copy: 0 }))
        .collect();
    random.shuffle(&mut deck);
    deck
}

/// A small table of `kind` with some of its cards face down.
fn small(kind: Kind, random: &mut Random) -> Table {
    let choice = match kind {
        Kind::Klondike => Choice::Klondike {
            draw: [Draw::One, Draw::Three][random.below(2) as usize],
            winnable: false,
            points: false,
        },
        Kind::Spider => Choice::Spider { suits: SpiderSuits::Two },
        Kind::FreeCell => Choice::FreeCell { cells: Cells::Two },
        Kind::TriPeaks => Choice::TriPeaks { wrap: random.below(2) == 0 },
        Kind::Pyramid => Choice::Pyramid {
            passes: [Passes::One, Passes::Three, Passes::Unlimited][random.below(3) as usize],
        },
    };
    let mut table = Table::empty(choice);
    match kind {
        Kind::Klondike => {
            let deck = small_deck(4, random);
            table.fill(Pile::Stock, &deck[..4]);
            for (column, cards) in deck[4..].chunks(3).enumerate() {
                table.fill(Pile::Column(column as u8), cards);
                table.set_down(Pile::Column(column as u8), cards.len() as u8 - 1);
            }
        }
        Kind::Spider => {
            // One suit of thirteen in five columns.
            let mut run: Vec<Card> =
                (1..=13).map(|rank| Card { suit: Suit::Spades, rank, copy: 0 }).collect();
            random.shuffle(&mut run);
            for (column, cards) in run.chunks(3).enumerate() {
                table.fill(Pile::Column(column as u8), cards);
                table.set_down(Pile::Column(column as u8), cards.len() as u8 - 1);
            }
        }
        Kind::FreeCell => {
            // Every column holds cards, so that none is free at first.
            for (column, cards) in small_deck(6, random).chunks(3).enumerate() {
                table.fill(Pile::Column(column as u8), cards);
            }
        }
        Kind::TriPeaks | Kind::Pyramid => {
            let deck = small_deck(13, random);
            let (places, stock) = if kind == Kind::TriPeaks { (12, 8) } else { (6, 10) };
            for (place, card) in deck[..places].iter().enumerate() {
                let place = if kind == Kind::TriPeaks { 27 - place } else { place };
                table.fill(Pile::Column(place as u8), &[*card]);
            }
            table.fill(Pile::Stock, &deck[places..places + stock]);
            table.fill(Pile::Waste, &deck[40..41]);
        }
    }
    table
}

#[test]
fn a_game_is_said_lost_only_when_no_way_wins() {
    let tables = if cfg!(debug_assertions) { 20 } else { 100 };
    for kind in crate::rules::KINDS {
        let mut random = Random::from_seed(kind as u64 + 1);
        let (mut winnable, mut lost) = (0, 0);
        for number in 0..tables {
            let table = small(kind, &mut random);
            let Some(truth) = all_ways_win(&table) else { continue };
            match solve(&table, 1 << 18, &GO) {
                Answer::Won(moves) => {
                    assert!(truth, "{kind:?} {number}");
                    let mut played = table;
                    for mv in moves {
                        played.play(mv).expect("a move of the way");
                    }
                    assert!(played.won());
                    winnable += 1;
                }
                Answer::CannotBeWon => {
                    assert!(!truth, "{kind:?} {number} can be won");
                    lost += 1;
                }
                // A beam that put a table aside knows nothing.
                Answer::NotFound => assert_eq!(kind, Kind::Spider, "{number}"),
            }
        }
        eprintln!("{kind:?}: {winnable} won, {lost} lost");
        assert!(winnable > 0, "{kind:?} never won");
        // A small table of FreeCell or Spider is all but always won.
        if !matches!(kind, Kind::FreeCell | Kind::Spider) {
            assert!(lost > 0, "{kind:?} never lost");
        }
    }
}

#[test]
fn spider_is_never_said_lost_while_rows_are_left_to_deal() {
    // The search takes columns in another order for the same position, and a
    // row falls on them in their order. No way is left out once all is dealt.
    let choice = Choice::Spider { suits: SpiderSuits::Four };
    let kings = |n| (Pile::Column(n), "Ks");
    let mut table = lay(choice, &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map(kings));
    assert_eq!(solve(&table, 1 << 18, &GO), Answer::CannotBeWon);
    table.fill(Pile::Stock, &cards("Qs Qs Qs Qs Qs Qs Qs Qs Qs Qs"));
    assert_eq!(solve(&table, 1 << 18, &GO), Answer::NotFound);
}

#[test]
fn a_hint_wins_where_it_can_and_else_says_it_only_looks_sensible() {
    let choice = Choice::FreeCell { cells: Cells::Four };
    let table = lay(choice, &[(Pile::Column(0), "Ah")]);
    let mv =
        crate::rules::Move::Carry { from: Pile::Column(0), to: Pile::of(Suit::Hearts), count: 1 };
    assert_eq!(hint(&table, &GO), Some(Hint { mv, wins: true }));
    // A six of the pyramid with no seven left can never go.
    let pyramid = Choice::Pyramid { passes: Passes::Three };
    let mut table = lay(pyramid, &[(Pile::Column(21), "6s"), (Pile::Column(22), "4s")]);
    table.fill(Pile::Stock, &cards("9d 2c"));
    let sensible = hint(&table, &GO).expect("a move");
    assert!(!sensible.wins);
    assert!(table.why_not(sensible.mv).is_none());
    assert_eq!(solve(&table, MOMENT_BUDGET, &GO), Answer::CannotBeWon);
}

#[test]
fn the_last_moment_to_win_from_is_found_from_the_end_backward() {
    let choice = Choice::TriPeaks { wrap: true };
    let mut random = Random::from_seed(4);
    let mut tried = 0;
    // Each moment is a search, which a debug build takes long over.
    let (deals, enough) = if cfg!(debug_assertions) { (6, 0) } else { (60, 10) };
    for number in 1..=deals {
        let mut history = History::new(Deal { choice, number }).expect("a deal");
        while let Some(&mv) = random.pick(&history.table().moves()) {
            history.play(mv).expect("a listed move");
        }
        let won =
            |moment| matches!(solve(&history.table_at(moment), MOMENT_BUDGET, &GO), Answer::Won(_));
        let latest = (0..=history.at()).rev().find(|&moment| won(moment));
        let found = last_winnable(&history, &GO);
        assert_eq!(found.map(|w| w.moment), latest, "deal {number}");
        if let Some(Winnable { moment, sure: true }) = found
            && moment < history.at()
        {
            let next = solve(&history.table_at(moment + 1), MOMENT_BUDGET, &GO);
            assert_eq!(next, Answer::CannotBeWon, "deal {number}");
        }
        tried += usize::from(latest.is_some_and(|moment| moment < history.at()));
    }
    assert!(tried > enough, "{tried}");
}

#[test]
fn a_deal_said_to_be_winnable_is_won_by_the_search() {
    let choice = Choice::Klondike { draw: Draw::One, winnable: true, points: true };
    let mut random = Random::from_seed(3);
    let deal = winnable(choice, &mut random, &GO).expect("a deal");
    let budget = deal_budget(Kind::Klondike);
    assert!(matches!(solve(&Table::new(deal), budget, &GO), Answer::Won(_)));
}

#[test]
fn the_deal_of_the_day_is_the_same_for_everybody() {
    // 2027-01-04 is FreeCell's turn.
    let day = Date::new(2027, 1, 4).expect("a day");
    let deal = today(day, &GO).expect("a deal");
    assert_eq!(deal.choice, Choice::first(Kind::FreeCell));
    assert_eq!(today(day, &GO), Some(deal));
}

#[test]
fn a_search_stops_as_soon_as_it_is_told_to() {
    let stopped = AtomicBool::new(true);
    let choice = Choice::Spider { suits: SpiderSuits::Four };
    let table = Table::new(Deal { choice, number: 1 });
    assert_eq!(solve(&table, 1 << 20, &stopped), Answer::NotFound);
    assert_eq!(winnable(choice, &mut Random::from_seed(1), &stopped), None);
    for choice in choices() {
        let stop = AtomicBool::new(false);
        let table = Table::new(Deal { choice, number: 8 });
        let (told, ended) = std::thread::scope(|scope| {
            let search = scope.spawn(|| {
                let _ = solve(&table, 1 << 20, &stop);
                Instant::now()
            });
            std::thread::sleep(Duration::from_millis(30));
            let told = Instant::now();
            stop.store(true, Ordering::Relaxed);
            (told, search.join().expect("the search"))
        });
        // The design asks for 5 ms; a busy machine may take longer to run
        // the thread at all. Freeing what the search held counts too.
        let late = ended.saturating_duration_since(told);
        eprintln!("{choice:?}: {late:?}");
        assert!(late < Duration::from_millis(100), "{choice:?}: {late:?}");
    }
}

#[test]
fn a_search_stops_when_the_next_begins_and_when_nobody_waits_for_it() {
    let is_set = |flag: &AtomicBool| flag.load(Ordering::Relaxed);
    let mut stop = Stop::default();
    let first = stop.renew();
    let beside = stop.flag();
    assert!(!is_set(&first) && !is_set(&beside));
    let next = stop.renew();
    assert!(is_set(&first) && is_set(&beside) && !is_set(&next));
    drop(stop);
    assert!(is_set(&next));
}
