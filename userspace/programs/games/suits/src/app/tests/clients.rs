// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an AI client can do: play a whole game with no window but the
//! queries, read what a person sees and nothing else, and lose no game of a
//! person's.

use dukui::testing::Answer;
use serde_json::Value as Json;

use super::*;
use crate::rules::{Choice, Deal, Event, KINDS, Kind, Move};
use crate::solver::{Answer as Solved, solve};

/// Calls `id` as a client, with the person's yes to a card if one asks.
fn call(app: &mut TestApp, id: &str, arguments: Json) -> Result<String, String> {
    let call = app.mcp_call(id, arguments);
    app.settle();
    if app.card().is_some() {
        app.answer_card(Answer::Allow);
        app.settle();
    }
    let result = call.result();
    if result.is_ok() { Ok(result.text().to_owned()) } else { Err(result.text().to_owned()) }
}

/// The app with the first game of `choice` that has this number under way.
fn with_game(choice: Choice, number: u64) -> (TestApp, Game) {
    with_game_in(app(), choice, number)
}

fn with_game_in(mut app: TestApp, choice: Choice, number: u64) -> (TestApp, Game) {
    let game = Game::new(Deal { choice, number }, None).expect("the deal is one there is");
    app.set_reduce_motion(true);
    app.run(PreferencesCommand::Finishes(false));
    app.run(PreferencesCommand::Kind(choice.kind()));
    app.run(BookCommand::Keep(Arc::new(game.clone())));
    app.settle();
    (app, game)
}

#[test]
fn a_client_plays_a_game_to_its_end_with_commands_and_queries_alone() {
    let (mut app, mut game) = with_game(samples::PYRAMID, 3);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let Solved::Won(way) = solve(game.history.table(), 5_000, &stop) else {
        panic!("the deal has a way to win that is found");
    };
    for mv in way {
        let moves = game.history.table().moves();
        let at = moves.iter().position(|other| *other == mv).expect("the move is allowed");
        let offered: Vec<MoveSaid> = app.query_id("suits.moves", json!({})).expect("it may read");
        assert_eq!(offered.len(), moves.len());
        assert_eq!(offered[at].number as usize, at + 1);
        let table = call(&mut app, "suits.move", json!({ "value": at + 1 })).expect("it may play");
        assert!(table.contains("piles"), "it hears how the table is now: {table}");
        game.history.play(mv).expect("the move is allowed");
    }
    let ended = status(&mut app);
    assert!(ended.won && ended.helped, "{ended:?}");
    let statistics = call(&mut app, "book.statistics", json!({})).expect("it may read");
    assert!(!statistics.contains("\"won\":1"), "a client's win is not the person's: {statistics}");
}

#[test]
fn a_number_that_is_no_move_is_refused_with_words() {
    let (mut app, _) = with_game(samples::FREE_CELL, 40_128);
    for number in [0, 9_999] {
        let refused = call(&mut app, "suits.move", json!({ "value": number }));
        assert!(refused.is_err(), "{number}: {refused:?}");
    }
    assert_eq!(status(&mut app).moves, 0);
}

#[test]
fn a_client_goes_back_and_gets_a_hint_and_both_mark_the_game() {
    let (mut app, _) = with_game(samples::TRI_PEAKS, 5);
    app.run(AppCommand::Move(1));
    app.run(AppCommand::Move(1));
    assert!(!status(&mut app).helped, "the person's own moves mark nothing");
    call(&mut app, "suits.hint", json!({})).expect("it may ask");
    assert!(status(&mut app).helped);
    call(&mut app, "suits.undo", json!({})).expect("it may go back");
    assert_eq!(status(&mut app).moves, 1);
    call(&mut app, "suits.go-back-to", json!({ "value": 0 })).expect("it may go back");
    let stands = status(&mut app);
    assert_eq!((stands.moves, stands.helped), (0, true), "no way takes the mark off");
}

#[test]
fn a_client_starts_a_game_only_where_none_would_be_lost() {
    let (mut app, _) = with_game(samples::FREE_CELL, 40_128);
    app.run(BookCommand::Keep(long_game()));
    app.run(PreferencesCommand::Kind(Kind::Klondike));
    app.settle();
    let kept = status(&mut app);
    let refused = call(&mut app, "suits.new-game", json!({})).expect_err("a game is under way");
    assert!(refused.contains("replace-game"), "{refused}");
    assert_eq!(status(&mut app), kept);
    assert!(app.card().is_none(), "the person is not asked about it");
    app.run(PreferencesCommand::Deals(crate::preferences::Deals::Any));
    call(&mut app, "suits.replace-game", json!({})).expect("the person said yes");
    assert_eq!(status(&mut app).moves, 0);
}

#[test]
fn replacing_a_game_and_emptying_the_statistics_ask_every_time() {
    let (mut app, _) = with_game(samples::FREE_CELL, 40_128);
    app.run(BookCommand::Keep(long_game()));
    app.run(PreferencesCommand::Kind(Kind::Klondike));
    app.settle();
    for id in ["suits.replace-game", "book.start-over"] {
        app.relax_for_client("Test", id);
        let call = app.mcp_call(id, json!({}));
        app.settle();
        assert!(app.card().is_some(), "{id} asks");
        app.answer_card(Answer::Deny);
        app.settle();
        assert!(call.result().is_error());
    }
    assert!(status(&mut app).moves > 0);
}

/// The person's yes is to what they read: which solitaire, and what goes.
#[test]
fn the_question_for_a_client_says_what_would_be_lost() {
    let (mut app, _) = with_game_in(with_book(&samples::results()), samples::FREE_CELL, 40_128);
    let mut asked = |id: &str, given| {
        let _call = app.mcp_call(id, given);
        app.settle();
        let shown = format!("{:?}", app.card().expect("the person is asked"));
        app.answer_card(Answer::Deny);
        app.settle();
        shown
    };
    let shown = asked("suits.replace-game", json!({ "value": "tri-peaks" }));
    assert!(shown.contains("Solitaire: TriPeaks"), "{shown}");
    let shown = asked("suits.replace-game", json!({}));
    assert!(shown.contains("the solitaire that shows"), "{shown}");
    let shown = asked("book.start-over", json!({}));
    assert!(shown.contains(" won") && shown.contains("Days"), "{shown}");
}

/// A client can not see the ring around the card, so it is told the move.
#[test]
fn a_client_hears_the_hint_it_asked_for() {
    let (mut app, game) = with_game(samples::TRI_PEAKS, 5);
    app.run(AppCommand::GoOn);
    app.settle();
    let hint = call(&mut app, "suits.hint", json!({})).expect("it may ask");
    let moves = game.history.table().moves().len();
    let told = (1..=moves).any(|number| hint.contains(&format!("\"number\":{number}")));
    assert!(told, "{hint}");
}

#[test]
fn what_only_the_person_does_is_not_offered() {
    let (mut app, _) = with_game(samples::KLONDIKE, 6);
    let shown = status(&mut app);
    let not_offered = [
        "suits.replace",
        "suits.go-on-with",
        "suits.go-back-there",
        "suits.send-on",
        "suits.pick-up",
        "suits.show-where",
        "suits.press",
        "suits.choose",
        "suits.lift",
        "suits.put-down",
        "suits.found",
        "suits.hinted",
        "preferences.any-deal",
        "book.keep",
        "book.put-back",
        "book.ended",
        "book.forget",
    ];
    for id in not_offered {
        assert!(call(&mut app, id, json!({})).is_err(), "{id} is offered");
    }
    assert_eq!(status(&mut app), shown);
}

/// All that the app tells of the game on its table: to a client by its
/// queries, to a screen reader, and as a picture.
fn told(app: &mut TestApp, picture: &str) -> (Standing, TableSaid, Vec<MoveSaid>, Vec<String>) {
    app.settle();
    app.snapshot_in(picture, Variants::DEFAULT.as_checksums());
    let table = app.query_id("suits.table", json!({})).expect("the window answers");
    let moves = app.query_id("suits.moves", json!({})).expect("the window answers");
    let read = app.announcements().iter().map(|said| said.text.clone()).collect();
    (status(app), table, moves, read)
}

/// Two games of each solitaire that differ only in the cards that lie face
/// down are told alike everywhere, at the deal and after moves that turn no
/// card.
#[test]
fn nothing_the_app_tells_gives_away_a_card_that_lies_face_down() {
    for kind in KINDS {
        let deal = Deal { choice: Choice::first(kind), number: 7 };
        let mut worlds = Vec::new();
        for world in 0..2 {
            let mut game = Game::new(deal, None).expect("the deal is one there is");
            if world == 1 {
                game.history.shuffle_hidden(&mut Random::from_seed(99));
            }
            let mut app = app();
            app.set_reduce_motion(true);
            app.run(PreferencesCommand::Finishes(false));
            app.run(BookCommand::Keep(Arc::new(game.clone())));
            app.run(AppCommand::GoOnWith { game: kind, moves: 0 });
            let name = format!("two-worlds-{}", kind_name(kind));
            let mut all = vec![told(&mut app, &name)];
            let table = *game.history.table();
            let turns_none = |mv: &Move| {
                let mut after = game.history.clone();
                let is_turn = |event: &Event| matches!(event, Event::Turned { .. });
                *mv != Move::Stock
                    && after.play(*mv).is_ok_and(|events| !events.iter().any(is_turn))
            };
            if let Some(at) = table.moves().iter().position(turns_none) {
                app.run(AppCommand::Move(at as u32 + 1));
                all.push(told(&mut app, &format!("{name}-moved")));
            }
            worlds.push(all);
        }
        assert_eq!(worlds[0], worlds[1], "{kind:?}");
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Klondike => "klondike",
        Kind::Spider => "spider",
        Kind::FreeCell => "free-cell",
        Kind::TriPeaks => "tri-peaks",
        Kind::Pyramid => "pyramid",
    }
}

#[test]
fn a_deal_of_freecell_that_there_is_not_is_refused_and_changes_nothing() {
    let mut app = app();
    let first = status(&mut app);
    for deal in [0, 1_000_000] {
        let choices = json!({ "game": "free-cell", "deal": deal });
        let refused = call(&mut app, "preferences.set-choices", choices);
        let why = refused.expect_err("there is no such deal");
        assert!(why.contains("999,999"), "it hears which there are: {why}");
        assert_eq!(status(&mut app), first, "deal {deal}");
    }
    let choices = json!({ "game": "free-cell", "deal": 999_999 });
    call(&mut app, "preferences.set-choices", choices).expect("the last deal is one");
}
