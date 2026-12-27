// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window keeps, and the files of walls that come and go.

use std::fs;
use std::path::{Path, PathBuf};

use dukui::stored::{self, Turn};

use super::*;
use crate::kept::{Results, UnderWay};
use crate::preferences::{Effects, Preferences};
use crate::rules::Game;

const GOOD: &str = "rubble 1\nname: Gate\nplace: Quarry\n\ncccccccccccccccc\n";

/// The app before it starts, and its folder.
fn with_folder() -> (TestApp, PathBuf) {
    let app = TestApp::new(rubble());
    let folder = app.data_folder();
    (app, folder)
}

/// Keeps a game of over a minute in `folder`.
fn keep_long_game(folder: &Path) -> Game {
    let game = samples::played(65);
    stored::write(folder, &UnderWay::of(&game, None)).expect("it is written");
    game
}

/// The time of the game that `folder` holds, 0 for none.
fn played(folder: &Path) -> u64 {
    let kept: UnderWay = stored::read(folder).expect("it reads").value.unwrap_or_default();
    kept.game.map_or(0, |game| game.seen().played_ms)
}

/// Opens files with the app that have these names and texts.
fn open(app: &mut TestApp, files: &[(&str, &str)]) {
    let folder = app.test_folder();
    let files: Vec<_> = files.iter().map(|(name, text)| folder.file(name, text)).collect();
    app.open_files(&files);
    app.settle();
}

#[test]
fn a_game_is_kept_at_a_pause_and_every_ten_seconds_of_play() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.run(PreferencesCommand::SolidGround(true));
    app.press("Enter");
    app.press_code(KeyCode::Space);
    app.advance(Duration::from_secs(12));
    app.settle();
    let by_itself = played(&folder);
    assert!((9_000..=12_100).contains(&by_itself), "{by_itself} ms");
    app.press("P");
    app.settle();
    assert!(played(&folder) > by_itself);
}

#[test]
fn a_window_that_closes_keeps_the_game_as_it_stood() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.press("Enter");
    app.press_code(KeyCode::Space);
    app.advance(Duration::from_millis(900));
    app.window(0).close();
    app.settle();
    let played = played(&folder);
    assert!(played > 500, "{played} ms");
}

#[test]
fn a_game_from_before_waits_on_the_home_page() {
    let (app, folder) = with_folder();
    let game = keep_long_game(&folder);
    let mut app = at_evening(app);
    app.expect(
        Role::Label,
        "You closed the window in the middle of a game. It is just as you left it.",
    );
    app.press("Enter");
    assert_eq!(status(&mut app).score, game.seen().score);
}

/// Whatever comes between the two writes, the game that ended is in one of
/// the files.
#[test]
fn the_results_are_written_before_the_game_that_ended_is_let_go() {
    let (app, folder) = with_folder();
    keep_long_game(&folder);
    let mut app = at_evening(app);
    fs::remove_file(folder.join("results.toml")).ok();
    // The results can't take their place while a folder lies there.
    fs::create_dir_all(folder.join("results.toml/full")).expect("the folder is there");
    app.run(BookCommand::Ended(samples::kept(samples::lost())));
    app.settle();
    assert!(played(&folder) > 60_000, "the game went before its results were kept");
    app.expect(Role::Heading, "Your games can’t be kept");
}

#[test]
fn the_earlier_versions_best_scores_come_over_and_are_told_of_once() {
    let (app, folder) = with_folder();
    let old = r#"{"relaxed":{"score":900,"level":3},"normal":{"score":14320,"level":9},
        "fast":{"score":0,"level":0},"last":{"speed":"Normal","start_level":1,"shards":true}}"#;
    fs::write(folder.join("scores.json"), old).expect("the folder is there");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "Your old scores are here");
    app.expect(Role::Group, "Earlier version, 14,320");
    app.click(Role::Button, "Go on after the notice");
    app.settle();
    app.expect_none(Role::Heading, "Your old scores are here");
    assert_eq!(fs::read_to_string(folder.join("scores.json")).ok().as_deref(), Some(old));
    let kept: Results = stored::read(&folder).expect("it reads").value.expect("they are kept");
    assert!(!kept.tells_of_earlier && kept.earlier.len() == 2);
}

#[test]
fn damaged_files_are_told_of_once_and_kept_under_another_name() {
    let (app, folder) = with_folder();
    fs::write(folder.join("results.toml"), "no results").expect("the folder is there");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "Your statistics could not be read");
    let aside = fs::read(folder.join("results.damaged.toml")).expect("it is there");
    assert_eq!(aside, b"no results");
    app.click(Role::Button, "Go on after the notice");
    app.expect_none(Role::Heading, "Your statistics could not be read");
}

#[test]
fn a_game_in_another_window_is_brought_here() {
    let (app, folder) = with_folder();
    let game = keep_long_game(&folder);
    let other = Turn::take(&folder, "window").expect("nobody plays yet");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "This game goes on in another window");
    app.press("Enter");
    app.settle();
    app.expect(Role::Label, "Asking for the game…");
    other.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    let here = status(&mut app);
    assert_eq!((here.page.as_str(), here.paused), ("field", true));
    assert_eq!(here.score, game.seen().score);
}

#[test]
fn a_wall_that_is_opened_is_among_the_persons_own_and_can_be_played() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    open(&mut app, &[("gate.rubble", GOOD), ("gate2.rubble", GOOD)]);
    let names = ["gate.rubble", "gate-2.rubble"];
    for name in names {
        let kept = fs::read_to_string(folder.join("walls").join(name));
        assert_eq!(kept.ok().as_deref(), Some(GOOD), "{name}");
    }
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app).wall.as_deref(), Some("Gate"));
}

#[test]
fn a_card_that_is_let_go_on_its_own_window_is_no_new_wall() {
    let mut app = with_walls(Mode::Walls);
    let folder = app.data_folder().join("walls");
    let count = || fs::read_dir(&folder).expect("the walls are kept").count();
    let before = count();
    let castle = "My first castle, Summit. Not finished yet.";
    app.drag((Role::GridCell, castle), (Role::Label, "Drop a .rubble file here"));
    app.settle();
    assert_eq!(count(), before);
}

#[test]
fn a_wall_that_is_wrong_is_told_with_its_line_and_changes_nothing() {
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    let row = "................\n".repeat(41);
    let tower = format!("rubble 1\nname: Tower\nplace: Quarry\n\n{row}");
    open(&mut app, &[("tower.rubble", &tower), ("gate.rubble", GOOD)]);
    app.expect(Role::Heading, "This wall can’t be opened");
    let why = "“tower.rubble”, line 19: The wall has 41 rows, and a wall has 14 at most. \
        Nothing was changed.";
    app.expect(Role::Label, why);
    app.click(Role::Button, "Close");
    app.settle();
    assert!(!folder.join("walls/tower.rubble").exists());
    assert!(folder.join("walls/gate.rubble").exists(), "the good one comes in all the same");
}

#[test]
fn a_file_larger_than_a_wall_can_be_is_not_read() {
    let mut app = app();
    open(&mut app, &[("big.rubble", &"c".repeat(9000))]);
    app.expect(Role::Heading, "This wall can’t be opened");
}

#[test]
fn a_wall_is_taken_out_and_undo_brings_it_back() {
    let mut app = with_walls(Mode::Walls);
    let castle = app.data_folder().join("walls/castle.rubble");
    let before = fs::read(&castle).expect("it is kept");
    app.click(Role::GridCell, "My first castle, Summit. Not finished yet.");
    app.run(AppCommand::TakeOut);
    app.settle();
    assert!(!castle.exists());
    app.press("Ctrl+Z");
    app.settle();
    assert_eq!(fs::read(&castle).ok(), Some(before));
}

#[test]
fn a_full_disk_is_told_of_once_and_games_go_on() {
    let (app, folder) = with_folder();
    fs::create_dir(folder.join("turn.lock")).expect("the folder is there");
    let mut app = at_evening(app);
    app.expect(Role::Heading, "Your games can’t be kept");
    app.click(Role::Button, "Go on after the notice");
    app.press("Enter");
    app.press_code(KeyCode::Space);
    app.advance(Duration::from_millis(400));
    assert!(!status(&mut app).paused);
}

#[test]
fn preferences_from_a_later_version_are_put_aside() {
    let (app, folder) = with_folder();
    fs::write(folder.join("preferences.toml"), "speed = \"Ludicrous\"\n").expect("it is there");
    let mut app = at_evening(app);
    app.settle();
    let kept: Preferences = stored::read(&folder).expect("it reads").value.unwrap_or_default();
    assert_eq!(kept, Preferences::default());
}

#[test]
fn a_game_played_after_start_over_is_there_after_undo_and_after_redo() {
    let mut app = with_book(&samples::results());
    let folder = app.data_folder();
    let kept = || stored::read::<Results>(&folder).expect("the file can be read").value;
    let game = samples::kept(samples::lost());
    let with_it = |mut results: Results| {
        results.record(&game.game.seen(), game.game.choice(), None, samples::december(25));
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
fn a_file_that_starts_the_app_takes_no_walls_place() {
    let (mut app, folder) = with_folder();
    let mine = GOOD.replace("Quarry", "Summit");
    fs::create_dir_all(folder.join("walls")).expect("the folder is there");
    fs::write(folder.join("walls/gate.rubble"), &mine).expect("it is written");
    let file = app.test_folder().file("theirs.rubble", GOOD);
    app.open_files(&[file]);
    let mut app = at_evening(app);
    app.settle();
    let kept = |name: &str| fs::read_to_string(folder.join("walls").join(name)).ok();
    assert_eq!(kept("gate.rubble"), Some(mine));
    assert_eq!(kept("gate-2.rubble").as_deref(), Some(GOOD));
}

#[test]
fn a_new_wall_has_neither_the_score_nor_the_place_of_one_that_was_taken_out() {
    let mut app = with_walls(Mode::Walls);
    let folder = app.data_folder().join("walls");
    app.click(Role::GridCell, "Two towers, Quarry. Cleared · 4,120.");
    app.run(AppCommand::TakeOut);
    app.settle();
    open(&mut app, &[("towers.rubble", &GOOD.replace("Gate", "Two towers"))]);
    app.expect(Role::GridCell, "Two towers, Quarry. Not played.");
    let files = || fs::read_dir(&folder).expect("the folder is there").count();
    let before = files();
    app.press("Ctrl+Z");
    app.settle();
    assert_eq!(files(), before + 1, "the old one is back beside the new one");
}

#[test]
fn a_wrong_file_pauses_the_game_it_is_told_over() {
    let mut app = flying();
    open(&mut app, &[("tower.rubble", "no wall")]);
    app.expect(Role::Heading, "This wall can’t be opened");
    app.click(Role::Button, "Close");
    app.advance(Duration::from_millis(200));
    assert!(status(&mut app).paused);
}

#[test]
fn a_folder_of_many_walls_comes_in_whole_and_what_has_no_room_is_told() {
    let mut app = app();
    let files: Vec<(String, String)> = (0..130)
        .map(|at| (format!("{at}.rubble"), GOOD.replace("Gate", &format!("G {at}"))))
        .collect();
    let files: Vec<_> = files.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    open(&mut app, &files);
    app.expect(Role::Label, "130 walls");
}

#[test]
fn preferences_with_numbers_nobody_can_choose_are_put_aside() {
    for wrong in ["level = 0", "level = 25", "mouse-speed = 9"] {
        let (app, folder) = with_folder();
        fs::write(folder.join("preferences.toml"), format!("{wrong}\n")).expect("it is there");
        let mut app = at_evening(app);
        app.press("Enter");
        app.settle();
        assert_eq!(status(&mut app).wall.as_deref(), Some("Level 1 · First Arch"), "{wrong}");
        assert!(folder.join("preferences.damaged.toml").exists(), "{wrong}");
    }
}

#[test]
fn a_new_game_starts_here_where_the_other_window_has_one() {
    let app = TestApp::new(rubble());
    let folder = app.data_folder();
    let other = Turn::take(&folder, "window").expect("nobody plays yet");
    let mut app = at_evening(app);
    app.press("Ctrl+N");
    app.settle();
    app.expect(Role::Heading, "This game goes on in another window");
    assert_eq!(status(&mut app).page, "home", "none starts under the plate");
    app.click(Role::Button, "New game here");
    // The other window is asked once the files were looked at, and only then
    // does this one look again each second.
    app.settle();
    other.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    assert_eq!(status(&mut app).page, "field");
}

#[test]
fn a_file_that_comes_while_the_games_are_elsewhere_waits_for_them() {
    let app = TestApp::new(rubble());
    let folder = app.data_folder();
    let other = Turn::take(&folder, "window").expect("nobody plays yet");
    let mut app = at_evening(app);
    open(&mut app, &[("gate.rubble", GOOD)]);
    assert!(!folder.join("walls").exists(), "the folder is the other window's");
    fs::create_dir_all(folder.join("walls")).expect("the folder is there");
    let theirs = GOOD.replace("Quarry", "Summit");
    fs::write(folder.join("walls/gate.rubble"), &theirs).expect("the other one builds");
    app.click(Role::Button, "Bring it here");
    other.let_go();
    app.advance(Duration::from_millis(1_100));
    app.settle();
    let kept = |name: &str| fs::read_to_string(folder.join("walls").join(name)).ok();
    assert_eq!(kept("gate.rubble"), Some(theirs));
    assert_eq!(kept("gate-2.rubble").as_deref(), Some(GOOD));
}

#[test]
fn late_frames_leave_the_effects_out_but_not_the_choice_and_are_told_of_once() {
    const SAID: &str = "Fewer effects from here on";
    let (app, folder) = with_folder();
    let mut app = at_evening(app);
    app.run(PreferencesCommand::Effects(Effects::Full));
    app.press("Enter");
    app.press_code(KeyCode::Space);
    app.advance(Duration::from_millis(400));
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
