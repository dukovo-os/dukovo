// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window keeps, and another window that has the same files.

use std::fs;
use std::path::{Path, PathBuf};

use dukui::stored::{self, NoTurn, Turn};
use dukui::testing::Ending;

use super::*;
use crate::kept::{Results, UnderWay};
use crate::preferences::{Effects, Preferences};
use crate::rules::Speed;

/// The app before it starts, and its folder, which another window has too.
fn with_folder() -> (TestApp, PathBuf) {
    let app = TestApp::new(zappers());
    let folder = app.data_folder();
    (app, folder)
}

fn keep_long_game(folder: &Path) {
    stored::write(folder, &UnderWay::of(&samples::long_game())).expect("it is written");
}

/// The game that `folder` holds.
fn kept(folder: &Path) -> Option<Game> {
    stored::read::<UnderWay>(folder).expect("the file can be read").value.and_then(|kept| kept.game)
}

/// The time of the game that `folder` holds.
fn played(folder: &Path) -> u64 {
    kept(folder).expect("a game is kept").seen().played_ms
}

#[test]
fn a_game_is_kept_at_a_pause_and_every_ten_seconds_of_play() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.press("Enter");
    app.advance(Duration::from_millis(11_500));
    app.settle();
    let by_itself = played(&folder);
    assert!((9_000..=11_500).contains(&by_itself), "{by_itself} ms");
    app.run(AppCommand::Pause);
    app.settle();
    assert!(played(&folder) > by_itself);
}

#[test]
fn a_window_that_closes_keeps_the_game_as_it_stood() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.press("Enter");
    app.advance(Duration::from_millis(900));
    app.window(0).close();
    app.settle();
    let played = played(&folder);
    assert!(played > 500, "{played} ms");
    drop(app);
    assert!(Turn::take(&folder, "window").is_ok(), "the turn went with the app");
}

/// Quit, signed out or gone at once: at the next start the game waits where
/// it stood, or at most ten seconds before.
#[test]
fn a_game_waits_after_every_way_the_app_ends() {
    for ending in [Ending::Quit, Ending::SignOut, Ending::Crash] {
        let mut app = app();
        app.press("Enter");
        app.advance(Duration::from_millis(10_500));
        app.settle();
        let mut app = app.restarted(ending, zappers());
        app.settle();
        app.expect(
            Role::Label,
            "You closed the window in the middle of a game. It is just as you left it.",
        );
        app.press("Enter");
        app.settle();
        let now = status(&mut app);
        assert_eq!((now.page.as_str(), now.paused), ("field", false), "after {ending:?}");
    }
}

#[test]
fn a_game_from_before_waits_on_the_home_page() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let mut app = at_evening(app);
    app.expect(Role::Button, "Go on · Stage 12");
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app).score, samples::long_game().seen().score);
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
    app.settle();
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
    app.advance(Duration::from_millis(400));
    assert!(!status(&mut app).paused);
}

/// Each round of play tries again, and the person is told once.
#[test]
fn a_full_disk_is_told_of_once_and_the_game_goes_on() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    fs::create_dir(folder.join("under-way.toml")).expect("nothing was kept yet");
    app.press("Enter");
    app.advance(Duration::from_millis(10_500));
    app.settle();
    assert!(!status(&mut app).paused, "it doesn't stop a game");
    app.run(AppCommand::Pause);
    app.settle();
    app.expect(Role::Heading, "Your games can’t be kept");
    app.click(Role::Button, "Go on after the notice");
    app.settle();
    app.run(AppCommand::GoOn);
    app.advance(Duration::from_millis(1_500));
    app.run(AppCommand::Pause);
    app.settle();
    app.expect_none(Role::Heading, "Your games can’t be kept");
    fs::remove_dir(folder.join("under-way.toml")).expect("there is room again");
    app.run(AppCommand::GoOn);
    app.advance(Duration::from_millis(1_500));
    app.run(AppCommand::Pause);
    app.settle();
    assert!(kept(&folder).is_some());
}

#[test]
fn a_game_in_another_window_is_brought_here() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let other = Turn::take(&folder, "window").expect("nobody plays yet");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "This game goes on in another window");
    app.press("Enter");
    app.settle();
    app.expect(Role::Label, "Asking for the game…");
    assert_eq!(Turn::asked(&folder).as_deref(), Some("window"));
    other.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    let here = status(&mut app);
    assert_eq!((here.page.as_str(), here.paused), ("field", true));
    assert_eq!(here.score, samples::long_game().seen().score);
}

/// A game begun here meanwhile would take the place of the one that comes.
#[test]
fn nothing_starts_here_while_the_game_is_in_another_window() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let other = Turn::take(&folder, "window").expect("nobody plays yet");
    let mut app = at_evening(app);
    app.press("Ctrl+N");
    app.settle();
    // The first Enter asks for the game, and the second has nothing to do.
    app.press("Enter");
    app.settle();
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app).page, "home");
    other.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    let here = status(&mut app);
    assert_eq!((here.page.as_str(), here.paused), ("field", true));
    assert_eq!(here.score, samples::long_game().seen().score);
}

#[test]
fn what_was_chosen_in_another_window_comes_over_with_the_game() {
    let (app, folder) = with_folder();
    let other = Turn::take(&folder, "window").expect("nobody plays yet");
    let mut app = at_evening(app);
    let there = Preferences { speed: Speed::Fast, ..Preferences::default() };
    stored::write(&folder, &there).expect("it is written");
    app.press("Enter");
    app.settle();
    other.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    app.run(PreferencesCommand::Outlines(true));
    // They are written once nothing changed for half a second.
    app.advance(Duration::from_secs(1));
    app.settle();
    let found = stored::read::<Preferences>(&folder).expect("the file can be read");
    assert_eq!(found.value, Some(Preferences { outlines: true, ..there }));
}

#[test]
fn another_window_that_asks_gets_the_game_as_it_stands() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.press("Enter");
    app.advance(Duration::from_millis(700));
    let taken = Turn::take(&folder, "window").expect_err("this window has it");
    assert_eq!(taken, NoTurn::Theirs("window".to_owned()));
    Turn::ask(&folder, "window").expect("the folder can be written");
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(20));
        app.advance(Duration::from_millis(50));
        app.settle();
    }
    app.expect(Role::Heading, "This game goes on in another window");
    let _other = Turn::take(&folder, "window").expect("the window let go");
    let played = played(&folder);
    assert!(played >= 600, "{played} ms: it paused and wrote before it let go");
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
    let game = kept(&folder).expect("it is under way");
    app.run(BookCommand::Ended(samples::over(&game)));
    app.settle();
    assert!(kept(&folder).is_some(), "the game waits for a disk that takes its end");
}

#[test]
fn the_statistics_are_emptied_and_come_back_by_undo() {
    let mut app = with_book(&samples::results());
    let folder = app.data_folder();
    let sky = |folder: &Path| {
        let results = stored::read::<Results>(folder).expect("the file can be read").value;
        results.map_or(0, |results| results.sky.len())
    };
    assert_eq!(sky(&folder), 11);
    app.run(BookCommand::StartOver);
    app.settle();
    app.expect(Role::Label, "0 of 20");
    assert_eq!(sky(&folder), 0);
    app.press("Ctrl+Z");
    app.settle();
    app.expect(Role::Label, "11 of 20");
    assert_eq!(sky(&folder), 11);
}

#[test]
fn a_game_played_after_start_over_is_there_after_undo_and_after_redo() {
    let mut app = with_book(&samples::results());
    let folder = app.data_folder();
    let kept = || stored::read::<Results>(&folder).expect("the file can be read").value;
    let game = samples::lost();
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

#[test]
fn late_frames_leave_the_effects_out_but_not_the_choice_and_are_told_of_once() {
    const SAID: &str = "Fewer effects from here on";
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.run(PreferencesCommand::Effects(Effects::Full));
    app.press("Enter");
    app.advance(Duration::from_millis(2_300));
    app.announcements();
    app.run(AppCommand::FramesLate);
    app.advance(Duration::from_millis(300));
    app.expect(Role::Heading, SAID);
    assert!(app.announcements().iter().any(|said| said.text == SAID));
    assert!(!status(&mut app).paused, "the game goes on under the words");
    app.advance(Duration::from_secs(8));
    app.expect_none(Role::Heading, SAID);
    app.run(AppCommand::FramesLate);
    app.advance(Duration::from_millis(300));
    app.expect_none(Role::Heading, SAID);
    let kept: Preferences = stored::read(&folder).expect("it reads").value.unwrap_or_default();
    assert_eq!(kept.effects, Effects::Full, "the person's choice stays");
}
