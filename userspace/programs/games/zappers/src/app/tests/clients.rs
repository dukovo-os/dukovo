// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an AI client can do: read how the games stand and begin one. It
//! never flies, loses no game of a person's and takes no mark off.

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
    let status = call(&mut app, "zappers.status", json!({})).expect("it may read");
    assert!(status.contains("\"page\":\"home\"") && status.contains("Chevron"), "{status}");
    let statistics = call(&mut app, "book.statistics", json!({})).expect("it may read");
    assert!(statistics.contains("42180"), "{statistics}");
}

#[test]
fn a_client_starts_a_game_only_where_none_would_be_lost_and_the_person_goes_on() {
    let mut app = app();
    call(&mut app, "preferences.set-choices", json!({ "speed": "fast" })).expect("it may");
    call(&mut app, "zappers.new-game", json!({ "value": "first-star" })).expect("nothing is lost");
    let begun = status(&mut app);
    assert_eq!(begun.game.as_deref(), Some("Stages · Fast"));
    app.expect(Role::Heading, "Paused");
    app.advance(Duration::from_secs(20));
    assert_eq!(status(&mut app), begun, "no ship is lost while nobody is at the keys");

    app.run(AppCommand::GoHome);
    app.run(BookCommand::Keep(samples::long_game()));
    app.settle();
    let kept = status(&mut app);
    let refused = call(&mut app, "zappers.new-game", json!({})).expect_err("a game is under way");
    assert!(refused.contains("replace-game"), "{refused}");
    let refused = call(&mut app, "zappers.play-stage", json!({ "value": 1 })).expect_err("too");
    assert!(refused.contains("replace-game"), "{refused}");
    assert_eq!(status(&mut app), kept);
    assert!(app.card().is_none(), "the person is not asked about it");
    call(&mut app, "zappers.replace-game", json!({})).expect("the person said yes");
    assert_eq!(status(&mut app).score, 0);
}

#[test]
fn a_client_plays_no_stage_that_was_not_reached() {
    let mut app = app();
    let refused = call(&mut app, "zappers.play-stage", json!({ "value": 9 }));
    assert!(refused.expect_err("nobody was there").contains("Not reached yet"));
    let refused = call(&mut app, "zappers.new-game", json!({ "value": "endless" }));
    assert!(refused.expect_err("it comes later").contains("after stage 20"));
}

#[test]
fn a_number_out_of_its_range_is_refused_and_changes_nothing() {
    let mut app = with_results();
    let numbers = [
        ("preferences.ships", 2),
        ("preferences.ships", 10),
        ("preferences.game-speed", 59),
        ("preferences.game-speed", 101),
        ("preferences.mouse-speed", 201),
        ("zappers.play-stage", 0),
        ("zappers.play-stage", 21),
    ];
    let before = status(&mut app);
    for (id, value) in numbers {
        assert!(call(&mut app, id, json!({ "value": value })).is_err(), "{id} {value}");
    }
    assert_eq!(status(&mut app), before);
    app.run(AppCommand::StartFromTheFirst);
    app.settle();
    app.click(Role::Button, "New game");
    app.settle();
    let now = status(&mut app);
    assert_eq!((now.ships, now.helped), (3, false));
}

#[test]
fn a_client_hears_that_the_game_is_in_another_window() {
    let app = TestApp::new(zappers());
    let turn = dukui::stored::Turn::take(&app.data_folder(), "window");
    let _other = turn.expect("nobody plays yet");
    let mut app = at_evening(app);
    let starts = [
        ("zappers.new-game", json!({})),
        ("zappers.replace-game", json!({ "value": "first-star" })),
        ("zappers.play-stage", json!({ "value": 1 })),
    ];
    for (id, given) in starts {
        let refused = call(&mut app, id, given).expect_err("nothing starts here");
        assert!(refused.contains("another window"), "{id}: {refused}");
    }
}

#[test]
fn replacing_a_game_and_emptying_the_statistics_ask_every_time() {
    let mut app = with_results();
    for id in ["zappers.replace-game", "book.start-over"] {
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

/// The person's yes is to what they read: where the new game starts.
#[test]
fn the_question_for_a_client_says_which_game_starts() {
    let mut app = with_results();
    let mut asked = |given| {
        let _call = app.mcp_call("zappers.replace-game", given);
        app.settle();
        let shown = format!("{:?}", app.card().expect("the person is asked"));
        app.answer_card(Answer::Deny);
        app.settle();
        shown
    };
    let shown = asked(json!({ "value": "first-star" }));
    assert!(shown.contains("Where it starts: The first star"), "{shown}");
    let shown = asked(json!({}));
    assert!(shown.contains("after the last boss beaten"), "{shown}");
}

#[test]
fn the_statistics_are_not_emptied_while_another_window_has_them() {
    let app = TestApp::new(zappers());
    let turn = dukui::stored::Turn::take(&app.data_folder(), "window");
    let _other = turn.expect("nobody plays yet");
    let mut app = at_evening(app);
    let refused = call(&mut app, "book.start-over", json!({})).expect_err("they are elsewhere");
    assert!(refused.contains("another window"), "{refused}");
}

/// A client can show a game, and only the person goes on with it, flies or
/// sends the Zap.
#[test]
fn a_client_does_not_play() {
    let mut app = with_results();
    call(&mut app, "zappers.resume", json!({})).expect("it may show the game");
    app.expect(Role::Heading, "Paused");
    let shown = status(&mut app);
    let not_offered = [
        "zappers.go-on",
        "zappers.go-on-in",
        "zappers.onward",
        "zappers.pause-or-go-on",
        "zappers.zap",
        "zappers.stands",
        "zappers.counts",
        "zappers.play-again",
        "preferences.nothing-hits",
        "preferences.ships",
        "book.keep",
        "book.put-back",
        "book.ended",
        "book.cleared",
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
    app.run(PreferencesCommand::NothingHits(true));
    app.press("Enter");
    app.advance(Duration::from_millis(300));
    app.run(PreferencesCommand::NothingHits(false));
    for id in ["zappers.pause", "zappers.go-home", "zappers.resume"] {
        call(&mut app, id, json!({})).expect("it may");
        assert!(status(&mut app).helped, "after {id}");
    }
}

/// Commands at random, a third of them a client's, break nothing.
#[test]
fn a_thousand_steps_at_random() {
    let explore = dukui::testing::Explore::steps(1_000).client(33).fresh(zappers);
    app().explore(explore);
}
