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
use crate::pyramid::{self, Passes};
use crate::records::Stat;
use crate::rules::{Move, Pile, PileId, PileKind, Slot, Table};
use crate::session::{Deal, Kind};
use crate::tripeaks;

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

/// The name of a pile in `kind`'s game: "Column 3", "Cell 2", "Waste",
/// "Peak card, row 2, place 3".
#[must_use]
pub fn pile_name(kind: Kind, id: PileId) -> String {
    let number = usize::from(id.number) + 1;
    match id.kind {
        PileKind::Stock => "Stock".to_owned(),
        PileKind::Waste => "Waste".to_owned(),
        PileKind::Foundation if kind == Kind::Spider => format!("Run place {number}"),
        PileKind::Foundation if kind == Kind::Pyramid => "Discard pile".to_owned(),
        PileKind::Foundation => format!("Foundation {number}"),
        PileKind::Cell => format!("Cell {number}"),
        PileKind::Column if kind == Kind::TriPeaks => {
            let (row, across) = place_in_row(tripeaks::spot, usize::from(id.number));
            format!("Peak card, row {row}, place {across}")
        }
        PileKind::Column if kind == Kind::Pyramid => {
            let (row, across) = place_in_row(pyramid::spot, usize::from(id.number));
            format!("Pyramid card, row {row}, place {across}")
        }
        PileKind::Column => format!("Column {number}"),
    }
}

/// The row and the place in its row of the place `index`, both counted
/// from 1, for a game whose `spot` says the row.
fn place_in_row(spot: fn(usize) -> (usize, f32), index: usize) -> (usize, usize) {
    let (row, _) = spot(index);
    let first = (0..index).find(|&other| spot(other).0 == row).unwrap_or(index);
    (row + 1, index - first + 1)
}

/// What the cursor on `pile`, taking `depth` cards, says: the pile, the
/// card it is on and how many cards it holds.
#[must_use]
pub fn cursor(kind: Kind, pile: &Pile, depth: usize) -> String {
    format!("{}, {}", pile_name(kind, pile.id()), value(kind, pile, depth))
}

/// What the cursor says of `pile` of `kind`'s game after its name: for a
/// place of the peaks or the pyramid, which holds one card, the card or
/// that the place is cleared or still covered; for any other pile
/// [`cursor_value`].
#[must_use]
pub fn value(kind: Kind, pile: &Pile, depth: usize) -> String {
    if pile.id().kind != PileKind::Column || !matches!(kind, Kind::TriPeaks | Kind::Pyramid) {
        return cursor_value(pile, depth);
    }
    match pile.top() {
        None => "cleared".to_owned(),
        Some(slot) if slot.up => card_name(slot.card),
        Some(_) => "covered".to_owned(),
    }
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

/// The names of `cards`, each with its article, joined: "the 4 of spades
/// and the 9 of clubs".
fn the_cards(cards: &[Card]) -> String {
    let names: Vec<String> = cards.iter().map(|&card| format!("the {}", card_name(card))).collect();
    names.join(" and ")
}

/// The name of the top card of `table`'s pile `id`, which a move names
/// before it is done.
fn top_name(table: &Table, id: PileId) -> String {
    table.get(id).and_then(Pile::top).map_or_else(|| "card".to_owned(), |slot| card_name(slot.card))
}

/// What a move says once it is done: the move, what it turned over and a
/// run it made. `run` is the length of TriPeaks' run after the move.
#[must_use]
pub fn move_done(kind: Kind, before: &Table, after: &Table, mv: Move, run: Option<u32>) -> String {
    let mut said = match mv {
        Move::Carry { from, .. } if kind == Kind::TriPeaks => {
            let run = run.map_or_else(String::new, |run| format!(", run of {run}"));
            format!("{} to the waste{run}", capital(&top_name(before, from)))
        }
        Move::Carry { from, .. } if kind == Kind::Pyramid => {
            format!("Removed the {}", top_name(before, from))
        }
        Move::Carry { from, to, count } => {
            format!(
                "Moved {} {}",
                moved_cards(before, from, usize::from(count)),
                goes_to(kind, before, to)
            )
        }
        Move::Pair { a, b } => {
            format!("Paired {} and {}", top_name(before, a), top_name(before, b))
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
    };
    if let Move::Carry { .. } = mv {
        let turned = turned_cards(before, after);
        if kind == Kind::TriPeaks && !turned.is_empty() {
            said.push_str(&format!(", turned {}", the_cards(&turned)));
        } else if let Some(&card) = turned.first().filter(|_| kind != Kind::Pyramid) {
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
        Move::Carry { from, .. } if kind == Kind::TriPeaks => {
            format!("Play the {} to the waste", top_name(table, from))
        }
        Move::Carry { from, .. } if kind == Kind::Pyramid => {
            format!("Remove the {}", top_name(table, from))
        }
        Move::Carry { from, to, count } => format!(
            "Move {} {}",
            moved_cards(table, from, usize::from(count)),
            goes_to(kind, table, to)
        ),
        Move::Pair { a, b } => format!("Pair {} and {}", top_name(table, a), top_name(table, b)),
        Move::Stock if kind == Kind::Spider => "Deal a row".to_owned(),
        Move::Stock => "Turn the stock".to_owned(),
    }
}

/// What is said when a click or a key tries a card of TriPeaks that is not
/// one rank from the card on the waste.
#[must_use]
pub fn not_one_away(waste: Card) -> String {
    format!("Not one away from the {}", card_name(waste))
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
        Kind::TriPeaks => {
            let left = (0..tripeaks::PLACES)
                .filter(|&number| {
                    !table.pile(PileId::new(PileKind::Column, number as u8)).is_empty()
                })
                .count();
            let peaks = (0..tripeaks::PEAKS)
                .filter(|&number| {
                    table.pile(PileId::new(PileKind::Column, number as u8)).is_empty()
                })
                .count();
            format!("{left} of 28 cards left, {peaks} of 3 peaks cleared")
        }
        Kind::Pyramid => {
            let gone = table.of(PileKind::Foundation).first().map_or(0, Pile::len);
            format!("{gone} of 28 cards taken")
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
        Kind::Klondike | Kind::TriPeaks | Kind::Pyramid => {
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
pub fn stuck() -> &'static str {
    "No moves left. Game over"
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
        Deal::TriPeaks { wrap, .. } => {
            format!("TriPeaks, {}", if *wrap { "wrap" } else { "no wrap" })
        }
        Deal::Pyramid { passes, .. } => match passes {
            Passes::One => "Pyramid, 1 pass".to_owned(),
            Passes::Three => "Pyramid, 3 passes".to_owned(),
            Passes::Unlimited => "Pyramid, unlimited passes".to_owned(),
        },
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
    use crate::testing::{card, table};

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
        let t = table(&[(PileKind::Stock, "~2S ~3S"), (PileKind::Column, "~KH ~KS")]);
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
            move_done(Kind::Klondike, &before, &after, mv, None),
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
        assert!(stuck().starts_with("No moves left"));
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
            Deal::TriPeaks { seed: 5, wrap: true },
            Deal::Pyramid { seed: 5, passes: Passes::Three },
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
                assert!(
                    !hidden.is_empty() || matches!(kind, Kind::FreeCell | Kind::Pyramid),
                    "{kind:?} step {step}"
                );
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
                        move_done(kind, &table, after.table(), mv, after.game().run()),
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

    /// A TriPeaks or Pyramid table from the stock, the waste and the
    /// places given as (place, cards) pairs.
    fn places(stock: &str, waste: &str, found: bool, places: &[(usize, &str)]) -> Table {
        let mut spec = vec![(PileKind::Stock, stock), (PileKind::Waste, waste)];
        if found {
            spec.push((PileKind::Foundation, ""));
        }
        for number in 0..28 {
            let cards = places.iter().find(|(at, _)| *at == number).map_or("", |(_, cards)| *cards);
            spec.push((PileKind::Column, cards));
        }
        table(&spec)
    }

    fn place(number: u8) -> PileId {
        PileId::new(PileKind::Column, number)
    }

    #[test]
    fn the_places_of_the_peaks_and_the_pyramid_are_named_by_row_and_place() {
        assert_eq!(pile_name(Kind::TriPeaks, place(0)), "Peak card, row 1, place 1");
        assert_eq!(pile_name(Kind::TriPeaks, place(7)), "Peak card, row 2, place 5");
        assert_eq!(pile_name(Kind::TriPeaks, place(10)), "Peak card, row 3, place 2");
        assert_eq!(pile_name(Kind::TriPeaks, place(27)), "Peak card, row 4, place 10");
        assert_eq!(pile_name(Kind::Pyramid, place(0)), "Pyramid card, row 1, place 1");
        assert_eq!(pile_name(Kind::Pyramid, place(4)), "Pyramid card, row 3, place 2");
        assert_eq!(pile_name(Kind::Pyramid, place(27)), "Pyramid card, row 7, place 7");
        assert_eq!(pile_name(Kind::Pyramid, PileId::new(PileKind::Foundation, 0)), "Discard pile");
        assert_eq!(pile_name(Kind::Pyramid, PileId::new(PileKind::Waste, 0)), "Waste");
    }

    #[test]
    fn a_place_says_its_card_or_that_it_is_covered_or_cleared() {
        let t = places("", "7H", false, &[(9, "~3C"), (18, "6S")]);
        let say = |number| cursor(Kind::TriPeaks, t.pile(place(number)), 1);
        assert_eq!(say(18), "Peak card, row 4, place 1, 6 of spades");
        assert_eq!(say(9), "Peak card, row 3, place 1, covered");
        assert_eq!(say(0), "Peak card, row 1, place 1, cleared");
        assert!(!say(9).contains("3 of clubs"), "a covered card is not named");
        let waste = t.pile(PileId::new(PileKind::Waste, 0));
        assert_eq!(cursor(Kind::TriPeaks, waste, 1), "Waste, 7 of hearts, 1 card");
    }

    #[test]
    fn a_play_in_tripeaks_is_said_with_the_run_and_what_it_turned_up() {
        let before = places("", "7H", false, &[(9, "~3C"), (10, "~4C"), (18, "6S")]);
        let mut after = before.clone();
        after.carry(place(18), PileId::new(PileKind::Waste, 0), 1);
        let mv = Move::Carry { from: place(18), to: PileId::new(PileKind::Waste, 0), count: 1 };
        assert_eq!(
            move_done(Kind::TriPeaks, &before, &after, mv, Some(3)),
            "6 of spades to the waste, run of 3"
        );
        assert_eq!(hint(Kind::TriPeaks, &before, mv), "Play the 6 of spades to the waste");
        after.pile_mut(place(9)).turn_top_up();
        assert_eq!(
            move_done(Kind::TriPeaks, &before, &after, mv, Some(1)),
            "6 of spades to the waste, run of 1, turned the 3 of clubs"
        );
        after.pile_mut(place(10)).turn_top_up();
        assert!(
            move_done(Kind::TriPeaks, &before, &after, mv, Some(1))
                .ends_with("turned the 3 of clubs and the 4 of clubs")
        );
        assert_eq!(not_one_away(card("7H")), "Not one away from the 7 of hearts");
    }

    #[test]
    fn a_pair_and_a_king_in_pyramid_are_said_and_hinted() {
        let before = places("", "7H", true, &[(25, "6C"), (26, "KD")]);
        let waste = PileId::new(PileKind::Waste, 0);
        let pair = Move::Pair { a: waste, b: place(25) };
        let mut after = before.clone();
        let discard = PileId::new(PileKind::Foundation, 0);
        after.carry(waste, discard, 1);
        after.carry(place(25), discard, 1);
        assert_eq!(
            move_done(Kind::Pyramid, &before, &after, pair, None),
            "Paired 7 of hearts and 6 of clubs"
        );
        assert_eq!(hint(Kind::Pyramid, &before, pair), "Pair 7 of hearts and 6 of clubs");
        let king = Move::Carry { from: place(26), to: discard, count: 1 };
        assert_eq!(
            move_done(Kind::Pyramid, &before, &after, king, None),
            "Removed the king of diamonds"
        );
        assert_eq!(hint(Kind::Pyramid, &before, king), "Remove the king of diamonds");
    }

    #[test]
    fn the_new_games_are_titled_and_read_by_what_is_left() {
        assert_eq!(game_title(&Deal::TriPeaks { seed: 1, wrap: true }), "TriPeaks, wrap");
        assert_eq!(game_title(&Deal::TriPeaks { seed: 1, wrap: false }), "TriPeaks, no wrap");
        assert_eq!(game_title(&Deal::Pyramid { seed: 1, passes: Passes::One }), "Pyramid, 1 pass");
        assert_eq!(
            game_title(&Deal::Pyramid { seed: 1, passes: Passes::Unlimited }),
            "Pyramid, unlimited passes"
        );
        let peaks = places("~2S", "7H", false, &[(1, "~3C"), (2, "~4C"), (18, "6S")]);
        assert_eq!(foundations(Kind::TriPeaks, &peaks), "3 of 28 cards left, 1 of 3 peaks cleared");
        assert_eq!(waste_or_cells(Kind::TriPeaks, &peaks, 1), "Waste, 1 card, 7 of hearts");
        let pyramid = places("", "", true, &[(25, "6C")]);
        assert_eq!(foundations(Kind::Pyramid, &pyramid), "0 of 28 cards taken");
    }
}
