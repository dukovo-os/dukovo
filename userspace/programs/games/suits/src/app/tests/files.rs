// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window keeps, and what it says where it can't.

use std::fs;
use std::path::PathBuf;

use dukui::stored::{self, Turn};

use super::*;
use crate::app::book::Row;
use crate::kept::{Ended, UnderWay};
use crate::rules::Kind;

/// The app before it starts, and its folder.
fn with_folder() -> (TestApp, PathBuf) {
    let app = TestApp::new(suits());
    let folder = app.data_folder();
    (app, folder)
}

/// The games that `folder` holds.
fn games(folder: &std::path::Path) -> Vec<Game> {
    let found = stored::read::<UnderWay>(folder).expect("the file can be read");
    found.value.map_or_else(Vec::new, |under_way| under_way.games)
}

#[test]
fn five_games_are_kept_after_each_move_and_wait_for_the_next_start() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    let begun = [
        samples::played(samples::KLONDIKE, 6, 20),
        samples::careless(samples::SPIDER, 7, 9),
        samples::played(samples::FREE_CELL, 40_128, 5),
        samples::played(samples::TRI_PEAKS, 5, 4),
        samples::played(samples::PYRAMID, 3, 6),
    ];
    for game in &begun {
        app.run(BookCommand::Keep(Arc::new(game.clone())));
    }
    app.run(AppCommand::GoOnWith { game: Kind::FreeCell, moves: 5 });
    app.run(AppCommand::Move(1));
    app.settle();
    app.window(0).close();
    app.settle();
    let kept = games(&folder);
    assert_eq!(kept.len(), 5);
    let moves = |kind| kept.iter().find(|game| game.kind() == kind).map(|it| it.history.at());
    assert_eq!((moves(Kind::FreeCell), moves(Kind::Klondike)), (Some(6), Some(20)));
    let under_way = UnderWay { games: kept };
    drop(app);

    let (app, folder) = with_folder();
    stored::write(&folder, &under_way).expect("it is written");
    let mut app = at_evening(app);
    app.run(PreferencesCommand::Kind(Kind::FreeCell));
    app.settle();
    app.press("Enter");
    app.settle();
    let stands = status(&mut app);
    assert_eq!((stands.page.as_str(), stands.moves), ("table", 6));
    assert_eq!(stands.under_way.len(), 5);
}

#[test]
fn a_damaged_file_is_told_of_once_and_kept_under_another_name() {
    let (app, folder) = with_folder();
    fs::write(folder.join("under-way.toml"), "no games").expect("the folder is there");
    let mut app = at_evening(app);
    app.expect(Role::Label, "The file is damaged. It was put aside as “under-way.damaged.toml”.");
    let aside = fs::read(folder.join("under-way.damaged.toml")).expect("it is there");
    assert_eq!(aside, b"no games");
    app.click(Role::Button, "Go on after the notice");
    app.expect_none(
        Role::Label,
        "The file is damaged. It was put aside as “under-way.damaged.toml”.",
    );
}

#[test]
fn a_disk_that_takes_no_more_is_told_of_once_and_the_game_goes_on() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.run(PreferencesCommand::Kind(Kind::TriPeaks));
    app.run(AppCommand::NewGame(None));
    app.settle();
    // Nothing can be written over a folder, as nothing can on a full disk.
    fs::remove_file(folder.join("under-way.toml")).expect("the new game was kept");
    fs::create_dir(folder.join("under-way.toml")).expect("the folder is there");
    app.run(AppCommand::Move(1));
    app.settle();
    app.expect(Role::Heading, "Your games can’t be kept");
    app.click(Role::Button, "Go on after the notice");
    app.run(AppCommand::Move(1));
    app.settle();
    app.expect_none(Role::Heading, "Your games can’t be kept");
    assert_eq!(status(&mut app).moves, 2);
}

#[test]
fn a_second_program_with_the_folder_plays_and_keeps_nothing() {
    let (app, folder) = with_folder();
    let _other = Turn::take(&folder, "other").expect("nobody plays yet");
    let mut app = at_evening(app);
    app.click(Role::Button, "Go on after the notice");
    app.run(PreferencesCommand::Kind(Kind::Pyramid));
    app.run(AppCommand::NewGame(None));
    app.run(AppCommand::Move(1));
    app.settle();
    assert_eq!(status(&mut app).moves, 1);
    assert!(!folder.join("under-way.toml").exists());
    let emptied = app.mcp_call("book.start-over", json!({}));
    app.settle();
    let emptied = emptied.result();
    assert!(emptied.is_error() && emptied.text().contains("another screen"), "{emptied:?}");
}

#[test]
fn the_counts_of_the_version_before_are_taken_over() {
    let (app, folder) = with_folder();
    let old = r#"{"stats":{"klondike-draw1-standard":{"played":12,"won":5,"streak":1,
        "longest":3,"best_time":200,"fewest_moves":120}}}"#;
    fs::write(folder.join("stats.json"), old).expect("the folder is there");
    let mut app = at_evening(app);
    let rows: Vec<Row> = app.query_id("book.statistics", json!({})).expect("the book answers");
    assert_eq!(rows.iter().map(|row| (row.played, row.won)).collect::<Vec<_>>(), [(12, 5)]);
    assert!(folder.join("stats.json").exists(), "the older version finds its file again");
}

/// The time since the last move is kept as the person leaves the window: the
/// computer may be turned off there.
#[test]
fn the_time_is_kept_as_the_person_leaves() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    let game = long_game();
    app.run(BookCommand::Keep(Arc::clone(&game)));
    app.run(AppCommand::GoOnWith { game: Kind::Klondike, moves: 58 });
    app.window(0).set_focused(true);
    app.settle();
    app.advance(Duration::from_secs(20));
    app.window(0).set_focused(false);
    app.settle();
    let kept = &games(&folder)[0];
    assert!(kept.played_ms >= game.played_ms + 18_000, "{} ms", kept.played_ms);
}

/// Two files are written when a game ends. The one that says how it ended
/// comes first: whatever stops the computer between the two, the game or its
/// end is there.
#[test]
fn a_game_whose_end_can_not_be_kept_is_there_at_the_next_start() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.set_reduce_motion(true);
    let game = samples::played(samples::TRI_PEAKS, 5, 1_000);
    let mut before = game.clone();
    before.history.go_to(game.history.at() - 1);
    let moves = before.history.table().moves();
    let last = moves.iter().position(|mv| game.history.moves().last() == Some(mv));
    let last = last.expect("the last move is allowed");
    app.run(BookCommand::Keep(Arc::new(before)));
    app.run(AppCommand::GoOnWith { game: Kind::TriPeaks, moves: 0 });
    app.settle();
    fs::create_dir(folder.join("results.toml")).expect("nothing was counted yet");
    app.run(AppCommand::Move(last as u32 + 1));
    app.settle();
    assert!(status(&mut app).won);
    assert_eq!(games(&folder).len(), 1, "the game waits for a disk that takes its end");
}

#[test]
fn a_game_played_after_start_over_is_there_after_undo_and_after_redo() {
    let mut app = with_book(&samples::results());
    let folder = app.data_folder();
    let kept = || stored::read::<Results>(&folder).expect("the file can be read").value;
    let game = Ended {
        choice: samples::FREE_CELL,
        number: 40_128,
        won: true,
        moves: 90,
        played_ms: 240_000,
        helped: false,
        day: None,
    };
    let with_it = |mut results: Results| {
        results.record(&game);
        Some(results)
    };
    // In the window of the statistics: on the table Ctrl+Z takes a move back.
    app.run(AppCommand::ShowStatistics);
    let _ = app.window(1);
    app.run(BookCommand::StartOver);
    app.run(BookCommand::Ended(game));
    app.settle();
    assert_eq!(kept(), with_it(Results::default()));
    app.press("Ctrl+Z");
    app.settle();
    assert_eq!(kept(), with_it(samples::results()));
    app.press("Ctrl+Shift+Z");
    app.settle();
    assert_eq!(kept(), with_it(Results::default()));
}
