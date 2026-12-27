// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game by the keys and the pointer: it begins, is flown, pauses and comes
//! to its end.

use super::*;
use crate::preferences::Action;
use crate::rules::Speed;

/// Runs `app` until its last ship is lost.
fn run_to_the_end(app: &mut TestApp) {
    for _ in 0..400 {
        if app.has(Role::Heading, "Game over") || app.has(Role::Heading, "A best game") {
            return;
        }
        app.advance(Duration::from_millis(500));
    }
    panic!("the last ship was never lost: {:?}", status(app));
}

#[test]
fn enter_starts_a_game_that_begins_with_its_stage() {
    let mut app = app();
    app.press("Enter");
    app.settle();
    let begun = status(&mut app);
    assert_eq!((begun.page.as_str(), begun.ships), ("field", 3));
    assert_eq!(begun.stage.as_deref(), Some("Stage 1 · First Light"));
    app.expect(
        Role::Label,
        "Move with the mouse or the arrows. Hold the left button or Space to fire.",
    );
    app.advance(Duration::from_millis(2_300));
    app.expect_none(
        Role::Label,
        "Move with the mouse or the arrows. Hold the left button or Space to fire.",
    );
    assert!(!status(&mut app).paused);
}

/// To and fro under the drones with the fire key held, which nobody gets
/// far with but one whom nothing hits.
#[test]
fn a_stage_that_is_cleared_stands_in_the_sky() {
    let mut app = app();
    app.run(PreferencesCommand::NothingHits(true));
    app.run(AppCommand::PlayStage(1));
    app.settle();
    app.hold_code(KeyCode::Space);
    for (press, let_go) in [(KeyCode::KeyA, KeyCode::KeyD), (KeyCode::KeyD, KeyCode::KeyA)]
        .into_iter()
        .cycle()
        .take(90)
    {
        app.release_code(let_go);
        app.hold_code(press);
        app.advance(Duration::from_millis(900));
        if app.has(Role::Button, "Play again") {
            break;
        }
    }
    app.settle();
    app.expect(Role::Heading, "First Light joins your sky");
    app.expect(Role::Label, "Played with help, so it is not among the best scores.");
    app.advance(Duration::from_secs(1));
    app.run(AppCommand::GoHome);
    app.settle();
    app.expect(Role::Label, "1 of 20");
    app.expect(Role::ListItem, "Stage 1 · First Light. In your sky.");
}

#[test]
fn p_pauses_and_goes_on_and_nothing_moves_meanwhile() {
    let mut app = flying();
    app.press_code(KeyCode::KeyP);
    app.settle();
    app.expect(Role::Heading, "Paused");
    let paused = status(&mut app);
    app.advance(Duration::from_secs(20));
    assert_eq!(status(&mut app), paused);
    app.press_code(KeyCode::KeyP);
    app.settle();
    app.expect_none(Role::Heading, "Paused");
    assert!(!status(&mut app).paused);
}

#[test]
fn the_key_the_person_chose_to_pause_with_goes_on_too() {
    let mut app = app();
    app.run(PreferencesCommand::Key {
        action: Action::Pause,
        second: false,
        key: Some(KeyCode::KeyK),
    });
    app.press("Enter");
    app.advance(Duration::from_secs(4));
    app.press_code(KeyCode::KeyK);
    app.settle();
    app.expect(Role::Heading, "Paused");
    app.press_code(KeyCode::KeyK);
    app.settle();
    app.expect_none(Role::Heading, "Paused");
    app.press_code(KeyCode::KeyP);
    app.settle();
    app.expect_none(Role::Heading, "Paused");
}

#[test]
fn enter_and_a_press_beside_the_plate_go_on() {
    let mut app = flying();
    app.run(AppCommand::Pause);
    app.settle();
    app.press("Enter");
    app.settle();
    app.expect_none(Role::Heading, "Paused");
    app.run(AppCommand::Pause);
    app.settle();
    let beside = (12.0, 300.0);
    app.press_at(beside);
    app.release_at(beside);
    app.settle();
    app.expect_none(Role::Heading, "Paused");
}

#[test]
fn a_game_pauses_as_the_window_is_left_or_hidden_and_the_computer_sleeps() {
    let ways: [fn(&mut TestApp); 3] = [
        |app| app.window(0).set_focused(false),
        |app| {
            app.window(0).hide();
            app.advance(Duration::from_secs(3));
            app.window(0).show();
            app.advance(Duration::from_millis(100));
        },
        |app| app.sleep(Duration::from_secs(60)),
    ];
    for (number, way) in ways.into_iter().enumerate() {
        let mut app = flying();
        way(&mut app);
        app.settle();
        app.window(0).set_focused(true);
        app.settle();
        assert!(app.has(Role::Heading, "Paused"), "way {number}");
    }
}

#[test]
fn a_game_waits_while_the_window_server_is_gone_and_goes_on_after_it() {
    let mut app = flying();
    app.hold_code(KeyCode::Space);
    app.advance(Duration::from_secs(4));
    let before = status(&mut app);
    app.end_window_server();
    app.start_window_server();
    app.window(0).set_focused(true);
    app.settle();
    app.expect(Role::Heading, "Paused");
    let paused = status(&mut app);
    let kept = (paused.stage, paused.score, paused.ships, paused.paused);
    assert_eq!(kept, (before.stage, before.score, before.ships, true));
    app.press("Enter");
    app.advance(Duration::from_millis(200));
    assert!(!status(&mut app).paused, "the ship flies on");
}

#[test]
fn the_pointer_is_held_only_while_the_game_goes_on() {
    let mut app = flying();
    assert!(app.window(0).pointer_locked());
    app.press("Escape");
    app.settle();
    app.expect(Role::Heading, "Paused");
    assert!(!app.window(0).pointer_locked());
    app.press("Escape");
    app.settle();
    let home = status(&mut app);
    assert_eq!((home.page.as_str(), home.paused), ("home", true), "from the pause it goes home");
    app.expect(Role::Button, "Go on · Stage 1");
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app).page, "field");
}

/// The app with a game that is over in a moment, once it goes on.
fn nearly_over() -> TestApp {
    let mut app = app();
    play_to_the_end(&mut app);
    app
}

/// Has `app` go on with a quick game that is lost in a moment.
fn play_to_the_end(app: &mut TestApp) {
    if status(app).page == "field" {
        app.run(AppCommand::GoHome);
    }
    app.run(BookCommand::Keep(samples::nearly_lost()));
    app.settle();
    app.run(AppCommand::GoOn);
    for _ in 0..200 {
        app.advance(Duration::from_millis(50));
        if app.has(Role::Button, "Play again") {
            return;
        }
    }
    panic!("the last ship was never lost: {:?}", status(app));
}

/// A last hasty press starts nothing for half a second.
#[test]
fn no_key_starts_a_new_game_in_the_half_second_after_the_end() {
    let mut app = nearly_over();
    let over = status(&mut app);
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app), over, "it came too soon");
    app.advance(Duration::from_secs(1));
    app.press("Enter");
    app.settle();
    assert_eq!((status(&mut app).score, status(&mut app).ships), (0, 3));
}

#[test]
fn a_reader_hears_the_stage_a_lost_ship_and_the_end() {
    let mut app = app();
    app.press("Enter");
    app.settle();
    run_to_the_end(&mut app);
    app.advance(Duration::from_secs(1));
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    let times = |words: &str| said.iter().filter(|line| line.contains(words)).count();
    assert_eq!((times("is lost"), times("Game over")), (3, 1), "{said:?}");
}

/// It is over, but it was won.
#[test]
fn a_reader_hears_the_points_of_a_stage_alone_that_was_cleared() {
    let mut app = app();
    app.run(AppCommand::PlayStage(1));
    app.settle();
    let game = samples::cleared(1);
    let points = game.seen().score;
    app.run(AppCommand::Stands { number: 1, game });
    app.settle();
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    let points = format!("{},{:03} points.", points / 1_000, points % 1_000);
    assert_eq!(said.last(), Some(&points), "{said:?}");
    assert!(!said.iter().any(|line| line.contains("Game over")), "{said:?}");
}

#[test]
fn help_is_offered_once_after_three_quick_losses() {
    let ask = "Three quick ones. Want some help?";
    let mut app = app();
    for _ in 0..3 {
        app.expect_none(Role::Heading, ask);
        play_to_the_end(&mut app);
    }
    app.run(AppCommand::PlayAgain);
    app.advance(Duration::from_secs(1));
    app.run(AppCommand::PlayAgain);
    app.settle();
    app.expect(Role::Heading, ask);
    assert!(status(&mut app).paused, "the game waits for the answer");
    app.click(Role::Button, "No, thanks");
    app.settle();
    assert!(!status(&mut app).paused);
    for _ in 0..4 {
        play_to_the_end(&mut app);
        app.advance(Duration::from_secs(1));
        app.run(AppCommand::PlayAgain);
        app.settle();
        app.expect_none(Role::Heading, ask);
    }
}

#[test]
fn a_game_of_over_a_minute_is_not_lost_without_a_question() {
    let mut app = app();
    app.run(BookCommand::Keep(samples::long_game()));
    app.settle();
    let kept = status(&mut app);
    app.press("Ctrl+N");
    app.settle();
    app.click(Role::Button, "Go on with it");
    app.settle();
    let now = status(&mut app);
    assert_eq!((now.score, now.page.as_str()), (kept.score, "field"));
    app.press("Ctrl+N");
    app.settle();
    app.click(Role::Button, "New game");
    app.settle();
    assert_eq!(status(&mut app).score, 0);
}

/// One key gave a long game up, where every other way to a new one asks.
#[test]
fn a_long_game_is_not_started_again_without_a_question() {
    let mut app = app();
    app.run(BookCommand::Keep(samples::long_game()));
    app.settle();
    app.run(AppCommand::GoOn);
    app.settle();
    let kept = status(&mut app);
    // The second comes from a key that is held.
    for _ in 0..2 {
        app.press("Ctrl+R");
        app.settle();
        app.expect(Role::Button, "Go on with it");
        assert_eq!(status(&mut app).score, kept.score);
    }
    app.click(Role::Button, "New game");
    app.settle();
    let now = status(&mut app);
    assert_eq!((now.score, now.stage.as_deref()), (0, Some("Stage 6 · Crosswind")));
    app.press("Ctrl+R");
    app.settle();
    app.expect_none(Role::Button, "Go on with it");
}

/// The figure that was chosen is out of reach once the statistics are empty.
#[test]
fn a_figure_that_is_no_longer_reached_is_no_longer_chosen() {
    let mut app = with_book(&samples::results());
    app.run(AppCommand::Choose(9));
    app.settle();
    app.run(BookCommand::StartOver);
    app.settle();
    app.press("Enter");
    app.settle();
    assert_eq!(status(&mut app).stage.as_deref(), Some("Stage 1 · First Light"));
}

#[test]
fn help_marks_the_game_and_the_mark_stays() {
    let mut app = app();
    app.run(PreferencesCommand::NothingHits(true));
    app.press("Enter");
    app.advance(Duration::from_millis(400));
    assert!(status(&mut app).helped);
    app.expect(Role::Label, "With help");
    app.run(PreferencesCommand::NothingHits(false));
    app.advance(Duration::from_millis(400));
    assert!(status(&mut app).helped);
}

#[test]
fn a_game_after_a_boss_begins_there_and_one_stage_is_played_alone() {
    let mut app = with_book(&samples::results());
    app.run(AppCommand::NewGame(None));
    app.settle();
    assert_eq!(status(&mut app).stage.as_deref(), Some("Stage 11 · Ladder"));
    app.run(AppCommand::NewGame(Some(Start::FirstStar)));
    app.settle();
    assert_eq!(status(&mut app).stage.as_deref(), Some("Stage 1 · First Light"));
    app.run(AppCommand::PlayStage(8));
    app.settle();
    assert_eq!(status(&mut app).game.as_deref(), Some("Stage 8 · The Gate · Normal"));
}

#[test]
fn a_cleared_stage_is_in_the_sky_even_if_the_game_is_never_finished() {
    let mut app = flying();
    app.run(AppCommand::Stands { number: 1, game: samples::between() });
    app.run(AppCommand::Stands { number: 1, game: samples::between() });
    app.settle();
    app.run(AppCommand::GoHome);
    app.settle();
    app.expect(Role::Label, "1 of 20");
}

#[test]
fn the_choices_of_the_preferences_act_at_once() {
    let mut app = flying();
    app.run(PreferencesCommand::GameSpeed(60));
    app.advance(Duration::from_millis(100));
    assert!(status(&mut app).helped, "also in the game under way");
    app.run(PreferencesCommand::Key {
        action: crate::preferences::Action::Pause,
        second: false,
        key: Some(KeyCode::KeyO),
    });
    app.settle();
    app.press_code(KeyCode::KeyO);
    app.settle();
    app.expect(Role::Heading, "Paused");
}

/// The speed of the next game is not that of the one under way.
#[test]
fn another_speed_is_for_the_next_game() {
    let mut app = flying();
    app.run(PreferencesCommand::Speed(Speed::Fast));
    app.settle();
    assert_eq!(status(&mut app).game.as_deref(), Some("Stages · Normal"));
    app.run(AppCommand::GoHome);
    app.run(AppCommand::StartFromTheFirst);
    app.settle();
    assert_eq!(status(&mut app).game.as_deref(), Some("Stages · Fast"));
}

#[test]
fn escape_pauses_in_full_screen_and_then_leaves_it() {
    let mut app = flying();
    app.press("F11");
    app.settle();
    assert!(app.window(0).is_full_screen());
    assert!(!status(&mut app).paused, "the game goes on over the whole screen");
    app.press("Escape");
    app.settle();
    assert!(status(&mut app).paused);
    assert!(app.window(0).is_full_screen(), "a second Escape leaves it");
    app.press("Escape");
    app.settle();
    assert!(status(&mut app).paused && !app.window(0).is_full_screen());
}

#[test]
fn a_right_press_on_the_strip_opens_the_game_menu() {
    let mut app = flying();
    app.run(AppCommand::Pause);
    app.settle();
    app.right_click_at((400.0, 20.0));
    app.settle();
    app.expect(Role::MenuItem, "Statistics…");
    app.press("Escape");
    app.settle();
    assert_eq!(status(&mut app).page, "field");
}
