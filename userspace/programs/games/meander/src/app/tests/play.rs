// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A game by the keys: it waits, moves, pauses and comes to its end.

use super::*;
use crate::kept::UnderWay;
use crate::rules::{Choice, Speed, Status};

/// Runs `app` until its snake ran into the wall.
fn run_to_the_wall(app: &mut TestApp) {
    for _ in 0..100 {
        if app.has(Role::Heading, "Game over") || app.has(Role::Heading, "A best garden") {
            return;
        }
        app.advance(Duration::from_millis(100));
    }
    panic!("the snake never came to the wall: {:?}", status(app));
}

#[test]
fn the_first_start_of_all_opens_on_a_game_and_a_later_one_at_home() {
    let app = TestApp::new(meander());
    let folder = app.data_folder();
    let mut app = at_evening(app);
    let waits = status(&mut app);
    assert_eq!((waits.page.as_str(), waits.paused), ("garden", true));
    app.expect(
        Role::Label,
        "Eat the berries, grow, and don’t bite yourself. The snake waits for you.",
    );
    app.press("Escape");
    app.settle();
    let home = status(&mut app);
    assert_eq!((home.page.as_str(), home.game), ("home", None), "it never began");
    assert!(UnderWay::read(&folder).is_none(), "nothing is kept");
    drop(app);

    let app = TestApp::new(meander());
    stored::write(&app.data_folder(), &samples::results()).expect("it is written");
    assert_eq!(status(&mut at_evening(app)).page, "home");
}

#[test]
fn enter_starts_a_game_that_waits_for_the_first_turn() {
    let mut app = app();
    app.press("Enter");
    let waits = status(&mut app);
    assert_eq!((waits.page.as_str(), waits.paused), ("garden", true));
    assert!(app.has(Role::Heading, "Press an arrow to start"));
    app.advance(Duration::from_secs(5));
    assert_eq!(status(&mut app), waits, "nothing goes on by itself");
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_millis(400));
    assert!(!status(&mut app).paused);
    assert!(!app.has(Role::Heading, "Press an arrow to start"));
}

#[test]
fn a_press_beside_the_plate_goes_on_while_the_game_is_paused() {
    let mut app = moving();
    app.press("Space");
    app.expect(Role::Heading, "Paused");
    let beside = (12.0, 300.0);
    app.press_at(beside);
    app.release_at(beside);
    app.expect_none(Role::Heading, "Paused");
    assert!(status(&mut app).paused, "it waits for the next turn");
}

#[test]
fn space_pauses_enter_goes_on_and_the_next_turn_moves_the_snake() {
    let mut app = moving();
    app.press("Space");
    app.expect(Role::Heading, "Paused");
    let paused = status(&mut app);
    app.advance(Duration::from_secs(20));
    assert_eq!(status(&mut app), paused);
    app.press("Enter");
    app.expect_none(Role::Heading, "Paused");
    assert!(status(&mut app).paused, "it waits for the next turn");
    app.press_code(KeyCode::ArrowRight);
    app.advance(Duration::from_millis(200));
    assert!(!status(&mut app).paused);
}

#[test]
fn a_window_that_loses_the_keyboard_pauses() {
    let mut app = moving();
    app.window(0).set_focused(false);
    app.settle();
    app.expect(Role::Heading, "Paused");
    app.window(0).set_focused(true);
    app.settle();
    app.expect(Role::Heading, "Paused");
}

#[test]
fn a_game_waits_while_the_window_server_is_gone_and_goes_on_after_it() {
    let mut app = moving();
    let before = status(&mut app);
    app.end_window_server();
    app.start_window_server();
    app.window(0).set_focused(true);
    app.settle();
    app.expect(Role::Heading, "Paused");
    let paused = status(&mut app);
    assert_eq!((paused.score, paused.paused), (before.score, true));
    app.press("Enter");
    app.press_code(KeyCode::ArrowRight);
    app.advance(Duration::from_millis(200));
    let on = status(&mut app);
    assert_eq!((on.game, on.paused), (before.game, false));
}

#[test]
fn escape_shows_home_and_the_game_waits_there() {
    let mut app = moving();
    app.press("Escape");
    app.settle();
    let home = status(&mut app);
    assert_eq!((home.page.as_str(), home.paused), ("home", true));
    app.expect(Role::Button, "Go on · 0 points");
    app.press("Enter");
    assert_eq!(status(&mut app).page, "garden");
}

/// A last hasty turn, or an Enter meant for something else, starts nothing
/// for half a second.
#[test]
fn no_key_starts_a_new_game_in_the_half_second_after_the_end() {
    let mut app = moving();
    run_to_the_wall(&mut app);
    let over = status(&mut app);
    app.press("Enter");
    assert_eq!(status(&mut app), over, "it came too soon");
    app.advance(Duration::from_millis(600));
    app.press("Enter");
    app.settle();
    assert!(app.has(Role::Heading, "Press an arrow to start"));
}

#[test]
fn the_end_is_said_once_in_a_line() {
    let mut app = moving();
    app.announcements();
    run_to_the_wall(&mut app);
    app.advance(Duration::from_secs(1));
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said.iter().filter(|line| line.contains("wall")).count(), 1, "{said:?}");
}

#[test]
fn a_game_of_over_a_minute_is_not_lost_without_a_question() {
    let mut app = app();
    app.run(BookCommand::Keep(long_game()));
    app.settle();
    let kept = status(&mut app);
    app.press("Ctrl+N");
    app.settle();
    app.click(Role::Button, "Go on with it");
    app.settle();
    let now = status(&mut app);
    assert_eq!((now.score, now.page.as_str()), (kept.score, "garden"));
    app.press("Ctrl+N");
    app.settle();
    app.click(Role::Button, "New game");
    app.settle();
    assert_eq!(status(&mut app).score, 0);
}

#[test]
fn starting_again_asks_too_and_a_second_press_of_its_keys_is_no_answer() {
    let mut app = app();
    app.run(BookCommand::Keep(long_game()));
    app.settle();
    app.press("Enter");
    app.settle();
    let kept = status(&mut app);
    app.hold("Ctrl+R", 3);
    app.press("Ctrl+R");
    app.settle();
    app.click(Role::Button, "Go on with it");
    app.settle();
    let now = status(&mut app);
    assert_eq!((now.score, now.page.as_str()), (kept.score, "garden"));
    app.press("Ctrl+R");
    app.settle();
    app.click(Role::Button, "New game");
    app.settle();
    assert_eq!(status(&mut app).score, 0);
}

#[test]
fn a_maze_is_started_again_where_the_game_has_come_to() {
    let mut app = app();
    let first = Choice::Maze { number: 1, speed: Speed::Normal };
    app.run(BookCommand::Keep(samples::played(first, u32::MAX)));
    app.settle();
    app.press("Enter");
    app.settle();
    app.press("Enter");
    app.settle();
    app.expect(Role::Label, "Maze 2 · Four Stones");
    app.press("Ctrl+R");
    app.settle();
    app.expect(Role::Label, "Maze 2 · Four Stones");
    assert_eq!(status(&mut app).score, 0);
}

#[test]
fn help_marks_the_game_and_the_mark_stays() {
    let mut app = app();
    app.run(PreferencesCommand::NoEdges(true));
    app.press("Enter");
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_millis(400));
    assert!(status(&mut app).helped);
    app.expect(Role::Label, "Classic · Normal · Walls · with help");
    app.run(PreferencesCommand::NoEdges(false));
    app.advance(Duration::from_millis(400));
    assert!(status(&mut app).helped);
}

/// The two halves of the keyboard are two players', and one alone has both.
#[test]
fn the_letters_turn_the_snake_of_one_who_plays_alone() {
    let mut app = app();
    app.press("Enter");
    app.press_code(KeyCode::KeyW);
    app.advance(Duration::from_millis(200));
    assert!(!status(&mut app).paused);
}

#[test]
fn a_second_maze_counts_its_own_berries() {
    let mut app = app();
    let first = Choice::Maze { number: 1, speed: Speed::Normal };
    let cleared = samples::played(first, u32::MAX);
    assert_eq!(cleared.status(), Status::Cleared);
    app.run(BookCommand::Keep(cleared));
    app.settle();
    app.press("Enter");
    app.settle();
    app.press("Enter");
    app.settle();
    assert!(app.has(Role::Group, "Berries, 0 of 12"), "{:?}", status(&mut app));
}

/// What a screen reader was given to say since `before` things were said.
fn heard(app: &mut TestApp, before: usize) -> Vec<String> {
    app.announcements().into_iter().skip(before).map(|said| said.text).collect()
}

#[test]
fn a_reader_hears_the_places_after_each_berry_and_the_tries_after_a_lost_one() {
    let mut app = app();
    app.run(AppCommand::PlayMaze);
    app.run(AppCommand::Moves);
    let maze = Choice::Maze { number: 1, speed: Speed::Normal };
    let game = samples::played(maze, 10);
    let before = app.announcements().len();
    app.run(AppCommand::Stands { number: 2, game: game.clone() });
    app.settle();
    let after_a_berry = heard(&mut app, before);
    assert_eq!(after_a_berry.len(), 2, "{after_a_berry:?}");
    assert!(after_a_berry[0].starts_with("The berry is") && after_a_berry[1].contains("head"));

    let mut lost = Game::clone(&game);
    while lost.status() == Status::Playing {
        lost.step();
    }
    let before = app.announcements().len();
    app.run(AppCommand::Stands { number: 2, game: Arc::new(lost) });
    app.settle();
    assert_eq!(heard(&mut app, before), ["2 tries left."]);
    assert!(status(&mut app).paused, "the snake waits for a turn");
}

/// The game for one waits while two play, so a round of theirs costs it
/// nothing, and a game for one that comes after does.
#[test]
fn a_question_is_about_the_game_that_would_be_lost() {
    let mut app = app();
    app.run(BookCommand::Keep(long_game()));
    app.settle();
    app.run(AppCommand::NewGame(Some(Mode::Two)));
    app.settle();
    assert_eq!(status(&mut app).page, "garden", "a game for two loses none");
    app.press_code(KeyCode::ArrowUp);
    app.advance(Duration::from_millis(400));
    app.press("Escape");
    app.settle();
    app.run(AppCommand::NewGame(Some(Mode::Classic)));
    app.settle();
    app.click(Role::Button, "Go on with it");
}

#[test]
fn where_the_berry_is_is_said_of_the_snake_as_it_is_now() {
    let mut app = moving();
    let said = |app: &mut TestApp| {
        let before = app.announcements().len();
        app.press("L");
        app.advance(Duration::from_millis(50));
        let said = heard(app, before);
        assert_eq!(said.len(), 2, "{said:?}");
        said
    };
    let before = said(&mut app);
    app.advance(Duration::from_millis(200));
    assert_ne!(said(&mut app), before, "the snake went on");
}

#[test]
fn a_client_hears_no_places_of_a_snake_that_moves() {
    let mut app = moving();
    let moves = status(&mut app).says;
    assert!(!moves.iter().any(|line| line.contains("berry")), "{moves:?}");
    app.press("Space");
    app.settle();
    let paused = status(&mut app).says;
    assert!(paused.iter().any(|line| line.contains("berry")), "{paused:?}");
}

/// The window with the days asks the game's window, which asks the person.
#[test]
fn a_day_does_not_take_the_place_of_a_long_game_without_a_question() {
    let mut app = app();
    app.run(BookCommand::Keep(long_game()));
    app.run(AppCommand::ShowDays);
    app.settle();
    app.window(1).set_focused(true);
    app.click(Role::Button, "Play");
    app.settle();
    app.window(0).set_focused(true);
    app.click(Role::Button, "Go on with it");
    app.settle();
    assert_eq!(status(&mut app).score, long_game().seen().score);
}

#[test]
fn a_right_press_opens_the_game_menu_and_turns_no_snake() {
    let mut app = moving();
    for at in [(300.0, 300.0), (400.0, 20.0)] {
        app.right_click_at(at);
        app.settle();
        app.expect(Role::MenuItem, "Statistics…");
        app.press("Escape");
        app.settle();
    }
    assert_eq!(status(&mut app).page, "garden");
}

#[test]
fn escape_pauses_in_full_screen_and_then_leaves_it() {
    let mut app = moving();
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
    let now = status(&mut app);
    assert!(now.paused && !app.window(0).is_full_screen());
    assert_eq!(now.page, "garden", "a third goes home");
}
