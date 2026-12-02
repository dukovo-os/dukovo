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
use crate::records::Records;
use crate::rules::{Move, PileKind, Status, Table};
use crate::session::Playing;
use crate::testing::{card, column, table};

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
    assert!(
        strip_buttons(Kind::Klondike, 960.0).iter().any(|(button, _)| *button == StripButton::Undo)
    );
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
fn clock_turns_a_card_for_a_space_or_a_click_on_the_table_and_can_play_itself() {
    let mut records = records();
    records.last.game = Kind::Clock;
    let mut play = Play::new(records, None, Random::seeded(1), Some(2), (960.0, 680.0));
    play.activate(MenuRow::NewDeal);
    assert_eq!(board(&play).cursor, PileId::new(PileKind::Clock, 12));
    press(&mut play, Key::SPACE);
    assert_eq!(board(&play).session.game().moves_made(), 1);
    let next = board(&play).session.game().clock().unwrap().next_pile();
    let point = at(&play, next, board(&play).session.table().pile(next).len() - 1);
    click(&mut play, point);
    assert_eq!(board(&play).session.game().moves_made(), 2);
    // Every move is forced, so a click on another pile, or on the table
    // between them, turns the next card too.
    let other = PileId::new(PileKind::Clock, (next.number + 3) % 12);
    let point = at(&play, other, board(&play).session.table().pile(other).len() - 1);
    click(&mut play, point);
    assert_eq!(board(&play).session.game().moves_made(), 3);
    click(&mut play, (12.0, 660.0));
    assert_eq!(board(&play).session.game().moves_made(), 4);
    if board(&play).session.game().status() == Status::Playing {
        press(&mut play, Key::A);
        assert!(board(&play).auto);
        let before = board(&play).session.game().moves_made();
        play.advance(Duration::from_millis(1200));
        assert!(board(&play).session.game().moves_made() > before);
    }
}

#[test]
fn clock_has_no_undo_and_no_hint_in_its_strip() {
    assert_eq!(
        StripButton::of(Kind::Clock),
        [StripButton::Auto, StripButton::NewDeal, StripButton::Menu]
    );
    assert!(!StripButton::of(Kind::Spider).contains(&StripButton::Auto));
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
    let game = Game { deal: DEAL, done: vec![Move::Turn], undone: Vec::new(), seconds: 3 };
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
