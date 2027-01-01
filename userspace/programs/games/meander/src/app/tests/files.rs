// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window keeps, and the terminal that has the same files.

use std::fs;
use std::path::{Path, PathBuf};

use dukui::stored::{self, NoTurn, Turn};

use super::*;
use crate::kept::UnderWay;
use crate::preferences::Preferences;
use crate::rules::Speed;

/// The app before it starts, and its folder, which a terminal has too.
fn with_folder() -> (TestApp, PathBuf) {
    let app = TestApp::new(meander());
    let folder = app.data_folder();
    (app, folder)
}

/// Keeps a game of over a minute in `folder`.
fn keep_long_game(folder: &Path) {
    let game = UnderWay { game: Some(Game::clone(&long_game())) };
    stored::write(folder, &game).expect("it is written");
}

/// The time of the game that `folder` holds.
fn played(folder: &Path) -> u64 {
    UnderWay::read(folder).expect("a game is kept").seen().played_ms
}

#[test]
fn a_game_is_kept_at_a_pause_and_every_ten_seconds_of_play() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.press("Enter");
    app.press_code(KeyCode::ArrowUp);
    // Round and round in the middle of the garden.
    let round = [KeyCode::ArrowLeft, KeyCode::ArrowDown, KeyCode::ArrowRight, KeyCode::ArrowUp];
    for turn in round.iter().cycle().take(64) {
        app.press_code(*turn);
        app.advance(Duration::from_millis(200));
    }
    app.settle();
    let by_itself = played(&folder);
    assert!((9_000..=12_800).contains(&by_itself), "{by_itself} ms");
    app.press("Space");
    app.settle();
    assert!(played(&folder) > by_itself);
}

#[test]
fn a_window_that_closes_keeps_the_game_as_it_stood() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.press("Enter");
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_millis(900));
    app.window(0).close();
    app.settle();
    let played = played(&folder);
    assert!(played > 500, "{played} ms");
    drop(app);
    assert!(Turn::take(&folder, "terminal").is_ok(), "the turn went with the app");
}

#[test]
fn a_game_from_before_waits_on_the_home_page() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let mut app = at_evening(app);
    app.expect(
        Role::Label,
        "You closed the window in the middle of a game. It is just as you left it.",
    );
    app.press("Enter");
    assert_eq!(status(&mut app).score, long_game().seen().score);
}

#[test]
fn damaged_files_are_told_of_once_and_kept_under_another_name() {
    let (app, folder) = with_folder();
    fs::write(folder.join("results.toml"), "no results").expect("the folder is there");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "Your statistics could not be read");
    app.expect(Role::Label, "The file is damaged. It was put aside as “results.damaged.toml”.");
    let aside = fs::read(folder.join("results.damaged.toml")).expect("it is there");
    assert_eq!(aside, b"no results");
    app.click(Role::Button, "Go on after the notice");
    app.expect_none(Role::Heading, "Your statistics could not be read");
}

#[test]
fn a_folder_that_cannot_be_written_is_told_of_once_and_games_go_on() {
    let (app, folder) = with_folder();
    fs::create_dir(folder.join("turn.lock")).expect("the folder is there");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "Your games can’t be kept");
    app.click(Role::Button, "Go on after the notice");
    app.press("Enter");
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_millis(400));
    assert!(!status(&mut app).paused);
}

#[test]
fn a_game_in_a_terminal_is_brought_here() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let terminal = Turn::take(&folder, "terminal").expect("nobody plays yet");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "This game goes on in a terminal");
    app.press("Enter");
    app.settle();
    app.expect(Role::Label, "Asking for the game…");
    assert_eq!(Turn::asked(&folder).as_deref(), Some("window"));
    terminal.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    let here = status(&mut app);
    assert_eq!((here.page.as_str(), here.paused), ("garden", true));
    assert_eq!(here.score, long_game().seen().score);
}

#[test]
fn no_key_starts_a_game_while_a_terminal_has_the_games() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let _terminal = Turn::take(&folder, "terminal").expect("nobody plays yet");
    let mut app = at_evening(app);
    app.press("Ctrl+N");
    app.settle();
    assert_eq!(status(&mut app).page, "home");
    assert_eq!(Turn::asked(&folder), None);
    app.run(AppCommand::Onward);
    app.settle();
    app.run(AppCommand::Onward);
    app.settle();
    assert_eq!(status(&mut app).page, "home");
    assert_eq!(Turn::asked(&folder).as_deref(), Some("window"));
}

#[test]
fn what_was_chosen_in_a_terminal_comes_over_with_the_game() {
    let (app, folder) = with_folder();
    let terminal = Turn::take(&folder, "terminal").expect("nobody plays yet");
    let mut app = at_evening(app);
    let there = Preferences { speed: Speed::Fast, ..Preferences::default() };
    stored::write(&folder, &there).expect("it is written");
    app.press("Enter");
    app.settle();
    terminal.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    app.run(PreferencesCommand::Flowers(false));
    // They are written once nothing changed for half a second.
    app.advance(Duration::from_secs(1));
    app.settle();
    let found = stored::read::<Preferences>(&folder).expect("the file can be read");
    assert_eq!(found.value, Some(Preferences { flowers: false, ..there }));
}

#[test]
fn a_terminal_that_asks_gets_the_game_as_it_stands() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.press("Enter");
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_millis(700));
    let taken = Turn::take(&folder, "terminal").expect_err("the window has it");
    assert_eq!(taken, NoTurn::Theirs("window".to_owned()));
    assert!(is_let_go(&mut app, &folder));
    let _terminal = Turn::take(&folder, "terminal").expect("the window let go");
    let played = played(&folder);
    assert!(played >= 600, "{played} ms: it paused and wrote before it let go");
}

/// Has a terminal ask for the game, and waits until the window let it go.
fn is_let_go(app: &mut TestApp, folder: &Path) -> bool {
    Turn::ask(folder, "terminal").expect("the folder can be written");
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(20));
        app.advance(Duration::from_millis(50));
        app.settle();
    }
    app.has(Role::Heading, "This game goes on in a terminal")
}

#[test]
fn a_terminal_gets_the_game_after_a_lost_try_too() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.run(AppCommand::PlayMaze);
    app.settle();
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_secs(5));
    app.settle();
    assert!(app.has(Role::Group, "Tries, 2"), "the snake ran into the wall");
    assert!(is_let_go(&mut app, &folder));
}

/// With the game's window closed and the preferences open nobody gives the
/// game back, which is written already.
#[test]
fn a_terminal_gets_the_game_with_only_the_preferences_open() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let mut app = at_evening(app);
    app.run(AppCommand::ShowPreferences);
    app.settle();
    app.window(0).close();
    app.settle();
    Turn::ask(&folder, "terminal").expect("the folder can be written");
    app.settle();
    app.advance(Duration::from_secs(3));
    app.settle();
    assert!(Turn::take(&folder, "terminal").is_ok(), "it was let go of");
}

/// Two files are written when a game ends. The one that says how it ended
/// comes first: whatever stops the computer between the two, the game or its
/// end is there.
#[test]
fn a_game_whose_end_can_not_be_kept_is_there_at_the_next_start() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let mut app = at_evening(app);
    fs::create_dir(folder.join("results.toml")).expect("nothing was counted yet");
    let game = UnderWay::read(&folder).expect("it is under way");
    app.run(BookCommand::Ended(samples::over(&game)));
    app.settle();
    assert!(UnderWay::read(&folder).is_some(), "the game waits for a disk that takes its end");
}

#[test]
fn a_game_played_after_start_over_is_there_after_undo_and_after_redo() {
    let mut app = with_book(&samples::results());
    let folder = app.data_folder();
    let kept = || stored::read::<Results>(&folder).expect("the file can be read").value;
    let game = samples::over(&samples::played(samples::CLASSIC, 320));
    let with_it = |mut results: Results| {
        results.record(&game.seen(), game.choice(), samples::december(25));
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
