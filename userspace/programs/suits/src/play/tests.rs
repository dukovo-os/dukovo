// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the game's state machine: the menu, the cursor, the pointer,
//! the end of a game, pausing and saving.

use std::time::Duration;

use game_kit::keys::Key;
use game_kit::random::Random;

use super::*;
use crate::cards::SuitCount;
use crate::klondike::{Draw, Klondike, Options, Scoring};
use crate::layout::strip_buttons;
use crate::pyramid::{self, DISCARD, Passes, Pyramid};
use crate::records::Records;
use crate::rules::{Move, PileKind, Status, Table};
use crate::session::Playing;
use crate::testing::{card, column, table};
use crate::tripeaks::{self, TriPeaks};

const OPTIONS: Options = Options { draw: Draw::One, scoring: Scoring::Standard };
const DEAL: Deal = Deal::Klondike { seed: 1, options: OPTIONS };

fn records() -> Records {
    let mut records = Records::default();
    records.last.animations = false;
    records.last.winnable = false;
    records
}

fn fresh() -> Play {
    Play::new(records(), None, Random::seeded(9), Some(5), (960.0, 680.0))
}

/// A Klondike table with `columns` (seven, from the left) and the
/// foundations `found`, nothing in the stock or the waste.
fn klondike(found: [&str; 4], columns: [&str; 7]) -> Table {
    table(&[
        (PileKind::Stock, ""),
        (PileKind::Waste, ""),
        (PileKind::Foundation, found[0]),
        (PileKind::Foundation, found[1]),
        (PileKind::Foundation, found[2]),
        (PileKind::Foundation, found[3]),
        (PileKind::Column, columns[0]),
        (PileKind::Column, columns[1]),
        (PileKind::Column, columns[2]),
        (PileKind::Column, columns[3]),
        (PileKind::Column, columns[4]),
        (PileKind::Column, columns[5]),
        (PileKind::Column, columns[6]),
    ])
}

fn session_of(table: Table) -> Session {
    Session::from_game(DEAL, Playing::Klondike(Klondike::from_table(table, OPTIONS)))
}

/// A game under way on `table`.
fn playing(table: Table) -> Play {
    let mut play = fresh();
    play.start_with(session_of(table));
    play.take_requests();
    play
}

/// The 7 of hearts beside two black 8s and a king: two columns take it.
fn two_targets() -> Table {
    klondike(["", "", "", ""], ["7H", "8S", "8C", "KD", "", "", ""])
}

fn board(play: &Play) -> &Board {
    play.board().expect("a game under way")
}

fn press(play: &mut Play, key: Key) {
    play.key_down(key);
    play.key_up(key);
}

fn ctrl(play: &mut Play, key: Key) {
    play.key_down(Key::LEFT_CTRL);
    play.key_down(key);
    play.key_up(key);
    play.key_up(Key::LEFT_CTRL);
}

/// The middle of card `index` of `pile`.
fn at(play: &Play, pile: PileId, index: usize) -> (f32, f32) {
    board(play).layout(play.size()).card_frame(pile, index).unwrap().middle()
}

fn click(play: &mut Play, point: (f32, f32)) {
    play.pointer_pressed(point.0, point.1);
    play.pointer_released(point.0, point.1);
}

fn said(play: &mut Play) -> Vec<String> {
    play.take_requests()
        .into_iter()
        .filter_map(|request| match request {
            Request::Say(words) => Some(words),
            _ => None,
        })
        .collect()
}

fn up_to(play: &mut Play, seconds: u64) {
    play.advance(Duration::from_secs(seconds));
}

#[test]
fn the_menu_opens_on_the_last_game_played_with_its_own_choices() {
    let mut records = records();
    records.last.game = Kind::Spider;
    let play = Play::new(records, None, Random::seeded(1), None, (960.0, 680.0));
    assert_eq!(play.screen(), Screen::Menu);
    assert_eq!(play.chosen(), Kind::Spider);
    assert!(play.rows().contains(&MenuRow::Suits));
    assert!(!play.rows().contains(&MenuRow::Resume), "no game is under way");
}

#[test]
fn the_arrows_move_between_the_rows_and_the_choices_and_enter_plays() {
    let mut play = fresh();
    assert_eq!(play.rows()[play.focus()], MenuRow::Games);
    press(&mut play, Key::RIGHT);
    assert_eq!(play.chosen(), Kind::Spider);
    press(&mut play, Key::LEFT);
    assert_eq!(play.chosen(), Kind::Klondike);
    press(&mut play, Key::DOWN);
    assert_eq!(play.rows()[play.focus()], MenuRow::Draw);
    press(&mut play, Key::LEFT);
    assert_eq!(play.choices().draw, Draw::One);
    press(&mut play, Key::UP);
    press(&mut play, Key::UP);
    assert_eq!(play.rows()[play.focus()], MenuRow::Quit, "the rows wrap round");
    press(&mut play, Key::UP);
    assert_eq!(play.rows()[play.focus()], MenuRow::NewDeal);
    press(&mut play, Key::ENTER);
    assert_eq!(play.screen(), Screen::Table);
    assert_eq!(board(&play).kind(), Kind::Klondike);
}

#[test]
fn each_choice_the_menu_offers_reaches_the_game_dealt() {
    let mut records = records();
    records.last.game = Kind::Spider;
    records.last.suits = SuitCount::Four;
    let mut play = Play::new(records, None, Random::seeded(1), None, (960.0, 680.0));
    play.activate(MenuRow::NewDeal);
    assert_eq!(board(&play).session.deal().stat_key(), "spider-4");
    play.go_menu();
    play.pick(MenuRow::Games, 2);
    play.pick(MenuRow::Cells, 1);
    play.pick(MenuRow::Deal, 3);
    play.activate(MenuRow::NewDeal);
    assert_eq!(*board(&play).session.deal(), Deal::FreeCell { number: 2, cells: 3 });
}

#[test]
fn quit_asks_the_window_to_save_and_close() {
    let mut play = fresh();
    play.activate(MenuRow::Quit);
    let requests = play.take_requests();
    assert!(requests.contains(&Request::Quit));
    assert!(requests.contains(&Request::SaveGame));
    assert!(requests.contains(&Request::SaveRecords));
}

#[test]
fn the_first_deal_uses_the_seed_given_and_the_next_does_not() {
    let mut play = fresh();
    play.activate(MenuRow::NewDeal);
    let first = *board(&play).session.deal();
    assert_eq!(first, Deal::Klondike { seed: 5, options: records().last.klondike() });
    play.go_menu();
    play.activate(MenuRow::NewDeal);
    assert_ne!(*board(&play).session.deal(), first);
}

#[test]
fn escape_goes_to_the_menu_which_can_resume_the_game() {
    let mut play = playing(two_targets());
    press(&mut play, Key::ESCAPE);
    assert_eq!(play.screen(), Screen::Menu);
    assert!(play.rows().contains(&MenuRow::Resume));
    assert_eq!(play.rows()[play.focus()], MenuRow::Resume);
    press(&mut play, Key::ENTER);
    assert_eq!(play.screen(), Screen::Table);
}

#[test]
fn the_cursor_moves_only_between_the_targets_while_cards_are_held() {
    let mut play = playing(two_targets());
    assert_eq!(board(&play).cursor, column(0));
    press(&mut play, Key::SPACE);
    let held = board(&play).held.expect("the 7 is held");
    assert_eq!(held, Held { from: column(0), count: 1 });
    assert!(
        said(&mut play).iter().any(|words| words == "Holding the 7 of hearts, 2 places take it")
    );
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, column(1));
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, column(2));
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, column(1), "past the last target it goes round");
    press(&mut play, Key::LEFT);
    assert_eq!(board(&play).cursor, column(2));
    press(&mut play, Key::SPACE);
    assert!(board(&play).held.is_none());
    assert_eq!(board(&play).session.table().pile(column(2)).len(), 2);
    assert_eq!(board(&play).session.table().pile(column(0)).len(), 0);
}

#[test]
fn space_on_the_pile_the_cards_came_from_puts_them_back() {
    let mut play = playing(two_targets());
    press(&mut play, Key::SPACE);
    press(&mut play, Key::SPACE);
    assert!(board(&play).held.is_none());
    assert_eq!(board(&play).session.table().pile(column(0)).len(), 1);
    assert!(said(&mut play).iter().any(|words| words == "Put back"));
}

#[test]
fn up_and_down_choose_how_many_face_up_cards_to_take() {
    let table = klondike(["", "", "", ""], ["~2C 9S 8H", "", "", "", "", "", ""]);
    let mut play = playing(table);
    assert_eq!(board(&play).depth, 1);
    press(&mut play, Key::UP);
    assert_eq!(board(&play).depth, 2);
    // The reader hears it from the tree, whose focus is the cursor's pile
    // with these words as its value.
    assert!(said(&mut play).is_empty());
    let pile = board(&play).session.table().get(column(0)).unwrap();
    assert_eq!(
        crate::said::cursor_value(pile, board(&play).depth),
        "9 of spades, taking 2 cards, 3 cards, 1 face down"
    );
    press(&mut play, Key::UP);
    assert_eq!(board(&play).depth, 1, "past the face-up cards the cursor leaves the column");
    assert_ne!(board(&play).cursor, column(0));
    press(&mut play, Key::DOWN);
    press(&mut play, Key::UP);
    press(&mut play, Key::DOWN);
    assert_eq!(board(&play).depth, 1);
}

#[test]
fn click_then_click_does_what_a_drag_does() {
    let mut by_clicks = playing(two_targets());
    let from = at(&by_clicks, column(0), 0);
    let to = at(&by_clicks, column(1), 0);
    click(&mut by_clicks, from);
    assert_eq!(board(&by_clicks).held, Some(Held { from: column(0), count: 1 }));
    click(&mut by_clicks, to);

    let mut by_drag = playing(two_targets());
    by_drag.pointer_pressed(from.0, from.1);
    by_drag.pointer_moved(from.0 + 30.0, from.1 + 40.0);
    assert!(board(&by_drag).drag.is_some_and(|drag| drag.moved));
    by_drag.pointer_moved(to.0, to.1 + 20.0);
    by_drag.pointer_released(to.0, to.1 + 20.0);

    assert_eq!(board(&by_clicks).session.table(), board(&by_drag).session.table());
    assert_eq!(board(&by_clicks).session.table().pile(column(1)).len(), 2);
    assert_eq!(board(&by_clicks).session.done_moves(), board(&by_drag).session.done_moves());
}

#[test]
fn a_click_on_the_held_card_puts_it_down_and_a_click_on_nothing_does_too() {
    let mut play = playing(two_targets());
    let from = at(&play, column(0), 0);
    click(&mut play, from);
    assert!(board(&play).held.is_some());
    click(&mut play, from);
    assert!(board(&play).held.is_none());
    click(&mut play, from);
    click(&mut play, (480.0, 640.0));
    assert!(board(&play).held.is_none());
    assert_eq!(board(&play).session.done_moves().len(), 0);
}

#[test]
fn a_dropped_card_lands_where_it_is_let_go_and_a_clicked_one_slides() {
    let mut records = records();
    records.last.animations = true;
    let mut play = Play::new(records.clone(), None, Random::seeded(1), None, (960.0, 680.0));
    play.start_with(session_of(two_targets()));
    let from = at(&play, column(0), 0);
    let to = at(&play, column(1), 0);
    play.pointer_pressed(from.0, from.1);
    play.pointer_moved(to.0, to.1 + 20.0);
    play.pointer_released(to.0, to.1 + 20.0);
    assert_eq!(board(&play).session.done_moves().len(), 1);
    assert!(board(&play).motion.is_none(), "a drop does not slide the card again");

    let mut play = Play::new(records, None, Random::seeded(1), None, (960.0, 680.0));
    play.start_with(session_of(two_targets()));
    click(&mut play, from);
    click(&mut play, to);
    assert_eq!(board(&play).session.done_moves().len(), 1);
    assert!(board(&play).motion.is_some(), "a card moved by clicks slides to its place");
}

#[test]
fn a_drop_that_cannot_land_slides_back_and_changes_nothing() {
    let mut records = records();
    records.last.animations = true;
    let mut play = Play::new(records, None, Random::seeded(1), None, (960.0, 680.0));
    play.start_with(session_of(two_targets()));
    let from = at(&play, column(0), 0);
    play.pointer_pressed(from.0, from.1);
    play.pointer_moved(from.0 + 5.0, from.1 + 200.0);
    play.pointer_released(from.0 + 5.0, from.1 + 200.0);
    assert_eq!(board(&play).session.done_moves().len(), 0);
    let motion = board(&play).motion.as_ref().expect("the card slides home");
    assert_eq!(motion.flights.len(), 1);
    assert!(motion.flights[0].from.1 > 100.0);
    play.advance(Duration::from_secs(1));
    assert!(board(&play).motion.is_none());
}

#[test]
fn a_click_that_cannot_be_a_move_does_nothing() {
    let mut play = playing(klondike(["", "", "", ""], ["2C", "KD", "", "", "", "", ""]));
    let point = at(&play, column(0), 0);
    click(&mut play, point);
    assert!(board(&play).held.is_none(), "nothing takes the 2");
    assert_eq!(board(&play).session.done_moves().len(), 0);
}

#[test]
fn double_click_enter_and_the_right_button_send_a_card_home() {
    let aces = || klondike(["", "", "", ""], ["AH", "2C", "", "", "", "", ""]);
    let mut by_double = playing(aces());
    let point = at(&by_double, column(0), 0);
    click(&mut by_double, point);
    click(&mut by_double, point);
    let homed: usize = board(&by_double)
        .session
        .table()
        .of(PileKind::Foundation)
        .iter()
        .map(super::super::rules::Pile::len)
        .sum();
    assert_eq!(homed, 1);
    assert_eq!(board(&by_double).session.table().pile(column(0)).len(), 0);

    let mut by_enter = playing(aces());
    press(&mut by_enter, Key::ENTER);
    assert_eq!(board(&by_enter).session.table(), board(&by_double).session.table());

    let mut by_button = playing(aces());
    let point = at(&by_button, column(0), 0);
    by_button.pointer_secondary(point.0, point.1);
    assert_eq!(board(&by_button).session.table(), board(&by_double).session.table());
}

#[test]
fn two_clicks_far_apart_in_time_are_not_a_double_click() {
    let mut play = playing(klondike(["", "", "", ""], ["AH", "", "", "", "", "", ""]));
    let point = at(&play, column(0), 0);
    click(&mut play, point);
    up_to(&mut play, 2);
    click(&mut play, point);
    assert_eq!(board(&play).session.done_moves().len(), 0);
}

#[test]
fn enter_on_a_card_that_cannot_go_home_says_so() {
    let mut play = playing(klondike(["", "", "", ""], ["5H", "", "", "", "", "", ""]));
    press(&mut play, Key::ENTER);
    assert!(said(&mut play).iter().any(|words| words.contains("cannot go to a foundation")));
}

#[test]
fn undo_and_redo_work_through_the_strip_and_through_the_keys() {
    let mut play = playing(two_targets());
    press(&mut play, Key::SPACE);
    press(&mut play, Key::RIGHT);
    press(&mut play, Key::SPACE);
    let moved = board(&play).session.table().clone();
    ctrl(&mut play, Key::Z);
    assert_eq!(board(&play).session.table().pile(column(0)).len(), 1);
    ctrl(&mut play, Key::Y);
    assert_eq!(*board(&play).session.table(), moved);
    play.press_strip(StripButton::Undo);
    assert_eq!(board(&play).session.table().pile(column(0)).len(), 1);
    assert!(board(&play).can_redo());
    play.press_strip(StripButton::Redo);
    assert_eq!(*board(&play).session.table(), moved);
    // The buttons of a game that can undo.
    assert!(strip_buttons(960.0).iter().any(|(button, _)| *button == StripButton::Undo));
}

#[test]
fn a_hint_puts_the_cursor_on_its_move_and_says_it() {
    let mut play = playing(klondike(["", "", "", ""], ["KD", "", "5H", "", "6S", "", ""]));
    press(&mut play, Key::END);
    press(&mut play, Key::H);
    let hint = board(&play).hint.expect("a hint");
    let Move::Carry { from, count, .. } = hint else { panic!("a card to move, got {hint:?}") };
    assert_eq!(board(&play).cursor, from);
    assert_eq!(board(&play).depth, usize::from(count));
    assert!(said(&mut play).iter().any(|words| words.starts_with("Move the ")));
}

#[test]
fn the_stock_turns_with_s_or_a_click_and_its_cards_are_named_only_once_up() {
    let mut table = klondike(["", "", "", ""], ["KD", "", "", "", "", "", ""]);
    table.pile_mut(PileId::new(PileKind::Stock, 0)).push(card("3S"), false);
    let mut play = playing(table);
    press(&mut play, Key::S);
    assert_eq!(board(&play).session.table().pile(PileId::new(PileKind::Waste, 0)).len(), 1);
    assert!(said(&mut play).iter().any(|words| words == "Turned the stock, the 3 of spades is up"));
}

#[test]
fn the_timer_counts_while_the_game_runs_and_waits_when_it_does_not() {
    let mut play = playing(two_targets());
    up_to(&mut play, 5);
    assert_eq!(board(&play).seconds(), 5);
    press(&mut play, Key::P);
    up_to(&mut play, 20);
    assert_eq!(board(&play).seconds(), 5, "paused");
    press(&mut play, Key::P);
    up_to(&mut play, 22);
    assert_eq!(board(&play).seconds(), 7);
    play.set_away(true);
    up_to(&mut play, 40);
    assert_eq!(board(&play).seconds(), 7, "the window has no keyboard");
    assert!(
        play.take_requests().contains(&Request::SaveGame),
        "the game is saved as the window loses the keyboard"
    );
    play.set_away(false);
    up_to(&mut play, 41);
    assert_eq!(board(&play).seconds(), 8);
}

#[test]
fn the_timer_wakes_the_game_once_a_second_while_it_runs() {
    let mut play = playing(two_targets());
    assert_eq!(play.due(), Some(Duration::from_secs(1)));
    up_to(&mut play, 1);
    assert_eq!(play.due(), Some(Duration::from_secs(2)));
    press(&mut play, Key::P);
    assert_eq!(play.due(), None, "nothing is due while paused");
}

#[test]
fn a_paused_game_takes_no_moves_until_it_goes_on() {
    let mut play = playing(two_targets());
    press(&mut play, Key::P);
    press(&mut play, Key::SPACE);
    assert!(board(&play).held.is_none());
    press(&mut play, Key::P);
    press(&mut play, Key::SPACE);
    assert!(board(&play).held.is_some());
}

#[test]
fn the_first_move_counts_the_game_as_played_and_a_game_left_is_lost() {
    let mut play = playing(two_targets());
    assert_eq!(play.records().stat("klondike-draw1-standard").played, 0);
    press(&mut play, Key::SPACE);
    press(&mut play, Key::RIGHT);
    press(&mut play, Key::SPACE);
    let key = "klondike-draw1-standard";
    assert_eq!(play.records().stat(key).played, 1);
    assert!(play.take_requests().contains(&Request::SaveRecords));
    // A streak is built by a win and ended by a game left.
    play.records_mut().note_won(key, 100, 50);
    assert_eq!(play.records().stat(key).streak, 1);
    play.activate(MenuRow::NewDeal);
    assert_eq!(play.records().stat(key).streak, 0);
}

fn nearly_won() -> Table {
    let run = |suit: char, up_to: u8| -> String {
        let ranks = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "T", "J", "Q", "K"];
        ranks[..usize::from(up_to)]
            .iter()
            .map(|rank| format!("{rank}{suit}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    klondike(
        [&run('S', 13), &run('H', 13), &run('D', 13), &run('C', 12)],
        ["KC", "", "", "", "", "", ""],
    )
}

#[test]
fn the_last_card_home_wins_and_a_card_gives_the_numbers() {
    let mut play = playing(nearly_won());
    up_to(&mut play, 100);
    press(&mut play, Key::ENTER);
    let board = board(&play);
    assert_eq!(board.phase, Phase::Over, "animations are off, so there are no kings to wait for");
    let card = board.card.as_ref().expect("the card of a win");
    assert_eq!(card.kind, CardKind::Won);
    let lines: Vec<&str> = card.lines.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(lines, ["Time", "Moves", "Score", "Streak"]);
    let score = &card.lines[2].1;
    assert_eq!(score, &"7,010".to_owned(), "700,000 over 100 seconds, and 10 for the card home");
    assert!(card.badge.is_some(), "the first win is a best");
    let stat = play.records().stat("klondike-draw1-standard");
    assert_eq!((stat.played, stat.won, stat.streak), (1, 1, 1));
    assert_eq!(stat.best_time, Some(100));
    let requests = play.take_requests();
    assert!(requests.contains(&Request::SaveGame));
    assert!(play.saved_game().game.is_none(), "a game that is won is not kept");
}

#[test]
fn the_time_bonus_is_for_a_game_longer_than_half_a_minute_only() {
    let mut play = playing(nearly_won());
    up_to(&mut play, 20);
    press(&mut play, Key::ENTER);
    let card = board(&play).card.clone().unwrap();
    assert_eq!(card.lines[2].1, "10", "no time bonus, only the card home");
}

#[test]
fn a_win_with_animations_lets_the_kings_rise_and_any_key_skips_them() {
    let mut records = records();
    records.last.animations = true;
    let mut play = Play::new(records, None, Random::seeded(1), None, (960.0, 680.0));
    play.start_with(session_of(nearly_won()));
    press(&mut play, Key::ENTER);
    assert_eq!(board(&play).phase, Phase::Winning);
    assert!(play.animating());
    press(&mut play, Key::SPACE);
    assert_eq!(board(&play).phase, Phase::Over);
    assert_eq!(board(&play).kings().len(), 4);

    let mut waited = Play::new(self::records(), None, Random::seeded(1), None, (960.0, 680.0));
    waited.records_mut().last.animations = true;
    waited.start_with(session_of(nearly_won()));
    press(&mut waited, Key::ENTER);
    waited.advance(Duration::from_secs(1));
    assert_eq!(board(&waited).phase, Phase::Winning);
    waited.advance(Duration::from_secs(4));
    assert_eq!(board(&waited).phase, Phase::Over);
}

#[test]
fn when_every_card_is_face_up_the_rest_goes_up_by_itself_a_card_at_a_time() {
    let mut records = records();
    records.last.animations = true;
    let mut play = Play::new(records, None, Random::seeded(1), None, (960.0, 680.0));
    let run = |suit: char, from: usize| -> String {
        let ranks = ["K", "Q", "J", "T", "9"];
        ranks[..5 - from].iter().map(|rank| format!("{rank}{suit}")).collect::<Vec<_>>().join(" ")
    };
    let found = |suit: char| -> String {
        ["A", "2", "3", "4", "5", "6", "7", "8"]
            .iter()
            .map(|rank| format!("{rank}{suit}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let _ = run;
    let table = klondike(
        [&found('S'), &found('H'), &found('D'), &found('C')],
        ["KS QS JS TS 9S", "KH QH JH TH 9H", "KD QD JD TD 9D", "KC QC JC TC 9C", "", "", ""],
    );
    play.start_with(session_of(table));
    press(&mut play, Key::ENTER);
    assert_eq!(board(&play).phase, Phase::Finishing, "the rest is sent up one at a time");
    let sent = |play: &Play| -> usize {
        play.board()
            .unwrap()
            .session
            .table()
            .of(PileKind::Foundation)
            .iter()
            .map(super::super::rules::Pile::len)
            .sum()
    };
    let start = sent(&play);
    play.advance(Duration::from_millis(400));
    assert!(sent(&play) > start && sent(&play) < 52);
    play.advance(Duration::from_secs(10));
    assert_eq!(sent(&play), 52);
    assert!(matches!(board(&play).phase, Phase::Winning | Phase::Over));
}

#[test]
fn with_animations_off_the_rest_goes_up_at_once() {
    let found = |suit: char| -> String {
        ["A", "2", "3", "4", "5", "6", "7", "8"]
            .iter()
            .map(|rank| format!("{rank}{suit}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let table = klondike(
        [&found('S'), &found('H'), &found('D'), &found('C')],
        ["KS QS JS TS 9S", "KH QH JH TH 9H", "KD QD JD TD 9D", "KC QC JC TC 9C", "", "", ""],
    );
    let mut play = playing(table);
    press(&mut play, Key::ENTER);
    assert_eq!(board(&play).phase, Phase::Over);
    assert_eq!(board(&play).card.as_ref().map(|card| card.kind), Some(CardKind::Won));
}

#[test]
fn a_klondike_game_with_no_moves_left_shows_a_card_to_deal_again_restart_or_leave() {
    let mut play = playing(klondike(["", "", "", ""], ["5C", "6D", "", "", "", "", ""]));
    press(&mut play, Key::SPACE);
    press(&mut play, Key::RIGHT);
    press(&mut play, Key::SPACE);
    assert_eq!(board(&play).phase, Phase::Over);
    let card = board(&play).card.as_ref().expect("the card of a game that is stuck");
    assert_eq!(card.kind, CardKind::Stuck);
    assert_eq!(card.buttons, ["New deal", "Restart", "Menu"]);
    assert_eq!(play.records().stat("klondike-draw1-standard").played, 1);
    play.press_card_button(1);
    assert_eq!(board(&play).session.done_moves().len(), 0);
}

#[test]
fn a_new_deal_asks_first_only_when_the_game_has_moves() {
    let mut play = playing(two_targets());
    press(&mut play, Key::SPACE);
    press(&mut play, Key::RIGHT);
    press(&mut play, Key::SPACE);
    let before = board(&play).session.table().clone();
    ctrl(&mut play, Key::N);
    let card = board(&play).card.as_ref().expect("a question");
    assert_eq!(card.kind, CardKind::New);
    assert_eq!(card.buttons, ["New deal", "Keep playing"]);
    assert_eq!(card.focus, 1, "the safe answer has the keyboard");
    press(&mut play, Key::ENTER);
    assert!(board(&play).card.is_none());
    assert_eq!(*board(&play).session.table(), before);
    ctrl(&mut play, Key::N);
    press(&mut play, Key::LEFT);
    press(&mut play, Key::ENTER);
    assert_ne!(*board(&play).session.table(), before, "a new game was dealt");
    // A game without moves is dealt again without asking.
    ctrl(&mut play, Key::N);
    assert!(board(&play).card.is_none());
}

#[test]
fn restart_deals_the_same_game_again_after_asking() {
    let mut play = playing(two_targets());
    press(&mut play, Key::SPACE);
    press(&mut play, Key::RIGHT);
    press(&mut play, Key::SPACE);
    ctrl(&mut play, Key::R);
    assert_eq!(board(&play).card.as_ref().map(|card| card.kind), Some(CardKind::Restart));
    play.press_card_button(0);
    assert_eq!(board(&play).session.done_moves().len(), 0);
    assert_eq!(*board(&play).session.deal(), DEAL);
}

#[test]
fn a_deal_that_must_be_winnable_is_found_on_a_thread_of_its_own() {
    let mut records = records();
    records.last.winnable = true;
    let mut play = Play::new(records, None, Random::seeded(1), Some(3), (960.0, 680.0));
    play.activate(MenuRow::NewDeal);
    assert!(play.dealing().is_some());
    assert!(play.board().is_none());
    assert_eq!(play.screen(), Screen::Table);
    assert!(play.due().is_some(), "the game looks again soon");
    for step in 1..2000 {
        std::thread::sleep(Duration::from_millis(5));
        play.advance(Duration::from_millis(5 * step));
        if play.board().is_some() {
            break;
        }
    }
    let Deal::Klondike { seed, .. } = *board(&play).session.deal() else { panic!("Klondike") };
    assert!(seed >= 3, "a seed from the one given on");
    assert!(play.dealing().is_none());
}

#[test]
fn a_game_saved_and_brought_back_is_the_same_game() {
    let mut play = Play::new(records(), None, Random::seeded(1), Some(8), (960.0, 680.0));
    play.activate(MenuRow::NewDeal);
    for _ in 0..12 {
        let moves = board(&play).session.game().legal_moves();
        let Some(&mv) = moves.first() else { break };
        if board(&play).session.game().status() != Status::Playing {
            break;
        }
        let mut session = board(&play).session.clone();
        session.play(mv);
        play.start_with(session);
    }
    up_to(&mut play, 9);
    let saved = play.saved_game().game.expect("a game under way");
    let again = Play::new(records(), Some(saved), Random::seeded(1), None, (960.0, 680.0));
    assert!(again.rows().contains(&MenuRow::Resume));
    let (one, two) = (board(&play), board(&again));
    assert_eq!(one.session.table(), two.session.table());
    assert_eq!(one.session.game().score(), two.session.game().score());
    assert_eq!(one.session.game().moves_made(), two.session.game().moves_made());
    assert_eq!(one.session.redoable_moves(), two.session.redoable_moves());
}

#[test]
fn a_saved_game_the_rules_refuse_is_dropped() {
    let bad = Move::Pair { a: column(0), b: column(1) };
    let game = Game { deal: DEAL, done: vec![bad], undone: Vec::new(), seconds: 3 };
    let play = Play::new(records(), Some(game), Random::seeded(1), None, (960.0, 680.0));
    assert!(play.board().is_none());
}

#[test]
fn closing_saves_and_quits() {
    let mut play = playing(two_targets());
    play.close();
    let requests = play.take_requests();
    assert!(requests.contains(&Request::SaveGame) && requests.contains(&Request::Quit));
    assert!(play.saved_game().game.is_some());
}

#[test]
fn f11_asks_for_full_screen_in_the_menu_and_at_the_table() {
    let mut play = fresh();
    press(&mut play, Key::F11);
    assert!(play.take_requests().contains(&Request::ToggleFullScreen));
    let mut play = playing(two_targets());
    press(&mut play, Key::F11);
    assert!(play.take_requests().contains(&Request::ToggleFullScreen));
}

#[test]
fn the_reader_keys_say_the_table_the_foundations_and_the_waste() {
    let mut play = playing(two_targets());
    for key in [Key::T, Key::F, Key::W] {
        press(&mut play, key);
    }
    let spoken = said(&mut play);
    assert!(spoken.iter().any(|words| words == "Column 1, 7 of hearts, 1 card"));
    assert!(spoken.iter().any(|words| words.starts_with("spades empty")));
    assert!(spoken.iter().any(|words| words == "Waste is empty"));
}

#[test]
fn the_end_of_a_game_is_said() {
    let mut play = playing(nearly_won());
    up_to(&mut play, 100);
    press(&mut play, Key::ENTER);
    assert!(
        said(&mut play).iter().any(|words| words.starts_with("You won in 1 minute 40 seconds"))
    );
}

#[test]
fn leaving_a_card_with_escape_goes_to_the_menu() {
    let mut play = playing(nearly_won());
    press(&mut play, Key::ENTER);
    press(&mut play, Key::ESCAPE);
    assert_eq!(play.screen(), Screen::Menu);
    assert!(!play.rows().contains(&MenuRow::Resume) || play.board().is_some());
}

#[test]
fn a_click_on_a_menu_choice_or_button_does_what_the_keys_do() {
    let mut play = fresh();
    let plan = play.menu_plan();
    let rows = play.rows();
    let spider = plan.tiles[1].middle();
    play.pointer_pressed(spider.0, spider.1);
    assert_eq!(play.chosen(), Kind::Spider);
    let rows_now = play.rows();
    assert_ne!(rows, rows_now);
    let plan = play.menu_plan();
    let at_row = rows_now.iter().position(|row| *row == MenuRow::Back).unwrap();
    let chip = plan.rows[at_row].1[2].middle();
    play.pointer_pressed(chip.0, chip.1);
    assert_eq!(play.choices().back, crate::look::Back::Slate);
    let new_deal = rows_now.iter().position(|row| *row == MenuRow::NewDeal).unwrap();
    let button = plan.rows[new_deal].1[0].middle();
    play.pointer_pressed(button.0, button.1);
    assert_eq!(play.screen(), Screen::Table);
    assert_eq!(board(&play).kind(), Kind::Spider);
}

const PEAKS: Deal = Deal::TriPeaks { seed: 1, wrap: true };
const PYRAMID: Deal = Deal::Pyramid { seed: 1, passes: Passes::Three };
const WASTE: PileId = PileId::new(PileKind::Waste, 0);
const STOCK: PileId = PileId::new(PileKind::Stock, 0);

fn place(number: u8) -> PileId {
    PileId::new(PileKind::Column, number)
}

/// A table from the stock, the waste, a discard pile if `discard`, and the
/// 28 places given as (place, cards) pairs.
fn places(stock: &str, waste: &str, discard: bool, held: &[(u8, &str)]) -> Table {
    let mut spec = vec![(PileKind::Stock, stock), (PileKind::Waste, waste)];
    if discard {
        spec.push((PileKind::Foundation, ""));
    }
    for number in 0..28 {
        let cards = held.iter().find(|(at, _)| *at == number).map_or("", |(_, cards)| *cards);
        spec.push((PileKind::Column, cards));
    }
    table(&spec)
}

/// A game of TriPeaks (king and ace wrap) with the animations as `records`
/// has them.
fn peaks_with(records: Records, table: Table) -> Play {
    let game = TriPeaks::from_table(table, tripeaks::Options { wrap: true });
    let mut play = Play::new(records, None, Random::seeded(9), Some(5), (960.0, 680.0));
    play.start_with(Session::from_game(PEAKS, Playing::TriPeaks(game)));
    play.take_requests();
    play
}

fn peaks(stock: &str, waste: &str, held: &[(u8, &str)]) -> Play {
    peaks_with(records(), places(stock, waste, false, held))
}

fn pyramid_with(records: Records, passes: Passes, table: Table) -> Play {
    let game = Pyramid::from_table(table, pyramid::Options { passes });
    let mut play = Play::new(records, None, Random::seeded(9), Some(5), (960.0, 680.0));
    play.start_with(Session::from_game(PYRAMID, Playing::Pyramid(game)));
    play.take_requests();
    play
}

fn pyramid(stock: &str, waste: &str, held: &[(u8, &str)]) -> Play {
    pyramid_with(records(), Passes::Three, places(stock, waste, true, held))
}

/// The point in the upper part of card `index` of `pile`, which a card
/// of the row below may lie over the lower part of.
fn upper(play: &Play, pile: PileId) -> (f32, f32) {
    let frame = board(play).layout(play.size()).card_frame(pile, 0).unwrap();
    (frame.x + frame.w / 2.0, frame.y + 4.0)
}

fn waste_top(play: &Play) -> Option<crate::cards::Card> {
    board(play).session.table().pile(WASTE).top().map(|slot| slot.card)
}

#[test]
fn tripeaks_a_click_on_a_free_card_one_rank_away_plays_it_to_the_waste() {
    let mut play = peaks("~2S", "7H", &[(18, "6S"), (19, "KD")]);
    let point = at(&play, place(18), 0);
    click(&mut play, point);
    assert_eq!(waste_top(&play), Some(card("6S")));
    assert_eq!(board(&play).session.done_moves().len(), 1);
    assert!(board(&play).held.is_none(), "a card is played, not held");
    assert!(said(&mut play).iter().any(|words| words == "6 of spades to the waste, run of 1"));
}

#[test]
fn tripeaks_a_click_on_a_card_that_does_not_fit_says_why_and_changes_nothing() {
    let mut play = peaks("~2S", "7H", &[(9, "~3C"), (18, "6S"), (19, "KD")]);
    let point = at(&play, place(19), 0);
    click(&mut play, point);
    assert_eq!(board(&play).session.done_moves().len(), 0);
    assert_eq!(said(&mut play), ["Not one away from the 7 of hearts"]);
    let covered = upper(&play, place(9));
    click(&mut play, covered);
    assert_eq!(board(&play).session.done_moves().len(), 0);
    assert_eq!(said(&mut play), ["That card is covered by another"]);
}

#[test]
fn tripeaks_a_click_on_the_stock_turns_it_and_an_empty_stock_says_so() {
    let mut play = peaks("~2S", "7H", &[(18, "3S")]);
    let point = at(&play, STOCK, 0);
    click(&mut play, point);
    assert_eq!(waste_top(&play), Some(card("2S")));
    assert!(said(&mut play).iter().any(|words| words == "Turned the stock, the 2 of spades is up"));
    click(&mut play, point);
    assert_eq!(board(&play).session.done_moves().len(), 1, "there is no redeal");
    let spoken = said(&mut play);
    assert!(spoken.iter().any(|words| words.contains("cannot be turned")), "{spoken:?}");
}

#[test]
fn tripeaks_the_arrows_visit_the_free_cards_and_the_stock_and_enter_plays() {
    let mut play = peaks("~2S", "7H", &[(18, "6S"), (19, "KD"), (20, "8C")]);
    assert_eq!(board(&play).cursor, place(18));
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, place(19));
    press(&mut play, Key::RIGHT);
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, STOCK);
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, place(18), "the cursor goes round");
    press(&mut play, Key::LEFT);
    assert_eq!(board(&play).cursor, STOCK);
    press(&mut play, Key::DOWN);
    assert_eq!(board(&play).cursor, place(18), "down and up move along too");
    press(&mut play, Key::UP);
    assert_eq!(board(&play).cursor, STOCK);
    press(&mut play, Key::HOME);
    assert_eq!(board(&play).cursor, place(18));
    press(&mut play, Key::END);
    assert_eq!(board(&play).cursor, STOCK);
    press(&mut play, Key::HOME);
    said(&mut play);
    press(&mut play, Key::ENTER);
    assert_eq!(waste_top(&play), Some(card("6S")));
    assert_ne!(board(&play).cursor, place(18), "the cursor leaves the card that is gone");
    assert!(board(&play).session.game().free_piles().contains(&board(&play).cursor));
}

#[test]
fn tripeaks_space_plays_a_card_and_turns_the_stock_and_s_turns_it_from_anywhere() {
    let mut play = peaks("~2S ~3S", "7H", &[(18, "6S"), (19, "KD")]);
    press(&mut play, Key::SPACE);
    assert_eq!(waste_top(&play), Some(card("6S")));
    press(&mut play, Key::HOME);
    said(&mut play);
    press(&mut play, Key::ENTER);
    assert_eq!(said(&mut play), ["Not one away from the 6 of spades"]);
    press(&mut play, Key::S);
    assert_eq!(waste_top(&play), Some(card("3S")));
    press(&mut play, Key::END);
    assert_eq!(board(&play).cursor, STOCK);
    press(&mut play, Key::SPACE);
    assert_eq!(waste_top(&play), Some(card("2S")));
    assert_eq!(board(&play).session.done_moves().len(), 3);
}

#[test]
fn tripeaks_a_card_dragged_onto_the_waste_plays_and_does_not_slide_after_the_drop() {
    let mut records = records();
    records.last.animations = true;
    let mut play = peaks_with(records, places("~2S", "7H", false, &[(18, "6S"), (19, "KD")]));
    let from = at(&play, place(18), 0);
    let to = at(&play, WASTE, 0);
    play.pointer_pressed(from.0, from.1);
    play.pointer_moved(to.0 - 20.0, to.1 - 30.0);
    assert!(board(&play).drag.is_some_and(|drag| drag.moved));
    play.pointer_moved(to.0, to.1);
    play.pointer_released(to.0, to.1);
    assert_eq!(waste_top(&play), Some(card("6S")));
    assert!(board(&play).motion.is_none(), "a drop does not slide the card again");
    // A card that does not fit goes back and nothing changes.
    let king = at(&play, place(19), 0);
    play.pointer_pressed(king.0, king.1);
    assert!(board(&play).drag.is_none(), "a card that does not fit cannot be picked up");
}

#[test]
fn tripeaks_a_clicked_card_slides_to_the_waste() {
    let mut records = records();
    records.last.animations = true;
    let mut play = peaks_with(records, places("", "7H", false, &[(18, "6S")]));
    let point = at(&play, place(18), 0);
    click(&mut play, point);
    let motion = board(&play).motion.as_ref().expect("the card slides");
    assert_eq!(motion.flights.len(), 1);
    assert_eq!(motion.flights[0].pile, WASTE);
}

#[test]
fn tripeaks_a_hint_names_a_play_and_the_reader_keys_read_the_free_cards() {
    let mut play = peaks("", "7H", &[(18, "6S"), (19, "KD")]);
    press(&mut play, Key::H);
    assert_eq!(board(&play).cursor, place(18));
    assert!(said(&mut play).iter().any(|words| words == "Play the 6 of spades to the waste"));
    press(&mut play, Key::T);
    let read = said(&mut play);
    assert!(read.iter().any(|words| words == "Peak card, row 4, place 1, 6 of spades"));
    assert!(read.iter().any(|words| words == "Peak card, row 4, place 2, king of diamonds"));
    assert!(read.iter().any(|words| words == "Stock, empty"));
    press(&mut play, Key::W);
    assert!(said(&mut play).iter().any(|words| words == "Waste, 1 card, 7 of hearts"));
    press(&mut play, Key::F);
    assert!(said(&mut play).iter().any(|words| words.starts_with("2 of 28 cards left")));
}

#[test]
fn tripeaks_undo_restores_the_cards_turned_up_and_the_run() {
    let mut play = peaks("", "7H", &[(9, "~4C"), (18, "6S"), (19, "5H")]);
    press(&mut play, Key::ENTER);
    press(&mut play, Key::ENTER);
    assert!(board(&play).session.table().pile(place(9)).cards()[0].up);
    assert_eq!(board(&play).session.game().run(), Some(2));
    ctrl(&mut play, Key::Z);
    ctrl(&mut play, Key::Z);
    assert!(!board(&play).session.table().pile(place(9)).cards()[0].up);
    assert_eq!(board(&play).session.game().run(), Some(0));
    assert_eq!(board(&play).session.game().score(), Some(0));
}

#[test]
fn tripeaks_the_strip_shows_the_cards_left_and_the_run_and_has_five_buttons() {
    let mut play = peaks("", "7H", &[(18, "6S"), (19, "5H")]);
    press(&mut play, Key::ENTER);
    let numbers = board(&play).strip_numbers();
    let named: Vec<&str> = numbers.iter().map(|(name, _)| *name).collect();
    assert_eq!(named, ["Score", "Left", "Run", "Time"]);
    assert_eq!(numbers[1].1, "1");
    assert_eq!(numbers[2].1, "1");
    assert_eq!(StripButton::ALL.len(), 5);
    assert!(!StripButton::ALL.iter().any(|button| button.label().contains("itself")));
}

#[test]
fn tripeaks_clearing_the_peaks_wins_without_the_kings_rising() {
    let mut records = records();
    records.last.animations = true;
    let mut play = peaks_with(records, places("", "7H", false, &[(18, "6S")]));
    press(&mut play, Key::ENTER);
    assert_eq!(board(&play).phase, Phase::Over, "no foundations, so no kings to raise");
    assert_eq!(board(&play).card.as_ref().map(|card| card.kind), Some(CardKind::Won));
    assert!(said(&mut play).iter().any(|words| words.starts_with("You won in")));
}

#[test]
fn tripeaks_a_game_with_no_play_and_no_stock_is_lost() {
    let mut play = peaks("~2S", "7H", &[(18, "KD")]);
    press(&mut play, Key::S);
    assert_eq!(board(&play).card.as_ref().map(|card| card.kind), Some(CardKind::Stuck));
    assert!(said(&mut play).iter().any(|words| words.starts_with("No moves left")));
}

#[test]
fn tripeaks_the_reader_pressing_a_free_card_plays_it() {
    let mut play = peaks("", "7H", &[(18, "6S"), (19, "KD")]);
    play.press_pile(place(18), 1);
    assert_eq!(waste_top(&play), Some(card("6S")));
}

#[test]
fn pyramid_a_click_on_a_free_king_takes_it() {
    let mut play = pyramid("~2S", "", &[(26, "KD"), (27, "3C")]);
    let point = at(&play, place(26), 0);
    click(&mut play, point);
    assert_eq!(board(&play).session.table().pile(DISCARD).len(), 1);
    assert!(board(&play).held.is_none());
    assert!(said(&mut play).iter().any(|words| words == "Removed the king of diamonds"));
}

#[test]
fn pyramid_a_click_holds_a_card_and_a_click_on_its_partner_takes_both() {
    let mut play = pyramid("~2S", "", &[(25, "6C"), (26, "7H"), (27, "9S")]);
    let six = at(&play, place(25), 0);
    let seven = at(&play, place(26), 0);
    let nine = at(&play, place(27), 0);
    click(&mut play, six);
    assert_eq!(board(&play).held, Some(Held { from: place(25), count: 1 }));
    assert!(
        said(&mut play).iter().any(|words| words == "Holding the 6 of clubs, 1 place takes it")
    );
    click(&mut play, nine);
    assert_eq!(
        board(&play).held,
        Some(Held { from: place(27), count: 1 }),
        "a card that does not make 13 is held instead"
    );
    assert_eq!(board(&play).session.done_moves().len(), 0);
    click(&mut play, nine);
    assert!(board(&play).held.is_none(), "a click on the held card lets it go");
    click(&mut play, six);
    click(&mut play, seven);
    assert_eq!(board(&play).session.table().pile(DISCARD).len(), 2);
    assert_eq!(board(&play).session.table().pile(place(25)).len(), 0);
    assert_eq!(board(&play).session.table().pile(place(26)).len(), 0);
    assert!(board(&play).held.is_none());
    assert!(said(&mut play).iter().any(|words| words == "Paired 6 of clubs and 7 of hearts"));
    assert_eq!(board(&play).session.game().score(), Some(5));
}

#[test]
fn pyramid_a_card_with_no_partner_is_held_all_the_same() {
    let mut play = pyramid("", "", &[(26, "2C"), (27, "3S")]);
    let point = at(&play, place(26), 0);
    click(&mut play, point);
    assert_eq!(board(&play).held, Some(Held { from: place(26), count: 1 }));
    assert!(
        said(&mut play).iter().any(|words| words == "Holding the 2 of clubs, no place takes it")
    );
}

#[test]
fn pyramid_the_waste_top_pairs_with_a_card_of_the_pyramid() {
    let mut play = pyramid("", "5C 8D", &[(27, "5S")]);
    let waste = at(&play, WASTE, 0);
    let card_5 = at(&play, place(27), 0);
    click(&mut play, waste);
    assert_eq!(board(&play).held, Some(Held { from: WASTE, count: 1 }));
    click(&mut play, card_5);
    assert_eq!(board(&play).session.table().pile(DISCARD).len(), 2);
    assert_eq!(waste_top(&play), Some(card("5C")), "the card under the 8 is the waste's top now");
}

#[test]
fn pyramid_a_card_dragged_onto_its_partner_takes_both_and_does_not_slide() {
    let mut records = records();
    records.last.animations = true;
    let table = places("~2S", "", true, &[(25, "6C"), (26, "7H"), (27, "9S")]);
    let mut play = pyramid_with(records, Passes::Three, table);
    let six = at(&play, place(25), 0);
    let seven = at(&play, place(26), 0);
    play.pointer_pressed(six.0, six.1);
    play.pointer_moved(six.0 + 20.0, six.1 - 30.0);
    play.pointer_moved(seven.0, seven.1);
    play.pointer_released(seven.0, seven.1);
    assert_eq!(board(&play).session.table().pile(DISCARD).len(), 2);
    assert!(board(&play).motion.is_none(), "a drop does not slide the cards again");
    assert_eq!(board(&play).session.done_moves(), [Move::Pair { a: place(25), b: place(26) }]);
}

#[test]
fn pyramid_a_covered_card_says_so_and_the_stock_turns_and_goes_back() {
    let mut play = pyramid("~4S", "", &[(15, "6C"), (21, "7H"), (22, "8H"), (27, "9H")]);
    let covered = upper(&play, place(15));
    click(&mut play, covered);
    assert!(board(&play).held.is_none());
    assert_eq!(said(&mut play), ["That card is covered by another"]);
    let stock = at(&play, STOCK, 0);
    click(&mut play, stock);
    assert_eq!(waste_top(&play), Some(card("4S")));
    click(&mut play, stock);
    assert_eq!(board(&play).session.table().pile(STOCK).len(), 1, "the waste went back");
    assert_eq!(board(&play).session.game().passes_left(), Some(2));
    assert!(said(&mut play).iter().any(|words| words == "Turned the waste back into the stock"));
}

#[test]
fn pyramid_one_pass_leaves_the_stock_empty_for_good() {
    let table = places("~4S", "", true, &[(27, "9S")]);
    let mut play = pyramid_with(records(), Passes::One, table);
    press(&mut play, Key::S);
    said(&mut play);
    press(&mut play, Key::S);
    assert!(said(&mut play).iter().any(|words| words.contains("cannot be turned")));
}

#[test]
fn pyramid_the_arrows_visit_the_free_cards_the_waste_and_the_stock_and_enter_holds_and_pairs() {
    let mut play = pyramid("~2S", "7H", &[(26, "6C"), (27, "9S")]);
    assert_eq!(board(&play).cursor, place(26));
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, place(27));
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, WASTE);
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, STOCK);
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, place(26));
    press(&mut play, Key::ENTER);
    assert_eq!(board(&play).held, Some(Held { from: place(26), count: 1 }));
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, place(27), "the arrows are free while a card is held");
    press(&mut play, Key::RIGHT);
    assert_eq!(board(&play).cursor, WASTE);
    said(&mut play);
    press(&mut play, Key::ENTER);
    assert_eq!(board(&play).session.table().pile(DISCARD).len(), 2, "6 and 7 make 13");
    assert!(board(&play).held.is_none());
    assert!(board(&play).session.game().free_piles().contains(&board(&play).cursor));
}

#[test]
fn pyramid_escape_lets_go_of_the_held_card_and_then_leaves() {
    let mut play = pyramid("~2S", "", &[(26, "6C"), (27, "9S")]);
    press(&mut play, Key::SPACE);
    assert!(board(&play).held.is_some());
    said(&mut play);
    press(&mut play, Key::ESCAPE);
    assert!(board(&play).held.is_none());
    assert_eq!(said(&mut play), ["Canceled"]);
    assert_eq!(play.screen(), Screen::Table);
    press(&mut play, Key::ESCAPE);
    assert_eq!(play.screen(), Screen::Menu);
}

#[test]
fn pyramid_enter_takes_a_king_and_turns_the_stock() {
    let mut play = pyramid("~4S", "", &[(26, "KC"), (27, "9S")]);
    press(&mut play, Key::ENTER);
    assert_eq!(board(&play).session.table().pile(DISCARD).len(), 1);
    press(&mut play, Key::END);
    assert_eq!(board(&play).cursor, STOCK);
    press(&mut play, Key::ENTER);
    assert_eq!(waste_top(&play), Some(card("4S")));
}

#[test]
fn pyramid_a_hint_names_a_pair_and_rings_both_cards() {
    let mut play = pyramid("", "", &[(26, "6C"), (27, "7S")]);
    press(&mut play, Key::H);
    assert_eq!(board(&play).hint, Some(Move::Pair { a: place(26), b: place(27) }));
    assert_eq!(board(&play).cursor, place(26));
    assert!(said(&mut play).iter().any(|words| words == "Pair 6 of clubs and 7 of spades"));
}

#[test]
fn pyramid_the_reader_pressing_a_card_holds_it_and_pressing_its_partner_pairs() {
    let mut play = pyramid("", "", &[(26, "6C"), (27, "7S")]);
    play.press_pile(place(26), 1);
    assert_eq!(board(&play).held, Some(Held { from: place(26), count: 1 }));
    play.press_pile(place(27), 1);
    assert_eq!(board(&play).session.table().pile(DISCARD).len(), 2);
}

#[test]
fn pyramid_taking_the_last_cards_wins_and_the_strip_counts_cards_and_passes() {
    let mut records = records();
    records.last.animations = true;
    let table = places("", "", true, &[(26, "6C"), (27, "7S")]);
    let mut play = pyramid_with(records, Passes::Unlimited, table);
    let numbers = board(&play).strip_numbers();
    let named: Vec<&str> = numbers.iter().map(|(name, _)| *name).collect();
    assert_eq!(named, ["Score", "Left", "Passes", "Time"]);
    assert_eq!((numbers[1].1.as_str(), numbers[2].1.as_str()), ("2", "no limit"));
    press(&mut play, Key::ENTER);
    press(&mut play, Key::RIGHT);
    press(&mut play, Key::ENTER);
    assert_eq!(board(&play).card.as_ref().map(|card| card.kind), Some(CardKind::Won));
    assert_eq!(board(&play).phase, Phase::Over);
    assert!(said(&mut play).iter().any(|words| words.contains("score 530")));
}

#[test]
fn pyramid_a_game_with_nothing_left_to_take_is_lost() {
    let table = places("", "", true, &[(26, "2C"), (27, "3S")]);
    let play = pyramid_with(records(), Passes::One, table);
    assert_eq!(board(&play).session.game().status(), Status::Lost);
}

#[test]
fn the_menu_chooses_tripeaks_and_pyramid_with_their_options() {
    let mut records = records();
    records.last.game = Kind::TriPeaks;
    records.last.wrap = false;
    let mut play = Play::new(records, None, Random::seeded(1), Some(2), (960.0, 680.0));
    assert!(play.rows().contains(&MenuRow::Wrap));
    play.activate(MenuRow::NewDeal);
    assert_eq!(*board(&play).session.deal(), Deal::TriPeaks { seed: 2, wrap: false });
    assert_eq!(board(&play).cursor.kind, PileKind::Column, "the cursor starts on a free card");
    play.go_menu();
    play.pick(MenuRow::Games, 4);
    play.pick(MenuRow::Passes, 2);
    play.activate(MenuRow::NewDeal);
    assert!(play.dealing().is_none());
    assert_eq!(board(&play).kind(), Kind::Pyramid);
    assert!(matches!(board(&play).session.deal(), Deal::Pyramid { passes: Passes::Unlimited, .. }));
}

#[test]
fn a_menu_tile_click_chooses_each_of_the_five_games() {
    let mut play = fresh();
    for (index, kind) in Kind::ALL.iter().enumerate() {
        let tile = play.menu_plan().tiles[index].middle();
        play.pointer_pressed(tile.0, tile.1);
        assert_eq!(play.chosen(), *kind);
    }
}

#[test]
fn a_saved_game_of_tripeaks_and_of_pyramid_comes_back_with_its_run_and_passes() {
    for deal in [PEAKS, PYRAMID] {
        let mut play = Play::new(records(), None, Random::seeded(1), None, (960.0, 680.0));
        play.start_with(Session::new(deal).unwrap());
        for _ in 0..6 {
            let Some(&mv) = board(&play).session.game().legal_moves().last() else { break };
            let mut session = board(&play).session.clone();
            session.play(mv);
            play.start_with(session);
        }
        let saved = play.saved_game().game.expect("a game under way");
        let again = Play::new(records(), Some(saved), Random::seeded(1), None, (960.0, 680.0));
        let (one, two) = (board(&play), board(&again));
        assert_eq!(one.session.table(), two.session.table());
        assert_eq!(one.session.game().score(), two.session.game().score());
        assert_eq!(one.session.game().run(), two.session.game().run());
        assert_eq!(one.session.game().passes_left(), two.session.game().passes_left());
    }
}

/// The keys the lab test console/desktop-games presses: Enter deals
/// Klondike; from its table Esc and Up seven times reach the games, and
/// Right three times and Enter deal TriPeaks; from that table, whose menu
/// has fewer rows, Esc, Up five times, Right and Enter deal Pyramid.
#[test]
fn the_lab_tests_keys_deal_klondike_then_tripeaks_then_pyramid() {
    let mut play = fresh();
    let keys = |play: &mut Play, keys: &[Key]| {
        for &key in keys {
            press(play, key);
        }
        play.advance(Duration::from_secs(3));
    };
    keys(&mut play, &[Key::ENTER]);
    assert_eq!(board(&play).kind(), Kind::Klondike);
    keys(&mut play, &[Key::ESCAPE]);
    keys(&mut play, &[Key::UP; 7]);
    assert_eq!(play.rows()[play.focus()], MenuRow::Games);
    keys(&mut play, &[Key::RIGHT, Key::RIGHT, Key::RIGHT, Key::ENTER]);
    assert_eq!((play.screen(), board(&play).kind()), (Screen::Table, Kind::TriPeaks));
    keys(&mut play, &[Key::ESCAPE]);
    keys(&mut play, &[Key::UP; 5]);
    assert_eq!(play.rows()[play.focus()], MenuRow::Games);
    keys(&mut play, &[Key::RIGHT, Key::ENTER]);
    assert_eq!((play.screen(), board(&play).kind()), (Screen::Table, Kind::Pyramid));
}
