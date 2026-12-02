// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words the screen reader hears (the design's Accessibility
//! section), and the numbers the window writes.
//!
//! The cursor reads its pile and top card, "Column 3, 7 of hearts, 4
//! cards, 2 face down". A card face down is never named: every function
//! here names a card only after seeing that it is face up, so that a
//! reader never learns what the player does not know. Moves are said as
//! the move and anything it turned over, hints as the move to make.

use std::collections::HashMap;

use crate::cards::{Card, Rank, Suit};
use crate::klondike::{Draw, Scoring};
use crate::records::Stat;
use crate::rules::{Move, Pile, PileId, PileKind, Slot, Table};
use crate::session::{Deal, Kind};

/// `number` written with a comma between thousands: 12,480.
#[must_use]
pub fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let mut written = String::with_capacity(digits.len() + digits.len() / 3);
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            written.push(',');
        }
        written.push(digit);
    }
    written
}

/// `seconds` as minutes and seconds: 4:12, or 1:02:09 past an hour.
#[must_use]
pub fn clock(seconds: u32) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// `seconds` said as a length of time: "4 minutes 12 seconds".
#[must_use]
pub fn duration(seconds: u32) -> String {
    let (minutes, seconds) = (seconds / 60, seconds % 60);
    let part =
        |count: u32, unit: &str| format!("{count} {unit}{}", if count == 1 { "" } else { "s" });
    match (minutes, seconds) {
        (0, seconds) => part(seconds, "second"),
        (minutes, 0) => part(minutes, "minute"),
        (minutes, seconds) => format!("{} {}", part(minutes, "minute"), part(seconds, "second")),
    }
}

/// The rank's name as it stands in a sentence.
fn rank_name(rank: Rank) -> String {
    match rank.number() {
        1 => "ace".to_owned(),
        11 => "jack".to_owned(),
        12 => "queen".to_owned(),
        13 => "king".to_owned(),
        number => number.to_string(),
    }
}

/// The suit's name, plural.
#[must_use]
pub fn suit_name(suit: Suit) -> &'static str {
    match suit {
        Suit::Spades => "spades",
        Suit::Hearts => "hearts",
        Suit::Diamonds => "diamonds",
        Suit::Clubs => "clubs",
    }
}

/// The card as it stands in a sentence: "7 of hearts".
#[must_use]
pub fn card_name(card: Card) -> String {
    format!("{} of {}", rank_name(card.rank), suit_name(card.suit))
}

/// `words` with a capital first letter.
#[must_use]
pub fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

fn plural(count: usize, one: &str) -> String {
    format!("{count} {one}{}", if count == 1 { "" } else { "s" })
}

/// The name of a pile in `kind`'s game: "Column 3", "Cell 2", "Waste".
#[must_use]
pub fn pile_name(kind: Kind, id: PileId) -> String {
    let number = usize::from(id.number) + 1;
    match id.kind {
        PileKind::Stock => "Stock".to_owned(),
        PileKind::Waste => "Waste".to_owned(),
        PileKind::Foundation if kind == Kind::Spider => format!("Run place {number}"),
        PileKind::Foundation => format!("Foundation {number}"),
        PileKind::Cell => format!("Cell {number}"),
        PileKind::Column => format!("Column {number}"),
        PileKind::Clock => match id.number {
            12 => "Kings pile in the middle".to_owned(),
            at => {
                let rank = Rank::from_number(at + 1).map_or_else(String::new, rank_name);
                format!("{} pile at {number} o'clock", capital(&rank))
            }
        },
    }
}

/// What the cursor on `pile`, taking `depth` cards, says: the pile, the
/// card it is on and how many cards it holds.
#[must_use]
pub fn cursor(kind: Kind, pile: &Pile, depth: usize) -> String {
    format!("{}, {}", pile_name(kind, pile.id()), cursor_value(pile, depth))
}

/// What the cursor says of `pile` after its name, taking `depth` cards:
/// the card it is on and how many cards the pile holds. The reader's
/// tree gives it as the pile's value, so that the reader says it as the
/// cursor moves.
#[must_use]
pub fn cursor_value(pile: &Pile, depth: usize) -> String {
    let cards = pile.cards();
    let Some(top) = cards.last() else { return "empty".to_owned() };
    let down = cards.len() - pile.up_count();
    let count = plural(cards.len(), "card");
    let held = if top.up {
        let at = cards.len().saturating_sub(depth.max(1));
        let first = cards.get(at).filter(|slot| slot.up).unwrap_or(top);
        let named = card_name(first.card);
        if depth > 1 { format!("{named}, taking {depth} cards") } else { named }
    } else {
        String::new()
    };
    let mut said = Vec::new();
    if !held.is_empty() {
        said.push(held);
    }
    said.push(count);
    if down > 0 && top.up {
        said.push(format!("{down} face down"));
    } else if down > 0 {
        said.push(format!("{down} face down, none face up"));
    }
    said.join(", ")
}

/// What picking cards up says: what is held and how many places take it.
#[must_use]
pub fn picked_up(held: &[Slot], places: usize) -> String {
    let what = match held {
        [] => "nothing".to_owned(),
        [one] => format!("the {}", card_name(one.card)),
        [first, ..] => format!("{} cards from the {}", held.len(), card_name(first.card)),
    };
    let takes = match places {
        0 => "no place takes it".to_owned(),
        1 => "1 place takes it".to_owned(),
        _ => format!("{places} places take it"),
    };
    format!("Holding {what}, {takes}")
}

/// The cards `table`'s pile `id` holds, as the words for what a move of
/// `count` cards from its top moves.
fn moved_cards(table: &Table, id: PileId, count: usize) -> String {
    let cards = table.get(id).map_or(&[][..], Pile::cards);
    let Some(first) = cards.len().checked_sub(count).and_then(|at| cards.get(at)) else {
        return "cards".to_owned();
    };
    if count == 1 {
        format!("the {}", card_name(first.card))
    } else {
        format!("{count} cards from the {}", card_name(first.card))
    }
}

/// What a card the move turned face up is called, for every card face up
/// in `after` that was face down in `before`.
fn turned_cards(before: &Table, after: &Table) -> Vec<Card> {
    let was: HashMap<Card, bool> = before
        .piles()
        .iter()
        .flat_map(|pile| pile.cards().iter().map(|slot| (slot.card, slot.up)))
        .collect();
    let mut turned = Vec::new();
    for pile in after.piles() {
        for slot in pile.cards() {
            if slot.up && was.get(&slot.card) == Some(&false) {
                turned.push(slot.card);
            }
        }
    }
    turned
}

/// The words of the place a card goes to, which is a pile of `before`.
fn goes_to(kind: Kind, before: &Table, to: PileId) -> String {
    match before.get(to).and_then(Pile::top) {
        Some(top) if top.up && to.kind != PileKind::Foundation => {
            format!("onto the {}", card_name(top.card))
        }
        _ => match to.kind {
            PileKind::Foundation => "to the foundation".to_owned(),
            PileKind::Cell => "to a free cell".to_owned(),
            PileKind::Column => "to an empty column".to_owned(),
            _ => format!("to {}", pile_name(kind, to).to_lowercase()),
        },
    }
}

/// What a move says once it is done: the move, what it turned over and a
/// run it made.
#[must_use]
pub fn move_done(kind: Kind, before: &Table, after: &Table, mv: Move) -> String {
    let mut said = match mv {
        Move::Carry { from, to, count } => {
            format!(
                "Moved {} {}",
                moved_cards(before, from, usize::from(count)),
                goes_to(kind, before, to)
            )
        }
        Move::Stock => match kind {
            Kind::Spider => "Dealt a row".to_owned(),
            _ if before.of(PileKind::Stock).iter().all(Pile::is_empty) => {
                "Turned the waste back into the stock".to_owned()
            }
            _ => {
                let top = after.of(PileKind::Waste).iter().find_map(Pile::top);
                top.filter(|slot| slot.up).map_or_else(
                    || "Turned the stock".to_owned(),
                    |slot| format!("Turned the stock, the {} is up", card_name(slot.card)),
                )
            }
        },
        Move::Turn => match turned_cards(before, after).first() {
            Some(&card) => format!("Turned the {}", card_name(card)),
            None => "Turned a card".to_owned(),
        },
    };
    if let Move::Carry { .. } = mv {
        let turned = turned_cards(before, after);
        if let Some(&card) = turned.first() {
            said.push_str(&format!(", turned the {}", card_name(card)));
        }
    }
    let runs = |table: &Table| {
        table.of(PileKind::Foundation).iter().filter(|pile| !pile.is_empty()).count()
    };
    if kind == Kind::Spider && runs(after) > runs(before) {
        said.push_str(", and made a run");
    }
    said
}

/// What a hint says: the move to make.
#[must_use]
pub fn hint(kind: Kind, table: &Table, mv: Move) -> String {
    match mv {
        Move::Carry { from, to, count } => format!(
            "Move {} {}",
            moved_cards(table, from, usize::from(count)),
            goes_to(kind, table, to)
        ),
        Move::Stock if kind == Kind::Spider => "Deal a row".to_owned(),
        Move::Stock => "Turn the stock".to_owned(),
        Move::Turn => "Turn the next card".to_owned(),
    }
}

/// What F says: how far each suit is built.
#[must_use]
pub fn foundations(kind: Kind, table: &Table) -> String {
    let piles = table.of(PileKind::Foundation);
    match kind {
        Kind::Spider => {
            let runs = piles.iter().filter(|pile| !pile.is_empty()).count();
            format!("{} of {} made", plural(runs, "run"), piles.len())
        }
        Kind::Clock => {
            let kings = table.of(PileKind::Clock).last().map_or(0, Pile::up_count);
            format!("{kings} of 4 kings turned")
        }
        _ => Suit::ALL
            .iter()
            .map(|&suit| {
                let built = piles.iter().filter_map(Pile::top).find(|top| top.card.suit == suit);
                match built {
                    Some(top) => format!("{} to {}", suit_name(suit), rank_name(top.card.rank)),
                    None => format!("{} empty", suit_name(suit)),
                }
            })
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// What W says: the waste, or the free cells.
#[must_use]
pub fn waste_or_cells(kind: Kind, table: &Table, drawn: usize) -> String {
    match kind {
        Kind::Klondike => {
            let waste = table.of(PileKind::Waste).first();
            let cards = waste.map_or(&[][..], Pile::cards);
            if cards.is_empty() {
                return "Waste is empty".to_owned();
            }
            let shown: Vec<String> = cards
                .iter()
                .rev()
                .take(drawn)
                .filter(|slot| slot.up)
                .map(|slot| card_name(slot.card))
                .collect();
            format!("Waste, {}, {}", plural(cards.len(), "card"), shown.join(", then "))
        }
        Kind::FreeCell => {
            let cells: Vec<String> = table
                .of(PileKind::Cell)
                .iter()
                .map(|pile| {
                    pile.top().map_or_else(|| "empty".to_owned(), |slot| card_name(slot.card))
                })
                .collect();
            format!("Free cells: {}", cells.join(", "))
        }
        Kind::Spider => "Spider has no waste or cells".to_owned(),
        Kind::Clock => "Clock has no waste or cells".to_owned(),
    }
}

/// What T says: every pile in turn, one sentence for each.
#[must_use]
pub fn table_piles(kind: Kind, table: &Table, order: &[Vec<PileId>]) -> Vec<String> {
    order
        .iter()
        .flatten()
        .filter_map(|&id| table.get(id).map(|pile| cursor(kind, pile, 1)))
        .collect()
}

/// What is said when the game is won.
#[must_use]
pub fn won(seconds: u32, moves: u32, score: Option<u32>, best: &[&str]) -> String {
    let mut said = format!("You won in {}, {}", duration(seconds), plural(moves as usize, "move"));
    if let Some(score) = score {
        said.push_str(&format!(", score {}", grouped(score)));
    }
    for part in best {
        said.push_str(&format!(", new best {part}"));
    }
    said
}

/// What is said when no move is left.
#[must_use]
pub fn stuck(kind: Kind) -> &'static str {
    if kind == Kind::Clock {
        "The fourth king turned with cards still face down. Game over"
    } else {
        "No moves left. Game over"
    }
}

/// What is said when the game pauses or goes on.
#[must_use]
pub fn paused(paused: bool) -> &'static str {
    if paused { "Paused" } else { "Playing" }
}

/// What the status strip reads: the game and its numbers, "Klondike,
/// draw 3, Score 245, Moves 58, Time 4:12".
#[must_use]
pub fn strip(title: &str, numbers: &[(&str, String)]) -> String {
    let mut parts = vec![title.to_owned()];
    parts.extend(numbers.iter().map(|(name, number)| format!("{name} {number}")));
    parts.join(", ")
}

/// The game's name with its choices: "Klondike, draw 3".
#[must_use]
pub fn game_title(deal: &Deal) -> String {
    match deal {
        Deal::Klondike { options, .. } => {
            let draw = if options.draw == Draw::One { "draw 1" } else { "draw 3" };
            if options.scoring == Scoring::None {
                format!("Klondike, {draw}, no score")
            } else {
                format!("Klondike, {draw}")
            }
        }
        Deal::Spider { suits, .. } => {
            let count = suits.suits();
            format!(
                "Spider, {}",
                if count == 1 { "one suit".to_owned() } else { format!("{count} suits") }
            )
        }
        Deal::FreeCell { number, cells } => {
            format!("FreeCell, deal {}, {cells} cells", grouped(*number))
        }
        Deal::Clock { .. } => "Clock".to_owned(),
    }
}

/// The statistics line of a game's tile: "Won 23 of 41, streak 3".
#[must_use]
pub fn tile_stats(stat: &Stat) -> String {
    format!("Won {} of {}, streak {}", stat.won, stat.played, stat.streak)
}

/// What a menu row says: its name, its choice and its place among the
/// choices, "Draw, Three cards, 2 of 2".
#[must_use]
pub fn row(label: &str, choice: &str, place: usize, of: usize) -> String {
    format!("{label}, {choice}, {place} of {of}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::SuitCount;
    use crate::klondike::Options;
    use crate::session::Session;
    use crate::testing::table;

    fn names_of(table: &Table, up: bool) -> Vec<String> {
        table
            .piles()
            .iter()
            .flat_map(|pile| pile.cards().iter().filter(move |slot| slot.up == up))
            .map(|slot| card_name(slot.card))
            .collect()
    }

    #[test]
    fn numbers_and_times_are_written_for_reading() {
        assert_eq!(grouped(1240), "1,240");
        assert_eq!(clock(252), "4:12");
        assert_eq!(clock(3729), "1:02:09");
        assert_eq!(duration(252), "4 minutes 12 seconds");
        assert_eq!(duration(60), "1 minute");
        assert_eq!(duration(1), "1 second");
    }

    #[test]
    fn the_cursor_reads_the_pile_its_top_card_and_how_many_are_face_down() {
        let t = table(&[
            (PileKind::Column, ""),
            (PileKind::Column, ""),
            (PileKind::Column, "~2S ~3S 9C 7H"),
        ]);
        let pile = t.pile(PileId::new(PileKind::Column, 2));
        assert_eq!(cursor(Kind::Klondike, pile, 1), "Column 3, 7 of hearts, 4 cards, 2 face down");
        assert_eq!(
            cursor(Kind::Klondike, pile, 2),
            "Column 3, 9 of clubs, taking 2 cards, 4 cards, 2 face down"
        );
        let empty = t.pile(PileId::new(PileKind::Column, 0));
        assert_eq!(cursor(Kind::Klondike, empty, 1), "Column 1, empty");
    }

    #[test]
    fn a_pile_with_nothing_face_up_names_no_card() {
        let t = table(&[(PileKind::Stock, "~2S ~3S"), (PileKind::Clock, "~KH ~KS")]);
        let stock = t.pile(PileId::new(PileKind::Stock, 0));
        assert_eq!(cursor(Kind::Klondike, stock, 1), "Stock, 2 cards, 2 face down, none face up");
        {
            let said = cursor(Kind::Klondike, stock, 1);
            assert!(!said.contains(" of "));
        }
    }

    #[test]
    fn picking_up_says_what_is_held_and_how_many_places_take_it() {
        let t = table(&[(PileKind::Column, "9C 8H")]);
        let held = t.pile(PileId::new(PileKind::Column, 0)).cards();
        assert_eq!(picked_up(&held[1..], 2), "Holding the 8 of hearts, 2 places take it");
        assert_eq!(picked_up(held, 0), "Holding 2 cards from the 9 of clubs, no place takes it");
        assert_eq!(picked_up(&held[1..], 1), "Holding the 8 of hearts, 1 place takes it");
    }

    #[test]
    fn a_move_is_said_with_what_it_turned_over() {
        let before = table(&[(PileKind::Column, "~4S 6C"), (PileKind::Column, "7D")]);
        let mut after = before.clone();
        let a = PileId::new(PileKind::Column, 0);
        let b = PileId::new(PileKind::Column, 1);
        after.carry(a, b, 1);
        after.pile_mut(a).turn_top_up();
        let mv = Move::Carry { from: a, to: b, count: 1 };
        assert_eq!(
            move_done(Kind::Klondike, &before, &after, mv),
            "Moved the 6 of clubs onto the 7 of diamonds, turned the 4 of spades"
        );
        assert_eq!(hint(Kind::Klondike, &before, mv), "Move the 6 of clubs onto the 7 of diamonds");
    }

    #[test]
    fn moves_to_empty_places_and_foundations_say_where() {
        let before = table(&[
            (PileKind::Foundation, "AS"),
            (PileKind::Cell, ""),
            (PileKind::Column, "2S"),
            (PileKind::Column, ""),
        ]);
        let one = PileId::new(PileKind::Column, 0);
        let sent = |to| Move::Carry { from: one, to, count: 1 };
        assert!(
            hint(Kind::FreeCell, &before, sent(PileId::new(PileKind::Foundation, 0)))
                .ends_with("to the foundation")
        );
        assert!(
            hint(Kind::FreeCell, &before, sent(PileId::new(PileKind::Cell, 0)))
                .ends_with("to a free cell")
        );
        assert!(
            hint(Kind::FreeCell, &before, sent(PileId::new(PileKind::Column, 1)))
                .ends_with("to an empty column")
        );
    }

    #[test]
    fn the_foundations_are_read_by_suit() {
        let t = table(&[
            (PileKind::Foundation, "AH 2H 3H 4H 5H"),
            (PileKind::Foundation, "AS"),
            (PileKind::Foundation, ""),
            (PileKind::Foundation, "AD 2D"),
        ]);
        assert_eq!(
            foundations(Kind::Klondike, &t),
            "spades to ace, hearts to 5, diamonds to 2, clubs empty"
        );
    }

    #[test]
    fn the_waste_and_the_cells_are_read() {
        let t =
            table(&[(PileKind::Waste, "2S 5H 9C"), (PileKind::Cell, "7C"), (PileKind::Cell, "")]);
        assert_eq!(
            waste_or_cells(Kind::Klondike, &t, 3),
            "Waste, 3 cards, 9 of clubs, then 5 of hearts, then 2 of spades"
        );
        assert_eq!(waste_or_cells(Kind::FreeCell, &t, 1), "Free cells: 7 of clubs, empty");
    }

    #[test]
    fn the_end_of_a_game_is_said() {
        assert_eq!(
            won(252, 112, Some(1240), &["time"]),
            "You won in 4 minutes 12 seconds, 112 moves, score 1,240, new best time"
        );
        assert!(stuck(Kind::Klondike).starts_with("No moves left"));
        assert!(stuck(Kind::Clock).contains("fourth king"));
        assert_eq!(paused(true), "Paused");
    }

    #[test]
    fn a_face_down_card_is_never_named_in_any_game() {
        let deals = [
            Deal::Klondike {
                seed: 5,
                options: Options { draw: Draw::Three, scoring: Scoring::Standard },
            },
            Deal::Spider { seed: 5, suits: SuitCount::Four },
            Deal::FreeCell { number: 5, cells: 4 },
            Deal::Clock { seed: 5 },
        ];
        for deal in deals {
            let mut session = Session::new(deal).unwrap();
            for step in 0..25 {
                let table = session.table().clone();
                let kind = deal.kind();
                let shown = names_of(&table, true);
                let hidden: Vec<String> = names_of(&table, false)
                    .into_iter()
                    .filter(|name| !shown.contains(name))
                    .collect();
                assert!(!hidden.is_empty() || kind == Kind::FreeCell, "{kind:?} step {step}");
                let hidden_in = |table: &Table| -> Vec<String> {
                    let shown = names_of(table, true);
                    names_of(table, false)
                        .into_iter()
                        .filter(|name| !shown.contains(name))
                        .collect()
                };
                // What is said is checked against what is face down at
                // the time it is said.
                let mut said: Vec<(String, Vec<String>)> = Vec::new();
                for pile in table.piles() {
                    for depth in 1..=pile.up_count().max(1) {
                        said.push((cursor(kind, pile, depth), hidden.clone()));
                    }
                    let held = &pile.cards()[pile.len().saturating_sub(pile.up_count().max(1))..];
                    if held.iter().all(|slot| slot.up) {
                        said.push((picked_up(held, 1), hidden.clone()));
                    }
                }
                let grid: Vec<Vec<PileId>> = vec![table.piles().iter().map(Pile::id).collect()];
                for words in table_piles(kind, &table, &grid) {
                    said.push((words, hidden.clone()));
                }
                said.push((foundations(kind, &table), hidden.clone()));
                said.push((waste_or_cells(kind, &table, 3), hidden.clone()));
                for mv in session.game().legal_moves() {
                    said.push((hint(kind, &table, mv), hidden.clone()));
                    let mut after = session.clone();
                    after.play(mv);
                    said.push((
                        move_done(kind, &table, after.table(), mv),
                        hidden_in(after.table()),
                    ));
                }
                for (words, hidden) in &said {
                    for name in hidden {
                        assert!(
                            !words.contains(name.as_str()),
                            "{kind:?}: `{words}` names the hidden {name}"
                        );
                    }
                }
                let moves = session.game().legal_moves();
                let Some(&mv) = moves.get(step % moves.len().max(1)) else { break };
                session.play(mv);
            }
        }
    }
}
