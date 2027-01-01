// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an AI client can do: read how the games stand and begin one. It
//! never steers, loses no game of a person's and takes no mark off.

use dukui::testing::Answer;
use serde_json::Value as Json;

use super::*;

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

#[test]
fn a_client_reads_the_status_and_the_statistics() {
    let mut app = with_results();
    let status = call(&mut app, "meander.status", json!({})).expect("it may read");
    assert!(status.contains("\"page\":\"home\"") && status.contains("The game is on."), "{status}");
    let statistics = call(&mut app, "book.statistics", json!({})).expect("it may read");
    assert!(statistics.contains("1480"), "{statistics}");
}

#[test]
fn a_client_starts_a_game_only_where_none_would_be_lost() {
    let mut app = app();
    call(&mut app, "preferences.set-choices", json!({ "speed": "fast" })).expect("it may");
    call(&mut app, "meander.new-game", json!({ "value": "classic" })).expect("nothing is lost");
    let begun = status(&mut app);
    assert_eq!(begun.game.as_deref(), Some("Classic · Fast · Walls"));
    assert!(begun.paused, "the person makes the first turn");

    app.run(BookCommand::Keep(long_game()));
    app.run(AppCommand::GoHome);
    app.run(BookCommand::Keep(long_game()));
    app.settle();
    let kept = status(&mut app);
    let refused = call(&mut app, "meander.new-game", json!({})).expect_err("a game is under way");
    assert!(refused.contains("replace-game"), "{refused}");
    assert_eq!(status(&mut app), kept);
    assert!(app.card().is_none(), "the person is not asked about it");
    call(&mut app, "meander.replace-game", json!({})).expect("the person said yes");
    assert_eq!(status(&mut app).score, 0);
}

#[test]
fn replacing_a_game_and_emptying_the_statistics_ask_every_time() {
    let mut app = with_results();
    for id in ["meander.replace-game", "book.start-over"] {
        app.relax_for_client("Test", id);
        let call = app.mcp_call(id, json!({}));
        app.settle();
        assert!(app.card().is_some(), "{id} asks");
        app.answer_card(Answer::Deny);
        app.settle();
        assert!(call.result().is_error());
    }
    assert!(status(&mut app).score > 0);
}

/// The person's yes is to what they read: which game takes the place.
#[test]
fn the_question_for_a_client_says_which_game_starts() {
    let mut app = with_results();
    let mut asked = |given| {
        let _call = app.mcp_call("meander.replace-game", given);
        app.settle();
        let shown = format!("{:?}", app.card().expect("the person is asked"));
        app.answer_card(Answer::Deny);
        app.settle();
        shown
    };
    let shown = asked(json!({ "value": "mazes" }));
    assert!(shown.contains("a new one: Mazes"), "{shown}");
    let shown = asked(json!({}));
    assert!(shown.contains("chosen on its home page"), "{shown}");
}

#[test]
fn the_statistics_are_not_emptied_while_a_terminal_has_them() {
    let app = TestApp::new(meander());
    let turn = dukui::stored::Turn::take(&app.data_folder(), "terminal");
    let _terminal = turn.expect("nobody plays yet");
    let mut app = at_evening(app);
    let refused = call(&mut app, "book.start-over", json!({})).expect_err("they are elsewhere");
    assert!(refused.contains("terminal"), "{refused}");
}

/// A client can show a game, and only the person goes on with it, turns the
/// snake or hears where the berry is.
#[test]
fn a_client_does_not_play() {
    let mut app = with_results();
    call(&mut app, "meander.resume", json!({})).expect("it may show the game");
    app.expect(Role::Heading, "Paused");
    let shown = status(&mut app);
    let not_offered = [
        "meander.go-on",
        "meander.onward",
        "meander.where-is-berry",
        "meander.moves",
        "meander.stands",
        "meander.play-again",
        "preferences.no-edges",
        "preferences.tries",
        "book.keep",
        "book.put-back",
        "book.ended",
    ];
    for id in not_offered {
        let refused = call(&mut app, id, json!({}));
        assert!(refused.is_err(), "{id} is offered");
    }
    assert_eq!(status(&mut app), shown);
}

/// Neither the person nor a client has a way to take the mark off a game.
#[test]
fn a_mark_stays_whatever_a_client_does() {
    let mut app = app();
    app.run(PreferencesCommand::NoEdges(true));
    app.press("Enter");
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_millis(300));
    app.run(PreferencesCommand::NoEdges(false));
    for id in ["meander.pause", "meander.go-home", "meander.resume"] {
        call(&mut app, id, json!({})).expect("it may");
        assert!(status(&mut app).helped, "after {id}");
    }
}

/// The dark of a night maze is as dark for a client as for the person.
#[test]
fn a_client_reads_nothing_of_a_night_maze_that_the_person_does_not_see() {
    let mut app = with_results();
    let night = crate::rules::Choice::Maze { number: 16, speed: crate::rules::Speed::Normal };
    let mut game = samples::game(night);
    game.darken();
    let seen = game.seen();
    assert!(seen.tiles.iter().any(Option::is_none));
    app.run(BookCommand::Keep(Arc::new(game)));
    app.settle();
    let says = status(&mut app).says;
    let from_seen: Vec<String> =
        crate::say::status(&seen).iter().map(super::super::words::said).collect();
    assert_eq!(says, from_seen, "all it reads is made of what is seen");
}

/// Commands at random, a third of them a client's, break nothing.
#[test]
fn a_thousand_steps_at_random() {
    let explore = dukui::testing::Explore::steps(1_000).client(33).fresh(meander);
    app().explore(explore.skip("meander.save-picture"));
}
