// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an AI client can do: read how the games stand, begin one, and build
//! walls. It never steers, loses no game of a person's and takes no mark
//! off.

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
    let mut app = with_walls(Mode::Journey);
    app.run(BookCommand::Keep(samples::kept(samples::played(65))));
    app.settle();
    let status = call(&mut app, "rubble.status", json!({})).expect("it may read");
    assert!(status.contains("Level 8 · Keystone"), "{status}");
    assert!(status.contains("bricks are left"), "{status}");
    let statistics = call(&mut app, "book.statistics", json!({})).expect("it may read");
    assert!(statistics.contains("21300"), "{statistics}");
}

#[test]
fn a_client_starts_a_game_only_where_none_would_be_lost() {
    let mut app = with_walls(Mode::Journey);
    let choices = json!({ "speed": "fast", "level": 3 });
    call(&mut app, "preferences.set-choices", choices).expect("it may");
    call(&mut app, "rubble.new-game", json!({ "value": "journey" })).expect("nothing is lost");
    let begun = status(&mut app);
    assert_eq!(begun.game.as_deref(), Some("The journey · Fast"));
    assert!(begun.paused, "the person sends the ball");

    app.run(AppCommand::GoHome);
    app.run(BookCommand::Keep(samples::kept(samples::played(65))));
    app.settle();
    let kept = status(&mut app);
    let refused = call(&mut app, "rubble.new-game", json!({})).expect_err("a game is under way");
    assert!(refused.contains("replace-game"), "{refused}");
    assert_eq!(status(&mut app), kept);
    call(&mut app, "rubble.replace-game", json!({})).expect("the person said yes");
    assert_eq!(status(&mut app).score, 0);
}

#[test]
fn a_client_builds_a_wall_and_hears_what_is_wrong_by_line() {
    let mut app = with_walls(Mode::Walls);
    let text = "rubble 1\nname: Arch\nplace: Summit\n\n................\n..cc............\n";
    call(&mut app, "walls.make-wall", json!({ "text": text })).expect("it reads");
    let walls = call(&mut app, "walls.walls", json!({})).expect("it may read");
    assert!(walls.contains("\"wall\":\"arch\"") && walls.contains("castle"), "{walls}");
    let arch = call(&mut app, "walls.wall", json!({ "wall": "arch" })).expect("it may read");
    assert!(arch.contains("line 6, column 3"), "{arch}");
    app.expect(Role::GridCell, "Arch, Summit. Not finished yet.");

    let wrong = text.replace("..cc....", "..cx....");
    let refused = call(&mut app, "walls.change-wall", json!({ "wall": "arch", "text": wrong }));
    assert!(refused.expect_err("x is no brick").contains("Line 6"));

    let good = text.replace("................\n..cc", "..cc............\n..cc");
    call(&mut app, "walls.change-wall", json!({ "wall": "arch", "text": good })).expect("it may");
    app.settle();
    app.expect(Role::GridCell, "Arch, Summit. Made by Test.");
}

#[test]
fn taking_a_wall_out_giving_a_game_up_and_starting_over_ask_every_time() {
    let mut app = with_walls(Mode::Walls);
    app.run(BookCommand::Keep(samples::kept(samples::played(65))));
    app.settle();
    let asked = [
        ("rubble.replace-game", json!({})),
        ("book.start-over", json!({})),
        ("walls.remove-wall", json!({ "value": "castle" })),
    ];
    for (id, arguments) in asked {
        app.relax_for_client("Test", id);
        let call = app.mcp_call(id, arguments);
        app.settle();
        assert!(app.card().is_some(), "{id} asks");
        app.answer_card(Answer::Deny);
        app.settle();
        assert!(call.result().is_error());
    }
    assert!(status(&mut app).score > 0);
    let walls = call(&mut app, "walls.walls", json!({})).expect("it may read");
    assert!(walls.contains("castle"), "{walls}");
}

/// A client can't have what steers, helps, or takes a mark away.
#[test]
fn nothing_that_plays_or_helps_is_offered_to_a_client() {
    let mut app = flying();
    for id in ["preferences.solid-ground", "preferences.lives", "rubble.go-on", "rubble.try-it"] {
        assert!(call(&mut app, id, json!({ "value": true })).is_err(), "{id}");
    }
}

#[test]
fn a_level_that_can_not_be_chosen_is_refused_and_changes_nothing() {
    let mut app = with_walls(Mode::Journey);
    for level in [0, 9, 25, 255] {
        let refused = call(&mut app, "preferences.set-choices", json!({ "level": level }));
        assert!(refused.is_err(), "level {level}: {refused:?}");
        assert!(app.find(Role::RadioButton, "Level 8 · Keystone").is_checked(), "level {level}");
    }
    call(&mut app, "preferences.set-choices", json!({ "level": 7 })).expect("it is reached");
}

#[test]
fn a_client_changes_no_wall_that_the_person_is_building() {
    let mut app = with_walls(Mode::Walls);
    app.click(Role::GridCell, "Two towers, Quarry. Cleared · 4,120.");
    app.run(AppCommand::ChangeWall);
    app.settle();
    let text = "rubble 1\nname: Mine\nplace: Summit\n\ncccccccccccccccc\n";
    let change = json!({ "wall": "two-towers", "text": text });
    let refused = call(&mut app, "walls.change-wall", change.clone());
    assert!(refused.is_err(), "{refused:?}");
    assert!(call(&mut app, "walls.remove-wall", json!({ "value": "two-towers" })).is_err());
    app.run(AppCommand::GoHome);
    app.settle();
    call(&mut app, "walls.change-wall", change).expect("nobody builds it now");
}

#[test]
fn a_client_hears_that_the_games_are_in_another_window() {
    let app = TestApp::new(rubble());
    let folder = app.data_folder();
    let other = dukui::stored::Turn::take(&folder, "window").expect("nobody plays yet");
    let mut app = at_evening(app);
    let text = "rubble 1\nname: Arch\nplace: Summit\n\ncccccccccccccccc\n";
    let calls = [
        ("rubble.new-game", json!({})),
        ("rubble.replace-game", json!({})),
        ("walls.make-wall", json!({ "text": text })),
    ];
    for (id, arguments) in calls {
        assert!(call(&mut app, id, arguments).is_err(), "{id}");
    }
    assert!(!folder.join("walls/arch.rubble").exists());
    // What the other window did meanwhile is seen once the games are here.
    std::fs::create_dir_all(folder.join("walls")).expect("the folder is there");
    std::fs::write(folder.join("walls/theirs.rubble"), text).expect("it is written");
    app.press("Enter");
    app.settle();
    other.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    let walls = call(&mut app, "walls.walls", json!({})).expect("it may read");
    assert!(walls.contains("theirs"), "{walls}");
}

#[test]
fn a_client_that_shows_the_game_leaves_the_wall_that_is_built_whole() {
    let mut app = with_walls(Mode::Walls);
    app.run(BookCommand::Keep(samples::kept(samples::played(65))));
    app.run(AppCommand::NewWall);
    app.settle();
    call(&mut app, "rubble.resume", json!({})).expect("a game is under way");
    assert_eq!(status(&mut app).page, "field");
    // A key right after a client's change is not meant for what it shows.
    app.advance(Duration::from_secs(1));
    app.press("Escape");
    app.settle();
    let home = status(&mut app);
    assert_eq!((home.page.as_str(), home.game.is_some()), ("home", true));
}
