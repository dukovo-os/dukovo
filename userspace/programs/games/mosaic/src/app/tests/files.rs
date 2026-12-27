// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window keeps: the board at every move, and what is said when
//! that fails.

use std::fs;
use std::path::PathBuf;

use dukui::stored::{self, Turn};
use dukui::testing::Answer;
use serde_json::Value as Json;

use super::*;
use crate::kept::UnderWay;

/// The app before it starts, and its folder.
fn with_folder() -> (TestApp, PathBuf) {
    let app = TestApp::new(mosaic());
    let folder = app.data_folder();
    (app, folder)
}

#[test]
fn a_board_is_kept_at_every_move() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.run(AppCommand::ReplaceGame(Some(BoardSize::Small)));
    app.settle();
    press(&mut app, Cell { x: 4, y: 4 });
    let kept = UnderWay::read(&folder).expect("a board is kept").seen();
    assert_eq!(crate::say::rows(&kept), table(&mut app).rows);
}

#[test]
fn a_board_from_before_waits_on_the_home_page() {
    let (app, folder) = with_folder();
    let game = samples::played(Size::Small, 5, samples::HERON, 0.5, 100);
    let kept = UnderWay::of(&game);
    stored::write(&folder, &kept).expect("it is written");
    let mut app = at_evening(app);
    app.expect(
        Role::Label,
        "You closed the window in the middle of a board. It is just as you left it.",
    );
    app.press("Enter");
    app.settle();
    assert_eq!(table(&mut app).rows, crate::say::rows(&game.seen()));
    assert_eq!(status(&mut app).seconds, 100);
}

#[test]
fn damaged_files_are_told_of_once_and_kept_under_another_name() {
    let (app, folder) = with_folder();
    fs::write(folder.join("results.toml"), "no results").expect("the folder is there");
    fs::write(folder.join("under-way.toml"), "no board").expect("the folder is there");
    let mut app = at_evening(app);
    for _ in 0..2 {
        let is_told = |app: &mut TestApp| {
            app.has(Role::Heading, "Your statistics could not be read")
                || app.has(Role::Heading, "Your board under way could not be read")
        };
        assert!(is_told(&mut app));
        app.click(Role::Button, "Go on after the notice");
        app.settle();
    }
    app.expect_none(Role::Button, "Go on after the notice");
    let aside = fs::read(folder.join("results.damaged.toml")).expect("it is there");
    assert_eq!(aside, b"no results");
}

#[test]
fn a_write_that_fails_is_told_of_once_and_the_board_goes_on() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    // A folder in the file's place fails the write as a full disk does.
    fs::create_dir(folder.join("under-way.toml")).expect("the folder is there");
    app.run(AppCommand::ReplaceGame(Some(BoardSize::Small)));
    app.settle();
    press(&mut app, Cell { x: 4, y: 4 });
    app.expect(Role::Heading, "Your games can’t be kept");
    app.click(Role::Button, "Go on after the notice");
    app.settle();
    let safe = table(&mut app).safe(10);
    press(&mut app, safe[0]);
    assert_eq!(table(&mut app).status, "playing");
    app.expect_none(Role::Heading, "Your games can’t be kept");
}

#[test]
fn a_board_in_another_window_is_brought_here() {
    let (app, folder) = with_folder();
    let game = samples::played(Size::Small, 5, samples::HERON, 0.5, 100);
    stored::write(&folder, &UnderWay::of(&game)).expect("it is written");
    let other = Turn::take(&folder, "window").expect("nobody plays yet");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "This board is open in another window");
    app.press("Enter");
    app.settle();
    app.expect(Role::Label, "Asking for the board…");
    other.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    assert_eq!(table(&mut app).rows, crate::say::rows(&game.seen()));
}

/// What a client's moves did is kept as they are made, not as they show.
#[test]
fn a_window_closed_while_a_clients_moves_show_keeps_what_they_did() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    let game = samples::played(Size::Small, 5, samples::HERON, 0.5, 100);
    app.run(BookCommand::Keep(Arc::clone(&game)));
    app.run(AppCommand::GoOn);
    app.settle();
    let grid = game.grid();
    let safe =
        (0..grid.len()).map(|at| grid.cell(at)).filter(|&cell| !samples::is_mine(&game, cell));
    let safe: Vec<Json> =
        safe.map(|cell| json!({ "row": cell.y + 1, "column": cell.x + 1 })).collect();
    for tiles in safe.chunks(50) {
        let _call = app.mcp_call("mosaic.open", json!({ "tiles": tiles }));
        if app.card().is_some() {
            app.answer_card(Answer::Allow);
        }
    }
    app.expect_none(Role::Button, "Next board");
    app.window(0).close();
    app.settle();
    let results = stored::read::<Results>(&folder).expect("it can be read").value;
    let results = results.expect("the win was recorded");
    assert_eq!((results.helped.won, results.pictures.len()), (1, 1));
    assert!(UnderWay::read(&folder).is_none(), "nothing is left to go on with");
}

/// Two files are written when a game ends. The one that says how it ended
/// comes first: whatever stops the computer between the two, the board or
/// its end is there.
#[test]
fn a_board_whose_end_can_not_be_kept_is_there_at_the_next_start() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    let game = samples::played(Size::Small, 5, samples::HERON, 0.5, 100);
    app.run(BookCommand::Keep(Arc::clone(&game)));
    app.run(AppCommand::GoOn);
    app.settle();
    // A folder in the file's place fails the write as a full disk does.
    fs::create_dir(folder.join("results.toml")).expect("nothing was recorded yet");
    clear(&mut app, 10);
    app.settle();
    assert_eq!(table(&mut app).status, "won");
    assert!(UnderWay::read(&folder).is_some(), "the board waits for a disk that takes its end");
}

/// Another window that asks gets the board as it is, whether the game's
/// window is there to give it back or only the Preferences window is.
#[test]
fn a_board_is_let_go_of_for_another_window() {
    for is_closed in [false, true] {
        let (app, folder) = with_folder();
        let mut app = at_evening(app);
        let game = samples::played(Size::Small, 5, samples::HERON, 0.5, 100);
        app.run(BookCommand::Keep(Arc::clone(&game)));
        app.run(AppCommand::GoOn);
        app.run(AppCommand::ShowPreferences);
        app.settle();
        if is_closed {
            app.window(0).close();
            app.settle();
        }
        assert!(Turn::take(&folder, "window").is_err(), "this app has it");
        Turn::ask(&folder, "window").expect("the folder can be written");
        app.settle();
        app.advance(Duration::from_secs(3));
        app.settle();
        let turn = Turn::take(&folder, "window");
        assert!(turn.is_ok(), "it was let go of, with the window closed: {is_closed}");
        let kept = UnderWay::read(&folder).expect("the board is there").seen();
        assert_eq!(kept.tiles, game.seen().tiles);
    }
}

#[test]
fn a_game_played_after_start_over_is_there_after_undo_and_after_redo() {
    let mut app = with_book(&samples::results());
    let folder = app.data_folder();
    let kept = || stored::read::<Results>(&folder).expect("the file can be read").value;
    let game = samples::lost().0;
    let with_it = |mut results: Results| {
        results.record(&game.seen(), samples::december(25));
        Some(results)
    };
    app.run(BookCommand::StartOver);
    app.run(BookCommand::Ended(game.clone()));
    app.settle();
    assert_eq!(kept(), with_it(Results::default()));
    app.press("Ctrl+Z");
    app.settle();
    assert_eq!(kept(), with_it(samples::results()));
    app.press("Ctrl+Shift+Z");
    app.settle();
    assert_eq!(kept(), with_it(Results::default()));
}
