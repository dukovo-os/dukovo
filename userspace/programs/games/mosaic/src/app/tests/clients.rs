// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an AI client can do: play a board as it is seen, which marks it as
//! played with help. It loses no board of a person's, takes no mark off, and
//! reads nothing about a mine that the person doesn't see.

use dukui::testing::Answer;
use serde_json::Value as Json;

use super::*;
use crate::rules::tests::other_world;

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

/// The tiles as a call names them.
fn places(cells: &[Cell]) -> Json {
    let place = |cell: &Cell| json!({ "row": cell.y + 1, "column": cell.x + 1 });
    json!({ "tiles": cells.iter().map(place).collect::<Vec<_>>() })
}

/// The board as a client's query or command answers with it.
fn answered(answer: &str) -> Table {
    let json: Json = serde_json::from_str(answer).expect("the answer is JSON");
    let json = json.get("value").cloned().unwrap_or(json);
    let rows = json["rows"].as_array().expect("rows").iter();
    Table {
        rows: rows.map(|row| row.as_str().unwrap_or_default().to_owned()).collect(),
        mines_left: json["mines_left"].as_i64().unwrap_or_default() as i32,
        status: json["status"].as_str().unwrap_or_default().to_owned(),
    }
}

#[test]
fn a_client_clears_a_board_by_its_calls_alone() {
    let mut app = app();
    call(&mut app, "mosaic.new-game", json!({ "value": "medium" })).expect("nothing is lost");
    let first = places(&[Cell { x: 8, y: 8 }]);
    let mut board = answered(&call(&mut app, "mosaic.open", first).expect("it may"));
    for _ in 0..200 {
        if board.status != "playing" {
            break;
        }
        let mut safe = board.safe(40);
        safe.truncate(50);
        board = answered(&call(&mut app, "mosaic.open", places(&safe)).expect("it may"));
    }
    assert_eq!(board.status, "won", "{:?}", board.rows);
    app.advance(Duration::from_secs(60));
    app.settle();
    let status = status(&mut app);
    assert!(status.helped, "{status:?}");
    let results = results(&app);
    assert_eq!((results.all().won, results.helped.won), (0, 1), "it counts apart");
}

#[test]
fn a_call_that_names_no_tile_of_the_board_says_what_there_is() {
    let mut app = app();
    call(&mut app, "mosaic.new-game", json!({ "value": "small" })).expect("nothing is lost");
    let beyond = call(&mut app, "mosaic.open", places(&[Cell { x: 9, y: 0 }]));
    assert!(beyond.is_err_and(|it| it.contains("9 rows and 9 columns")));
    let none = call(&mut app, "mosaic.flag", json!({ "tiles": [] }));
    assert!(none.is_err());
    let many = vec![Cell { x: 0, y: 0 }; 51];
    let many = call(&mut app, "mosaic.open", places(&many));
    assert!(many.is_err_and(|it| it.contains("at most 50")));
    assert!(!status(&mut app).helped, "nothing was done");
}

#[test]
fn a_client_starts_a_board_only_where_none_would_be_lost() {
    let mut app = with(samples::played(Size::Small, 5, samples::HERON, 0.5, 100));
    let kept = table(&mut app);
    let refused = call(&mut app, "mosaic.new-game", json!({})).expect_err("a board is under way");
    assert!(refused.contains("replace-game"), "{refused}");
    assert_eq!(table(&mut app), kept);
    call(&mut app, "mosaic.replace-game", json!({})).expect("the person said yes");
    assert_eq!(table(&mut app).status, "waiting");
}

#[test]
fn replacing_a_board_and_emptying_the_statistics_ask_every_time() {
    let mut app = with(samples::played(Size::Small, 5, samples::HERON, 0.5, 100));
    for id in ["mosaic.replace-game", "book.start-over"] {
        app.relax_for_client("Test", id);
        let call = app.mcp_call(id, json!({}));
        app.settle();
        assert!(app.card().is_some(), "{id} asks");
        app.answer_card(Answer::Deny);
        app.settle();
        assert!(call.result().is_error());
    }
    assert!(table(&mut app).count('0') > 0);
}

#[test]
fn the_question_for_a_client_says_what_would_be_lost() {
    let mut app = with(samples::played(Size::Small, 5, samples::HERON, 0.5, 100));
    let mut asked = |id: &str, given| {
        let _call = app.mcp_call(id, given);
        app.settle();
        let shown = format!("{:?}", app.card().expect("the person is asked"));
        app.answer_card(Answer::Deny);
        app.settle();
        shown
    };
    let shown = asked("mosaic.replace-game", json!({ "value": "large" }));
    assert!(shown.contains("Size: Large"), "{shown}");
    let shown = asked("mosaic.replace-game", json!({}));
    assert!(shown.contains("the size chosen on its home page"), "{shown}");
    let shown = asked("book.start-over", json!({}));
    assert!(shown.contains("cleared") && shown.contains("Pictures"), "{shown}");
}

/// The half second after an end is for the person's last hasty press. A
/// client that asks for a board then gets one.
#[test]
fn a_client_starts_a_board_right_after_an_end() {
    let mut app = with(samples::played(Size::Small, 5, samples::HERON, 0.5, 10));
    clear(&mut app, 10);
    assert_eq!(table(&mut app).status, "won");
    call(&mut app, "mosaic.new-game", json!({})).expect("nothing is lost");
    assert_eq!(table(&mut app).status, "waiting");
}

/// A client that waits for its board to be laid hears it when the person
/// leaves that board.
#[test]
fn a_client_whose_board_is_left_while_it_is_laid_is_told_so() {
    let mut app = waiting(BoardSize::Large);
    let call = app.mcp_call("mosaic.open", places(&[Cell { x: 8, y: 8 }]));
    app.answer_card(Answer::Allow);
    app.run(AppCommand::GoHome);
    app.settle();
    let result = call.result();
    assert!(result.is_error() || result.text().contains("rows"), "{}", result.text());
}

/// While the board is in another window there is none to be had here, which
/// a client hears instead of a yes to nothing.
#[test]
fn a_client_hears_that_the_boards_are_in_another_window() {
    let app = TestApp::new(mosaic());
    let folder = app.data_folder();
    let _other = dukui::stored::Turn::take(&folder, "other").expect("nobody plays yet");
    let mut app = at_evening(app);
    let refused = call(&mut app, "mosaic.new-game", json!({})).expect_err("there is none here");
    assert!(refused.contains("another window"), "{refused}");
}

#[test]
fn what_only_a_person_does_is_not_offered() {
    let mut app = with(samples::played(Size::Small, 5, samples::HERON, 0.5, 100));
    let shown = status(&mut app);
    for id in [
        "mosaic.go-on-anyway",
        "mosaic.start-again",
        "mosaic.press",
        "mosaic.onward",
        "mosaic.save-picture",
        "book.keep",
        "book.put-back",
        "book.ended",
    ] {
        assert!(call(&mut app, id, json!({})).is_err(), "{id} is offered");
    }
    assert_eq!(status(&mut app), shown);
}

/// Two boards that differ only in mines nobody can know of are the same to
/// every eye: a client's queries, the screen reader's names, and the
/// picture on the screen, for which both are held to one file.
#[test]
fn two_worlds_that_differ_in_mines_are_told_and_drawn_alike() {
    let one = samples::played(Size::Medium, 9, samples::KOI, 0.4, 60);
    let other = Arc::new(other_world(&one));
    assert_eq!(one.seen(), other.seen());
    let tell = |game: &Arc<Game>| {
        let mut app = with(Arc::clone(game));
        app.snapshot_in("two-worlds", Variants::DEFAULT.as_checksums());
        let grid = game.grid();
        let names: Vec<String> = (0..grid.len())
            .map(|at| {
                let cell = grid.cell(at);
                let name = format!("Row {}, column {},", cell.y + 1, cell.x + 1);
                app.find_containing(Role::GridCell, &name).text()
            })
            .collect();
        let why = call(&mut app, "mosaic.why", json!({})).expect("it may read");
        let from_client = call(&mut app, "mosaic.board", json!({})).expect("it may read");
        (status(&mut app), table(&mut app), names, why, from_client)
    };
    assert_eq!(tell(&one), tell(&other));
}

/// Commands at random, a third of them a client's, break nothing.
#[test]
fn a_thousand_steps_at_random() {
    let explore = dukui::testing::Explore::steps(1_000).client(33).fresh(mosaic);
    app().explore(explore.skip("mosaic.save-picture"));
}
