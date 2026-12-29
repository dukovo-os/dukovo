// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words for the cards: what a card, a pile and a move are called, why
//! something is not allowed, and how a table stands. The strip, a screen
//! reader and an AI client all say these, and they are made from [`Seen`]
//! alone.

use dukui::prelude::*;
use dukui::stored::SetAside;

use crate::kept::Results;
use crate::rules::Choice;
use crate::rules::{Card, Draw, Kind, Move, Pile, Refusal, Seen, SeenPile, Suit};

fn suit(suit: Suit) -> &'static str {
    match suit {
        Suit::Spades => "spades",
        Suit::Hearts => "hearts",
        Suit::Diamonds => "diamonds",
        Suit::Clubs => "clubs",
    }
}

/// What `card` is called: "Six of hearts".
pub(crate) fn card(card: Card) -> Text {
    t!("card", rank = card.rank, suit = suit(card.suit))
}

/// The same inside a sentence: "six of hearts".
pub(crate) fn card_within(card: Card) -> Text {
    t!("card-within", rank = card.rank, suit = suit(card.suit))
}

/// What `pile` is called in a game of `kind`: "fourth pile".
pub(crate) fn pile(pile: Pile, kind: Kind) -> Text {
    let peaks = matches!(kind, Kind::TriPeaks | Kind::Pyramid);
    match pile {
        Pile::Stock => t!("pile-stock"),
        Pile::Waste => t!("pile-waste"),
        Pile::Foundation(_) if peaks => t!("pile-away"),
        Pile::Foundation(number) if kind == Kind::Spider => {
            t!("pile-run", number = u32::from(number) + 1)
        }
        Pile::Foundation(0) => t!("pile-foundation", suit = suit(Suit::Spades)),
        Pile::Foundation(1) => t!("pile-foundation", suit = suit(Suit::Hearts)),
        Pile::Foundation(2) => t!("pile-foundation", suit = suit(Suit::Diamonds)),
        Pile::Foundation(_) => t!("pile-foundation", suit = suit(Suit::Clubs)),
        Pile::Cell(number) => t!("pile-cell", number = u32::from(number) + 1),
        Pile::Column(number) if peaks => {
            let (row, place) = row_and_place(kind, number);
            t!("pile-place", row = row, place = place)
        }
        Pile::Column(number) => t!("pile-column", number = u32::from(number) + 1),
    }
}

/// The row of a place of the peaks or the pyramid and its place in it, both
/// from 1.
pub(crate) fn row_and_place(kind: Kind, number: u8) -> (u32, u32) {
    let firsts: &[u8] =
        if kind == Kind::TriPeaks { &[0, 3, 9, 18] } else { &[0, 1, 3, 6, 10, 15, 21] };
    let row = firsts.iter().rposition(|&first| first <= number).unwrap_or(0);
    (row as u32 + 1, u32::from(number - firsts[row]) + 1)
}

/// The card on top of `pile`, if its face shows.
fn top(seen: &Seen, pile: Pile) -> Option<Card> {
    seen.pile(pile)?.cards.last().copied()
}

/// The first of the top `count` cards of `pile`.
pub(crate) fn first_of(seen: &Seen, pile: Pile, count: u8) -> Option<Card> {
    let cards = &seen.pile(pile)?.cards;
    cards.get(cards.len().checked_sub(count.into())?).copied()
}

/// What `mv` does on the table `seen`: "Six of hearts to the fourth pile".
pub(crate) fn shown_move(mv: Move, seen: &Seen) -> Text {
    let kind = seen.choice.kind();
    match mv {
        Move::Stock => stock(seen),
        Move::Pair { a, b } => match (top(seen, a), top(seen, b)) {
            (Some(one), Some(other)) => {
                t!("move-pair", card = card(one), other = card_within(other))
            }
            _ => t!("move-unseen"),
        },
        Move::Carry { from, to, count } => match first_of(seen, from, count) {
            None => t!("move-unseen"),
            Some(first) if kind == Kind::Pyramid => t!("move-away", card = card(first)),
            Some(first) => t!(
                "move-carry",
                card = card(first),
                more = count - 1,
                from = pile(from, kind),
                to = pile(to, kind)
            ),
        },
    }
}

/// What a press on the stock does now.
pub(crate) fn stock(seen: &Seen) -> Text {
    let is_empty = seen.pile(Pile::Stock).is_none_or(|stock| stock.hidden == 0);
    match seen.choice {
        Choice::Spider { .. } => t!("move-row"),
        _ if is_empty => t!("move-turn-over"),
        Choice::Klondike { draw: Draw::Three, .. } => t!("move-turn-three"),
        _ => t!("move-turn-one"),
    }
}

/// Why a move is not allowed.
pub(crate) fn refusal(why: Refusal, kind: Kind) -> Text {
    match why {
        Refusal::NoSuchMove => t!("why-no-such-move"),
        Refusal::Over => t!("why-over"),
        Refusal::Empty => t!("why-empty"),
        Refusal::FaceDown => t!("why-face-down"),
        Refusal::NotARun if kind == Kind::Spider => t!("why-not-a-run-suit"),
        Refusal::NotARun => t!("why-not-a-run"),
        Refusal::WrongColor => t!("why-wrong-color"),
        Refusal::WrongRank => t!("why-wrong-rank"),
        Refusal::OnlyKing => t!("why-only-king"),
        Refusal::NotNextUp => t!("why-not-next-up"),
        Refusal::CellTaken => t!("why-cell-taken"),
        Refusal::TooMany { room } => t!("why-too-many", room = room),
        Refusal::EmptyColumn => t!("why-empty-column"),
        Refusal::StockEmpty => t!("why-stock-empty"),
        Refusal::Covered => t!("why-covered"),
        Refusal::NotAdjacent => t!("why-not-adjacent"),
        Refusal::NotThirteen => t!("why-not-thirteen"),
        Refusal::TooLong => t!("why-too-long"),
    }
}

/// What the card at place `at` of a pile's shown ones is, and where: "Six of
/// hearts, on seven of spades, fourth pile".
pub(crate) fn placed(lies: &SeenPile, at: usize, kind: Kind) -> Text {
    let Some(&shown) = lies.cards.get(at) else { return t!("face-down") };
    let place = pile(lies.pile, kind);
    let fans = matches!(lies.pile, Pile::Column(_));
    match at.checked_sub(1).and_then(|under| lies.cards.get(under)) {
        Some(&under) if fans => {
            t!("card-on", card = card(shown), under = card_within(under), pile = place)
        }
        _ if lies.covered => t!("card-covered", card = card(shown), pile = place),
        _ => t!("card-at", card = card(shown), pile = place),
    }
}

/// How many cards of a pile lie face down: "Three face down, fourth pile".
pub(crate) fn face_down(lies: &SeenPile, kind: Kind) -> Text {
    t!("face-down-at", count = lies.hidden, pile = pile(lies.pile, kind))
}

/// An empty place: "Empty, fourth pile".
pub(crate) fn empty(lies: Pile, kind: Kind) -> Text {
    t!("empty-at", pile = pile(lies, kind))
}

/// What a pile holds, for a client: "Fourth pile: 2 face down, seven of
/// spades, six of hearts".
pub(crate) fn holds(lies: &SeenPile, kind: Kind) -> Text {
    let name = pile(lies.pile, kind);
    if lies.cards.is_empty() && lies.hidden == 0 {
        return t!("holds-nothing", pile = name);
    }
    let down = (lies.hidden > 0).then(|| t!("some-face-down", count = lies.hidden));
    let cards = down.into_iter().chain(lies.cards.iter().map(|&card| card_within(card)));
    let cards = format::list(cards.map(|text| format::in_words(&text)).collect::<Vec<_>>());
    if lies.covered {
        t!("holds-covered", pile = name, cards = cards)
    } else {
        t!("holds", pile = name, cards = cards)
    }
}

/// How the game stands, in one sentence for each thing that counts.
pub(crate) fn standing(seen: &Seen, moves: usize) -> Vec<Text> {
    let mut says = vec![t!("say-moves", moves = moves)];
    if let Some(points) = seen.points {
        says.push(t!("say-points", points = points));
    }
    match seen.choice {
        Choice::Spider { .. } => says.push(t!("say-runs", runs = seen.runs)),
        _ if !seen.won => says.push(t!("say-left", left = seen.left)),
        _ => {}
    }
    if let Some(left) = seen.passes_left {
        says.push(t!("say-passes", left = left));
    }
    if seen.won {
        says.push(t!("say-won"));
    }
    says
}

/// What happened to a damaged file, and what it held.
pub(crate) fn aside(aside: &SetAside) -> [Text; 2] {
    let what =
        if aside.holds::<Results>() { t!("say-aside-results") } else { t!("say-aside-games") };
    let file = aside.name.clone();
    let about = if aside.yesterday {
        t!("say-aside-yesterday", file = file)
    } else {
        t!("say-aside-file", file = file)
    };
    [what, about]
}
